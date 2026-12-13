#![deny(clippy::unwrap_used)]

use kaze_config::{
    config_types::{PluginSourceConfig, PluginSourceKind, PluginsConfig},
    widget_setting_value::WidgetSettingValue,
};
use kaze_ipc::ipc_service::IpcService;
use kaze_scripting::{
    luau_host::{LuauHost, LuauLimits},
    plugin_api::CURRENT_PLUGIN_API_VERSION,
    plugin_catalog::parse_catalog_toml,
    plugin_i18n::PluginTranslationCatalog,
    plugin_ipc::{IpcOutput, PluginIpcRouter, RuntimeIpcEndpoint},
    plugin_lint::{lint_plugin_dir, FindingKind},
    plugin_manager::PluginManager,
    plugin_manifest::{parse_manifest, PanelExtent, PluginEntryKind},
    plugin_runtime_context::PluginRuntimeContext,
    plugin_source_paths::PluginPaths,
    plugin_state_store::PluginStateStore,
    script_api_context::ScriptApiContext,
    script_io_pool::ScriptIoPool,
    script_runtime::{ScriptRuntime, ScriptRuntimePool},
    script_runtime_types::{
        ScriptCallOptions, ScriptExitReason, ScriptResult, ScriptSettings, ScriptSideEffect,
        ScriptSnapshot,
    },
    script_worker_pool::{PoolError, ScriptWorkerPool},
    ui::{
        ui_tree::UiTreeValue,
        ui_tree_reconciler::{UiChange, UiTreeReconciler},
    },
};
use serde_json::json;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    path::Path,
    rc::Rc,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

const CALLBACK: Duration = Duration::from_secs(2);
const META: &str = "id = 'test/demo'\nname = 'Demo'\nversion = '1.2.3'\nplugin_api = 60\n";

fn context(dir: &Path, id: &str, kind: PluginEntryKind) -> PluginRuntimeContext {
    PluginRuntimeContext {
        entry_id: id.into(),
        kind,
        plugin_api: CURRENT_PLUGIN_API_VERSION,
        plugin_dir: dir.into(),
        data_dir: Some(dir.join("data")),
        source_path: dir.join("main.luau"),
        api: ScriptApiContext::default(),
        translations: PluginTranslationCatalog::default(),
    }
}

fn call(vm: &LuauHost, name: &str) -> ScriptResult {
    vm.call(name, &Vec::new(), ScriptSnapshot::default(), CALLBACK)
}
fn load(vm: &LuauHost, source: &str) -> ScriptResult {
    vm.load(source, "=test", ScriptSnapshot::default(), CALLBACK)
}
fn good(result: &ScriptResult) {
    assert!(result.is_ok(), "{:?}", result.error);
}
fn runtime(
    pool: &ScriptRuntimePool,
    cx: PluginRuntimeContext,
) -> (Rc<ScriptRuntime>, mpsc::Receiver<()>) {
    let (send, receive) = mpsc::channel();
    (
        Rc::new(pool.runtime(
            cx,
            LuauLimits::default(),
            Some(Arc::new(move || {
                let _ = send.send(());
            })),
        )),
        receive,
    )
}
fn receive(
    runtime: &ScriptRuntime,
    wake: &mpsc::Receiver<()>,
    predicate: impl Fn(&ScriptResult) -> bool,
) -> ScriptResult {
    let deadline = Instant::now() + CALLBACK;
    loop {
        if let Some(result) = runtime.take_results().into_iter().find(|r| predicate(r)) {
            return result;
        }
        wake.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("result wake");
    }
}

#[test]
fn sandbox_blocks_libraries_mutation_and_outside_files() {
    let dir = tempfile::tempdir().expect("temp dir");
    let plugin = dir.path().join("plugin");
    fs::create_dir(&plugin).expect("plugin dir");
    fs::write(dir.path().join("outside.luau"), "return 42").expect("outside file");
    let vm = LuauHost::new(
        context(&plugin, "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits::default(),
        None,
    )
    .expect("host");
    let result = load(
        &vm,
        r#"
        assert(io == nil and package == nil and debug == nil)
        assert(loadstring == nil and getfenv == nil and setfenv == nil)
        assert(os.execute == nil and os.remove == nil and kaze.runAsync == nil)
        assert(not pcall(function() string.sub = nil end))
        assert(not pcall(function() rawset(kaze.state, 'set', nil) end))
        assert(not pcall(function() require('../outside.luau') end))
        assert(kaze.readFile('../outside.luau') == nil)
        local ok = kaze.writeFile('../outside.luau', 'bad')
        assert(not ok)
        function update()
            local n: number = 3
            n += 1
            widget.setText(tostring(n))
        end
    "#,
    );
    good(&result);
    assert_eq!(call(&vm, "update").patch.text.as_deref(), Some("4"));
}

#[test]
fn instruction_and_wall_budgets_interrupt_real_luau_and_recover() {
    let vm = LuauHost::new(
        context(Path::new("."), "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits {
            interrupts: 64,
            ..LuauLimits::default()
        },
        None,
    )
    .expect("host");
    good(&load(&vm, "function spin() widget.setText('bad'); while true do end end; function ok() widget.setText('good') end"));
    let result = call(&vm, "spin");
    assert!(result.timed_out && result.patch.is_empty());
    assert!(
        vm.call("ok", &Vec::new(), ScriptSnapshot::default(), Duration::ZERO)
            .timed_out
    );
    assert_eq!(call(&vm, "ok").patch.text.as_deref(), Some("good"));
}

#[test]
fn allocator_limit_reports_memory_error() {
    let limit = 512 * 1024;
    let vm = LuauHost::new(
        context(Path::new("."), "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits {
            memory_bytes: limit,
            ..LuauLimits::default()
        },
        None,
    )
    .expect("host");
    good(&load(&vm, "function grow() local keep = {}; for i=1,10000 do keep[i] = string.rep(tostring(i), 500) end end"));
    let result = call(&vm, "grow");
    assert!(!result.timed_out);
    assert!(result
        .error
        .expect("out of memory")
        .to_lowercase()
        .contains("memory"));
    assert!(vm.used_memory() <= limit);
}

#[test]
fn modules_have_lexical_require_private_globals_and_a_cache() {
    let dir = tempfile::tempdir().expect("dir");
    fs::create_dir(dir.path().join("lib")).expect("lib");
    for (path, body) in [
        (
            "lib/mod.luau",
            "private = 10; return function() return require('./data.luau') + private end",
        ),
        ("lib/data.luau", "return 32"),
        ("loop.luau", "return require('./loop.luau')"),
    ] {
        fs::write(dir.path().join(path), body).expect("module");
    }
    let vm = LuauHost::new(
        context(dir.path(), "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits::default(),
        None,
    )
    .expect("host");
    good(&load(
        &vm,
        r#"
        local f = require('./lib/mod.luau')
        assert(f == require('./lib/../lib/mod.luau'))
        assert(private == nil)
        local ok, err = pcall(require, './loop.luau')
        assert(not ok and tostring(err):find('circular require'))
        function update() widget.setText(tostring(f())) end
    "#,
    ));
    assert_eq!(call(&vm, "update").patch.text.as_deref(), Some("42"));
    assert_eq!(vm.module_paths().len(), 2);
}

#[test]
fn state_watchers_scope_values_and_can_reenter() {
    let store = Arc::new(PluginStateStore::default());
    let (send, receive) = mpsc::channel();
    let weak = Arc::downgrade(&store);
    store.watch(
        "test/demo",
        "key",
        17,
        Arc::new(move |value| {
            assert_eq!(
                weak.upgrade()
                    .expect("store")
                    .get("test/demo", "key")
                    .as_deref(),
                Some(value.as_ref())
            );
            send.send(value).expect("receiver");
        }),
    );
    store.set("other/demo", "key", json!(1));
    assert!(receive.try_recv().is_err());
    store.set("test/demo", "key", json!({"a": [1, false]}));
    assert_eq!(
        *receive.recv_timeout(CALLBACK).expect("watch"),
        json!({"a": [1, false]})
    );
    store.remove_watchers(17);
    store.set("test/demo", "key", json!(null));
    assert!(receive.try_recv().is_err());
}

#[test]
fn state_watches_and_io_completions_return_to_luau_worker() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("text"), "payload").expect("write file");
    let mut cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    cx.api.io = Some(ScriptIoPool::new(1, 8).expect("IO pool"));
    let pool = ScriptRuntimePool::new(2, 8).expect("runtime pool");
    let (runtime, wake) = runtime(&pool, cx.clone());
    runtime
        .load_source(
            r#"
        kaze.state.watch('item', function(value)
            widget.setGlyph(value.name)
        end)
        function beginRead()
            assert(kaze.readFileAsync('text', function(data, error)
                assert(data ~= nil and error == nil)
                widget.setText(data)
            end))
        end
    "#
            .into(),
            "=watch".into(),
            ScriptSettings::new(),
        )
        .expect("load");
    good(&receive(&runtime, &wake, |r| r.callback_name == "=watch"));
    cx.api
        .state
        .set("test/demo", "item", json!({"name":"updated"}));
    assert_eq!(
        receive(&runtime, &wake, |r| r.patch.glyph.is_some())
            .patch
            .glyph
            .as_deref(),
        Some("updated")
    );
    runtime
        .call(
            "beginRead",
            Vec::new(),
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
        .expect("enqueue");
    let result = receive(&runtime, &wake, |r| r.patch.text.is_some() || !r.is_ok());
    good(&result);
    assert_eq!(result.patch.text.as_deref(), Some("payload"));
}

#[test]
fn worker_and_io_pools_are_bounded_and_reuse_the_worker() {
    let workers = ScriptWorkerPool::new(1, 1, || 0usize).expect("pool");
    let lane = workers.lane();
    let (started, running) = mpsc::channel();
    let (release, guard) = mpsc::channel();
    lane.submit(move |state| {
        *state += 4;
        started.send(()).expect("start");
        guard.recv_timeout(CALLBACK).expect("release");
    })
    .expect("first job");
    running.recv_timeout(CALLBACK).expect("running");
    let (done, result) = mpsc::channel();
    lane.submit(move |state| {
        done.send(*state + 1).expect("result");
    })
    .expect("second job");
    assert_eq!(lane.submit(|_| {}), Err(PoolError::Full));
    release.send(()).expect("release");
    assert_eq!(result.recv_timeout(CALLBACK).expect("second result"), 5);
    let io = ScriptIoPool::new(1, 2).expect("IO pool");
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("data");
    fs::write(&path, b"1234").expect("fixture");
    assert_eq!(
        io.read(path.clone(), 4)
            .expect("read")
            .recv_timeout(CALLBACK)
            .expect("result")
            .expect("file"),
        b"1234"
    );
    assert!(io
        .read(path, 3)
        .expect("read")
        .recv_timeout(CALLBACK)
        .expect("result")
        .is_err());
}

#[test]
fn manifest_gates_typed_settings_and_injects_panel_options() {
    let body = format!("{META}unexpected = true\n[[setting]]\nkey = 'token'\ntype = 'string_map'\nlabel_key = 'token'\ndefault = {{ a = 'x' }}\nsecret = true\n[[panel]]\nid = 'pop'\nentry = 'main.luau'\nheight = 'content'\nmax_height = 320\nlayer = 'follow'\ncapture_keys = ['ctrl+r']\n[[panel.setting]]\nkey = 'token'\ntype = 'int'\nlabel_key = 'count'\ndefault = 3\nmin = 1\nmax = 5\n");
    let (manifest, problems) = parse_manifest(&body).expect("manifest");
    assert_eq!(problems, ["unknown key 'unexpected'"]);
    assert!(manifest.settings[0].secret);
    let entry = manifest.find_entry("pop").expect("panel");
    assert_eq!(entry.panel.height, PanelExtent::Content { max: 320.0 });
    assert_eq!(entry.settings.len(), 5);
    let seeded = manifest.seed_settings(
        entry,
        &BTreeMap::new(),
        &BTreeMap::from([("not_declared".into(), WidgetSettingValue::Bool(true))]),
    );
    assert_eq!(seeded.get("token"), Some(&WidgetSettingValue::Integer(3)));
    assert!(!seeded.contains_key("not_declared"));
    assert!(parse_manifest(&body.replace("plugin_api = 60", "plugin_api = 41")).is_err());
    assert!(parse_manifest(&body.replace("max = 5", "max = 2")).is_err());
    assert!(parse_manifest(&body.replace("height = 'content'", "height = 'fill'")).is_err());
}

#[test]
fn lint_follows_modules_and_ignores_quoted_or_commented_code() {
    let dir = tempfile::tempdir().expect("dir");
    fs::create_dir(dir.path().join("translations")).expect("translations");
    fs::write(
        dir.path().join("translations/en.json"),
        r#"{"speed":"Speed"}"#,
    )
    .expect("dictionary");
    fs::write(dir.path().join("plugin.toml"), format!("{META}[[setting]]\nkey = 'speed'\nlabel_key = 'speed'\ntype = 'int'\ndefault = 2\n[[widget]]\nid = 'bar'\nentry = 'main.luau'\n")).expect("manifest");
    fs::write(dir.path().join("main.luau"), "--[=[ kaze.getConfig('fake') ]=]\nlocal text = [[ kaze.getConfig('also_fake') ]]\nrequire('./settings.luau')\nwidget.getConfig('speed')\n").expect("script");
    fs::write(
        dir.path().join("settings.luau"),
        "return kaze.getConfig('sped')\n",
    )
    .expect("module");
    let report = lint_plugin_dir(dir.path());
    assert!(!report.ok());
    assert_eq!(report.findings.len(), 3, "{:?}", report.findings);
    let typo = report
        .findings
        .iter()
        .find(|f| f.kind == FindingKind::ReadUndeclared)
        .expect("typo");
    assert_eq!(typo.key, "sped");
    assert_eq!(typo.line, 1);
    assert_eq!(typo.suggestion.as_deref(), Some("speed"));
}

#[test]
fn translations_merge_fallback_and_format_in_luau() {
    let dir = tempfile::tempdir().expect("dir");
    fs::create_dir(dir.path().join("translations")).expect("translations");
    fs::write(dir.path().join("translations/en.json"), r#"{"item":{"label":"Hello {name}","one":"One","other":"{count} items"},"fallback":"English"}"#).expect("english");
    fs::write(
        dir.path().join("translations/fr.json"),
        r#"{"item":{"label":"Bonjour {name} {unknown}"}}"#,
    )
    .expect("french");
    let mut cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    let (catalog, errors) = PluginTranslationCatalog::load(dir.path(), "fr");
    assert!(errors.is_empty());
    cx.translations = catalog;
    let vm = LuauHost::new(cx, ScriptSettings::new(), LuauLimits::default(), None).expect("host");
    let result = load(
        &vm,
        r#"
        assert(kaze.tr('fallback') == 'English')
        assert(kaze.tr('absent') == 'absent')
        assert(kaze.trp('item', 3) == '3 items')
        widget.setText(kaze.tr('item.label', { name = 'Ada' }))
    "#,
    );
    good(&result);
    assert_eq!(result.patch.text.as_deref(), Some("Bonjour Ada {unknown}"));
}

#[test]
fn keyed_ui_keeps_identity_and_routes_only_current_closures() {
    let vm = LuauHost::new(
        context(Path::new("."), "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits::default(),
        None,
    )
    .expect("host");
    let first = load(
        &vm,
        r#"
        local function button(key, text)
            return ui.button({ key = key, text = text, onClick = function() widget.setText(text) end })
        end
        function change() widget.render(ui.row({}, {button('b','B'),button('a','changed')})) end
        function bad()
            widget.render(ui.row({}, {button('a','1'),button('a','2')}))
        end
        widget.render(ui.row({}, {button('a','A'),button('b','B')}))
    "#,
    );
    good(&first);
    let mut reconciler = UiTreeReconciler::default();
    let tree = first.patch.ui_tree.expect("tree");
    let UiTreeValue::String(click) = tree.children[0].props.get("onClick").expect("handler") else {
        panic!("wrong handler type")
    };
    assert_eq!(call(&vm, click).patch.text.as_deref(), Some("A"));
    let old_click = click.clone();
    let changes = reconciler.apply(Some(tree));
    assert_eq!(
        changes
            .iter()
            .filter(|c| matches!(c, UiChange::Create { .. }))
            .count(),
        3
    );
    let before: Vec<_> = reconciler
        .root()
        .expect("root")
        .children
        .iter()
        .map(|c| c.id)
        .collect();
    let result = call(&vm, "change");
    good(&result);
    let changes = reconciler.apply(result.patch.ui_tree);
    assert!(!changes
        .iter()
        .any(|c| matches!(c, UiChange::Create { .. } | UiChange::Remove(_))));
    let root = reconciler.root().expect("root");
    assert_eq!(
        root.children.iter().map(|c| c.id).collect::<Vec<_>>(),
        [before[1], before[0]]
    );
    assert_eq!(call(&vm, &old_click).patch.text.as_deref(), Some("changed"));
    assert!(!call(&vm, "bad").is_ok());
    let UiTreeValue::String(click) = root.children[1].props.get("onClick").expect("handler") else {
        panic!("wrong handler type")
    };
    assert_eq!(call(&vm, click).patch.text.as_deref(), Some("changed"));
}

#[test]
fn ipc_routes_focus_and_bar_and_delivers_exact_payload_to_real_script() {
    let pool = ScriptRuntimePool::new(1, 8).expect("pool");
    let (runtime, wake) = runtime(
        &pool,
        context(Path::new("."), "test/demo:widget", PluginEntryKind::Widget),
    );
    runtime.load_source("function onIpc(event, payload) widget.setText(widget.outputName() .. ':' .. event .. ':' .. payload) end".into(), "=ipc".into(), ScriptSettings::new()).expect("load");
    assert_eq!(
        receive(&runtime, &wake, |r| r.callback_name == "=ipc").has_on_ipc,
        Some(true)
    );
    let router = Rc::new(RefCell::new(PluginIpcRouter::default()));
    router.borrow_mut().set_outputs(
        vec![IpcOutput {
            connector: "DP-1".into(),
            model: "Display".into(),
            ..IpcOutput::default()
        }],
        "DP-1".into(),
    );
    for bar in ["main", "extra"] {
        router.borrow_mut().register(Rc::new(RuntimeIpcEndpoint {
            entry: "test/demo:widget".into(),
            output: "DP-1".into(),
            bar: bar.into(),
            runtime: Rc::clone(&runtime),
        }));
    }
    let mut ipc = IpcService::new();
    assert!(PluginIpcRouter::bind(Rc::clone(&router), &mut ipc));
    assert!(ipc
        .execute("plugin test/demo:widget DP-1 ping")
        .contains("multiple plugin instances"));
    assert_eq!(
        ipc.execute("plugin test/demo:widget focused:main ping {\"a\": \"two words\"}"),
        "ok: dispatched 1\n"
    );
    let result = receive(&runtime, &wake, |r| r.callback_name == "onIpc");
    good(&result);
    assert_eq!(
        result.patch.text.as_deref(),
        Some("DP-1:ping:{\"a\": \"two words\"}")
    );
    runtime.stop(ScriptExitReason::Disable, 0).expect("stop");
}

#[test]
fn catalog_selects_compatible_release_and_manager_respects_local_precedence() {
    let sha = "0123456789012345678901234567890123456789";
    let body = format!("[[plugin]]\nid = 'test/demo'\nname = 'Demo'\nversion = '2.0.0'\nplugin_api = 61\n[[plugin.release]]\nversion = '1.2.3'\nplugin_api = 60\nrev = '{sha}'");
    let entries = parse_catalog_toml(&body, sha).expect("catalog");
    assert!(entries[0].held_back);
    assert_eq!(
        entries[0].resolved.as_ref().expect("release").version,
        "1.2.3"
    );
    assert!(parse_catalog_toml(&body, "").expect("path")[0]
        .resolved
        .is_none());
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = PluginPaths {
        state: tmp.path().join("state"),
        local: tmp.path().join("local"),
    };
    let source = tmp.path().join("source");
    for (root, name) in [(&source, "Demo"), (&paths.local, "Sideloaded")] {
        fs::create_dir_all(root.join("demo")).expect("plugin dir");
        fs::write(
            root.join("demo/plugin.toml"),
            format!(
                "{}[[service]]\nid = 'core'\nentry = 'main.luau'\n",
                META.replace("Demo", name)
            ),
        )
        .expect("manifest");
        fs::write(
            root.join("demo/main.luau"),
            "function update() kaze.log('loaded') end",
        )
        .expect("script");
    }
    let config = PluginsConfig {
        sources: vec![PluginSourceConfig {
            name: "extra".into(),
            kind: PluginSourceKind::Path,
            location: source.display().to_string(),
            enabled: true,
        }],
        ..PluginsConfig::default()
    };
    let mut manager = PluginManager::new(paths, config);
    assert!(manager.enable("test/demo").expect("enable").is_empty());
    assert_eq!(
        manager
            .registry()
            .resolve("test/demo:core")
            .expect("entry")
            .manifest
            .name,
        "Sideloaded"
    );
    manager.disable("test/demo");
    assert!(manager.registry().resolve("test/demo:core").is_none());
    assert!(source.join("demo").exists());
}

#[test]
fn reload_replaces_vm_and_on_exit_gets_reason() {
    let pool = ScriptRuntimePool::new(1, 8).expect("pool");
    let (runtime, wake) = runtime(
        &pool,
        context(Path::new("."), "test/demo:widget", PluginEntryKind::Widget),
    );
    runtime.load_source("counter = 1; function onExit(signal,why) kaze.log(tostring(signal)..why) end; function update() widget.setText(tostring(counter)) end".into(), "=first".into(), ScriptSettings::new()).expect("load");
    let first = receive(&runtime, &wake, |r| r.callback_name == "=first");
    good(&first);
    runtime.load_source("assert(counter == nil); function onExit(signal,why) kaze.log(tostring(signal)..why) end".into(), "=second".into(), ScriptSettings::new()).expect("reload");
    let second = receive(&runtime, &wake, |r| r.callback_name == "=second");
    good(&second);
    assert!(first.host_id != second.host_id && first.generation < second.generation);
    assert!(second
        .side_effects
        .contains(&ScriptSideEffect::Log("0reload".into())));
    assert_eq!(
        runtime.complete(first.host_id, 1, Vec::new(), true),
        Err(PoolError::Closed)
    );
    runtime.stop(ScriptExitReason::Shutdown, 15).expect("stop");
    assert!(receive(&runtime, &wake, |r| r.callback_name == "onExit")
        .side_effects
        .contains(&ScriptSideEffect::Log("15shutdown".into())));
}

#[test]
fn binary_async_read_and_argv_keep_upstream_callback_shapes() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("binary"), [0, 255, 42]).expect("file");
    let mut cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    cx.api.allow_processes = true;
    cx.api.io = Some(ScriptIoPool::new(1, 8).expect("IO"));
    let pool = ScriptRuntimePool::new(1, 8).expect("pool");
    let (runtime, wake) = runtime(&pool, cx);
    runtime
        .load_source(
            r#"
        assert(kaze.readFileAsync('binary', function(data, err)
            assert(err == nil and #data == 3)
            assert(data:byte(1) == 0 and data:byte(2) == 255)
            assert(kaze.runAsync({'/usr/bin/printf','hello world'}, function(result)
                assert(result.exitCode == 0 and not result.timedOut)
                assert(result.stdout == 'hello world' and result.stderr == '')
                widget.setText(result.stdout)
            end))
        end))
    "#
            .into(),
            "=async".into(),
            ScriptSettings::new(),
        )
        .expect("script");
    let result = receive(&runtime, &wake, |r| r.patch.text.is_some() || !r.is_ok());
    good(&result);
    assert_eq!(result.patch.text.as_deref(), Some("hello world"));
}

#[test]
fn event_driven_service_reloads_and_preserves_new_settings() {
    use kaze_core::core::{file_watcher::FileWatcher, poll_source::readable};
    use kaze_scripting::{plugin_registry::PluginRegistry, plugin_service_host::PluginServiceHost};
    use std::os::fd::AsRawFd;
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("plugins");
    let plugin = root.join("demo");
    fs::create_dir_all(&plugin).expect("plugin dir");
    fs::write(plugin.join("plugin.toml"), format!("{META}[[setting]]\nkey='name'\nlabel_key='name'\ndefault='original'\n[[service]]\nid='svc'\nentry='main.luau'\n")).expect("manifest");
    let script = plugin.join("main.luau");
    fs::write(&script, "kaze.log(kaze.getConfig('name')); function onConfigChanged() kaze.log(kaze.getConfig('name')) end").expect("script");
    let mut registry = PluginRegistry::default();
    registry.set_sources(vec![root.clone()]);
    assert!(registry.scan().is_empty());
    let watcher = Rc::new(RefCell::new(FileWatcher::new().expect("watcher")));
    let mut host = PluginServiceHost::new(
        ScriptRuntimePool::new(1, 8).expect("pool"),
        ScriptApiContext::default(),
        PluginPaths {
            state: tmp.path().join("state"),
            local: root,
        },
        Some(Rc::clone(&watcher)),
        Rc::new(RefCell::new(PluginIpcRouter::default())),
        "en".into(),
    )
    .expect("host");
    assert!(host.refresh(&registry, &BTreeMap::new()).is_empty());
    let wait = |host: &mut PluginServiceHost, expected: &str| {
        let deadline = Instant::now() + CALLBACK;
        let mut fds = [
            readable(host.wake_fd()),
            readable(watcher.borrow().as_raw_fd()),
        ];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let timeout = remaining.as_micros().div_ceil(1000) as i32;
            assert!(
                timeout > 0 && unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, timeout) } > 0,
                "waiting for service log: {expected}"
            );
            if fds[0].revents & libc::POLLIN != 0 {
                break;
            }
            assert_ne!(fds[1].revents & libc::POLLIN, 0);
            watcher.borrow_mut().dispatch().expect("inotify event");
        }
        let (results, errors) = host.dispatch(Instant::now());
        assert!(errors.is_empty());
        assert!(
            results.iter().any(|(_, result)| result
                .side_effects
                .contains(&ScriptSideEffect::Log(expected.into()))),
            "{results:?}"
        );
    };
    wait(&mut host, "original");
    assert!(host.next_deadline().is_none());
    let settings = BTreeMap::from([(
        "test/demo".into(),
        ScriptSettings::from([("name".into(), WidgetSettingValue::String("new".into()))]),
    )]);
    assert!(host.refresh(&registry, &settings).is_empty());
    wait(&mut host, "new");
    fs::write(&script, "kaze.log('reloaded:' .. kaze.getConfig('name'))").expect("update");
    wait(&mut host, "reloaded:new");
}

#[test]
fn git_source_catalog_export_and_cache_use_exact_revision() {
    use kaze_scripting::{
        plugin_catalog::{discover_catalog, CatalogAccess},
        plugin_file_cache::PluginFileCache,
        plugin_manager::materialize,
    };
    let tmp = tempfile::tempdir().expect("tempdir");
    let remote = tmp.path().join("remote");
    fs::create_dir_all(remote.join("demo")).expect("remote worktree");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(&remote)
            .args(args)
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    fs::write(
        remote.join("catalog.toml"),
        "[[plugin]]\nid='test/demo'\nname='Demo'\nplugin_api=60\nversion='1.2.3'\n",
    )
    .expect("catalog");
    fs::write(remote.join("demo/plugin.toml"), META).expect("manifest");
    fs::write(remote.join("demo/demo.dat"), b"\0data\xff").expect("data");
    git(&["add", "."]);
    git(&[
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "user.name=Test",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=/dev/null",
        "commit",
        "-qm",
        "fixture",
    ]);
    let source = PluginSourceConfig {
        kind: PluginSourceKind::Git,
        name: "fixture".into(),
        location: remote.to_string_lossy().into_owned(),
        enabled: true,
    };
    let paths = PluginPaths {
        state: tmp.path().join("state"),
        local: tmp.path().join("local"),
    };
    assert!(discover_catalog(&paths, &source, CatalogAccess::LocalOnly).is_err());
    let catalog = discover_catalog(&paths, &source, CatalogAccess::Network).expect("clone locally");
    assert_eq!(catalog.entries.len(), 1);
    materialize(&paths, &source, &catalog.entries[0]).expect("export");
    let cache = PluginFileCache::new(paths);
    let saved = cache
        .resolve(&source, &catalog.revision, "test/demo", "demo.dat")
        .expect("cache")
        .expect("cached file");
    assert_eq!(fs::read(&saved).expect("content"), b"\0data\xff");
    assert!(cache
        .resolve(&source, &catalog.revision, "test/demo", "../demo.dat")
        .is_err());
    cache.invalidate_source(&source).expect("invalidate");
    assert!(!saved.exists());
}

#[test]
fn plugin_run_async_bounds_timeout_and_saturated_pool_returns_nonblocking_false() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    cx.api.allow_processes = true;
    cx.api.io = Some(ScriptIoPool::new(1, 1).expect("IO"));
    let pool = ScriptRuntimePool::new(1, 8).expect("pool");
    let (runtime, wake) = runtime(&pool, cx);
    let start = Instant::now();
    runtime
        .load_source(
            r#"
        local a1 = kaze.runAsync({'/bin/sh', '-c', 'sleep 30'}, function(result)
            assert(result.timedOut)
            widget.setText('timed-out')
        end, { timeoutMs = 150 })
        assert(a1 == true)
        local rejected = false
        for i = 1, 4 do
            if not kaze.runAsync({'/bin/sh', '-c', 'sleep 30'}, function() end, { timeoutMs = 150 }) then
                rejected = true
                break
            end
        end
        assert(rejected == true)
        kaze.log('loaded-nonblocking')
    "#
            .into(),
            "=bounded-proc".into(),
            ScriptSettings::new(),
        )
        .expect("script");
    let loaded = receive(&runtime, &wake, |r| {
        r.side_effects
            .contains(&ScriptSideEffect::Log("loaded-nonblocking".into()))
            || !r.is_ok()
    });
    good(&loaded);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "plugin load blocked on async process"
    );
    let result = receive(&runtime, &wake, |r| r.patch.text.is_some() || !r.is_ok());
    good(&result);
    assert_eq!(result.patch.text.as_deref(), Some("timed-out"));
}

#[test]
fn failed_invocation_rolls_back_watchers_and_state_store_enforces_key_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(PluginStateStore::default());
    let mut cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    cx.api.state = Arc::clone(&store);
    cx.api.allow_processes = true;
    cx.api.io = Some(ScriptIoPool::new(1, 4).expect("IO"));
    let pool = ScriptRuntimePool::new(1, 8).expect("pool");
    let (runtime, wake) = runtime(&pool, cx);

    runtime
        .load_source(
            r#"
        function failWatch()
            kaze.state.watch('k', function() widget.setText('leaked') end)
            kaze.runStream('sleep 30', function() end)
            error('boom')
        end
        function ping()
            widget.setText('clean')
        end
    "#
            .into(),
            "=rollback".into(),
            ScriptSettings::new(),
        )
        .expect("load");
    let loaded = receive(&runtime, &wake, |r| r.callback_name == "=rollback");
    good(&loaded);

    runtime
        .call(
            "failWatch",
            Vec::new(),
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
        .expect("call failWatch");
    let failed = receive(&runtime, &wake, |r| r.callback_name == "failWatch");
    assert!(!failed.is_ok());

    store
        .try_set("test/demo", "k", json!("trigger"))
        .expect("set k");
    runtime
        .call(
            "ping",
            Vec::new(),
            ScriptSnapshot::default(),
            ScriptCallOptions::default(),
        )
        .expect("call ping");
    let ping = receive(&runtime, &wake, |r| r.callback_name == "ping");
    good(&ping);
    assert_eq!(ping.patch.text.as_deref(), Some("clean"));

    for i in 0..1024 {
        store
            .try_set("cap/plugin", &format!("k{i}"), json!(i))
            .expect("within cap");
    }
    assert!(store.try_set("cap/plugin", "overflow", json!(1)).is_err());
    assert!(store
        .try_set("cap/plugin", &"x".repeat(300), json!(1))
        .is_err());
}

#[test]
fn string_utilities_and_write_file_reject_oversized_and_non_regular_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data = dir.path().join("data");
    fs::create_dir_all(&data).expect("data dir");
    let fifo = data.join("pipe");
    let c_fifo = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).expect("cstr");
    assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);

    let cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    let vm = LuauHost::new(cx, ScriptSettings::new(), LuauLimits::default(), None).expect("vm");
    let res = load(
        &vm,
        r#"
        local ok_fifo, err_fifo = kaze.writeFile('pipe', 'data')
        assert(not ok_fifo and err_fifo ~= nil)
        local ok_fuzzy = pcall(function()
            kaze.fuzzyScore('a', string.rep('b', 70000))
        end)
        assert(not ok_fuzzy)
        local ok_url = pcall(function()
            kaze.string.urlEncode(string.rep('a', 2 * 1024 * 1024))
        end)
        assert(not ok_url)
    "#,
    );
    good(&res);
}

#[test]
fn host_bindings_enforce_string_byte_budgets_and_sanitize_image_dims() {
    let dir = tempfile::tempdir().expect("tempdir");
    let widget_vm = LuauHost::new(
        context(dir.path(), "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits::default(),
        None,
    )
    .expect("widget vm");
    let res = load(
        &widget_vm,
        r#"
        local big = string.rep('x', 100 * 1024)
        assert(not pcall(function() kaze.log(big) end))
        assert(not pcall(function() kaze.notify('t', big) end))
        assert(not pcall(function() kaze.copyToClipboard(string.rep('a', 2 * 1024 * 1024)) end))
        local rows = {}
        for i = 1, 20 do
            rows[i] = { key = big, value = big }
        end
        assert(not pcall(function() widget.setTooltip(rows) end))
        local subst = {}
        for i = 1, 10 do
            subst['k' .. tostring(i)] = big
        end
        assert(not pcall(function() kaze.tr('hello', subst) end))
        widget.setImage('icon.png', false, 0/0, -5)
    "#,
    );
    good(&res);
    let image = res.patch.image.expect("image patch");
    assert_eq!(image.width, 0.0);
    assert_eq!(image.height, 0.0);

    let launcher_vm = LuauHost::new(
        context(
            dir.path(),
            "test/demo:launcher",
            PluginEntryKind::LauncherProvider,
        ),
        ScriptSettings::new(),
        LuauLimits::default(),
        None,
    )
    .expect("launcher vm");
    let res = load(
        &launcher_vm,
        r#"
        local big = string.rep('a', 64 * 1024)
        local rows = {}
        for i = 1, 100 do
            rows[i] = { id = tostring(i), title = big }
        end
        assert(not pcall(function() launcher.setResults('q', rows) end))
        launcher.setResults('q', { { id = '1', title = 'ok' } })
    "#,
    );
    good(&res);
    assert_eq!(
        res.patch.launcher_results.expect("results").results.len(),
        1
    );

    let store = PluginStateStore::default();
    let payload = "v".repeat(2 * 1024 * 1024);
    for i in 0..3 {
        store
            .try_set("mem/plugin", &format!("k{i}"), json!(payload))
            .expect("within 8MiB");
    }
    store
        .try_set("mem/plugin", "k0", json!(payload))
        .expect("overwrite reuses budget");
    assert!(store.try_set("mem/plugin", "k4", json!(payload)).is_err());
    assert!(store.try_set("mem/plugin", "k5", json!(payload)).is_err());
}

#[test]
fn pcall_cannot_bypass_interrupt_budget_and_rollback_handles_async_and_http_stop() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("note.txt"), "hello").expect("note");

    let budget_vm = LuauHost::new(
        context(dir.path(), "test/demo:widget", PluginEntryKind::Widget),
        ScriptSettings::new(),
        LuauLimits {
            interrupts: 64,
            ..LuauLimits::default()
        },
        None,
    )
    .expect("budget vm");
    good(&load(
        &budget_vm,
        r#"
        function sneeky()
            pcall(function() while true do end end)
            widget.setText('escaped')
        end
    "#,
    ));
    let timed = call(&budget_vm, "sneeky");
    assert!(timed.timed_out && timed.patch.is_empty());

    let mut cx = context(dir.path(), "test/demo:widget", PluginEntryKind::Widget);
    cx.api.io = Some(ScriptIoPool::new(1, 4).expect("IO"));
    let pool = ScriptRuntimePool::new(1, 8).expect("pool");
    let (rt, wake) = runtime(&pool, cx);
    rt.load_source(
        r#"
        local stream = nil
        function setup()
            stream = kaze.httpStream(
                { url = 'https:\x2f\x2fexample.com' },
                function(line) widget.setText('line:' .. line) end,
                function() end
            )
        end
        function failStop()
            stream.stop()
            error('abort stop')
        end
        function failAsyncRead()
            kaze.readFileAsync('note.txt', function()
                widget.setText('leaked-read')
            end)
            error('abort read')
        end
        function watchOverflow()
            for i = 1, 260 do
                kaze.state.watch('k', function() end)
            end
        end
        function ping()
            widget.setText('alive')
        end
    "#
        .into(),
        "=edge".into(),
        ScriptSettings::new(),
    )
    .expect("load");
    let loaded = receive(&rt, &wake, |r| r.callback_name == "=edge");
    good(&loaded);

    rt.call(
        "setup",
        Vec::new(),
        ScriptSnapshot::default(),
        ScriptCallOptions::default(),
    )
    .expect("setup");
    let setup_res = receive(&rt, &wake, |r| r.callback_name == "setup");
    good(&setup_res);
    let line_key = setup_res
        .side_effects
        .iter()
        .find_map(|effect| match effect {
            ScriptSideEffect::HttpStream { on_line, .. } => Some(*on_line),
            _ => None,
        })
        .expect("httpStream effect");

    rt.call(
        "failStop",
        Vec::new(),
        ScriptSnapshot::default(),
        ScriptCallOptions::default(),
    )
    .expect("failStop");
    assert!(!receive(&rt, &wake, |r| r.callback_name == "failStop").is_ok());

    rt.complete(
        setup_res.host_id,
        line_key,
        vec![json!("still-open")],
        false,
    )
    .expect("deliver line");
    let line_res = receive(&rt, &wake, |r| r.patch.text.is_some());
    good(&line_res);
    assert_eq!(line_res.patch.text.as_deref(), Some("line:still-open"));

    rt.call(
        "failAsyncRead",
        Vec::new(),
        ScriptSnapshot::default(),
        ScriptCallOptions::default(),
    )
    .expect("failAsyncRead");
    assert!(!receive(&rt, &wake, |r| r.callback_name == "failAsyncRead").is_ok());

    rt.call(
        "watchOverflow",
        Vec::new(),
        ScriptSnapshot::default(),
        ScriptCallOptions::default(),
    )
    .expect("watchOverflow");
    let overflow = receive(&rt, &wake, |r| r.callback_name == "watchOverflow");
    assert!(!overflow.is_ok());

    std::thread::sleep(Duration::from_millis(50));
    rt.call(
        "ping",
        Vec::new(),
        ScriptSnapshot::default(),
        ScriptCallOptions::default(),
    )
    .expect("ping");
    let ping = receive(&rt, &wake, |r| r.callback_name == "ping");
    good(&ping);
    assert_eq!(ping.patch.text.as_deref(), Some("alive"));
}

#[test]
fn git_export_disables_symlinks_when_materializing_plugin_source() {
    use kaze_scripting::{
        plugin_catalog::{discover_catalog, CatalogAccess},
        plugin_manager::materialize,
    };
    let tmp = tempfile::tempdir().expect("tempdir");
    let remote = tmp.path().join("remote");
    fs::create_dir_all(remote.join("demo")).expect("remote worktree");
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(&remote)
            .args(args)
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "-q"]);
    fs::write(
        remote.join("catalog.toml"),
        "[[plugin]]\nid='test/demo'\nname='Demo'\nplugin_api=60\nversion='1.2.3'\n",
    )
    .expect("catalog");
    fs::write(remote.join("demo/plugin.toml"), META).expect("manifest");
    std::os::unix::fs::symlink("/etc/passwd", remote.join("demo/escape.luau")).expect("symlink");
    git(&["add", "."]);
    git(&[
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "user.name=Test",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=/dev/null",
        "commit",
        "-qm",
        "symlink-fixture",
    ]);
    let source = PluginSourceConfig {
        kind: PluginSourceKind::Git,
        name: "symfix".into(),
        location: remote.to_string_lossy().into_owned(),
        enabled: true,
    };
    let paths = PluginPaths {
        state: tmp.path().join("state"),
        local: tmp.path().join("local"),
    };
    let catalog = discover_catalog(&paths, &source, CatalogAccess::Network).expect("discover");
    materialize(&paths, &source, &catalog.entries[0]).expect("materialize");
    let exported = paths
        .git_materialized_root(&source.name)
        .expect("root")
        .join("demo/escape.luau");
    let meta = fs::symlink_metadata(&exported).expect("exported file");
    assert!(!meta.is_symlink(), "git checkout must not create symlinks");
}
