use super::*;
use kaze_core::plugin::{Permission, PluginManifest};
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    process::Command as ProcessCommand,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

const MANIFEST: &str = "id = 'sample'\nversion = '1.0'\napi_version = 1\nentry = 'entry.luau'\nextension_points = ['bar_widget', 'launcher_provider']\nprefix = '/sample'\npermissions = ['http']\n";
static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);
// Serialize tests that combine PluginStore's non-blocking flock with git subprocess forks;
// a concurrent fork() briefly inherits open O_CLOEXEC lock descriptors until execve().
static STORE_TEST_LOCK: Mutex<()> = Mutex::new(());

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kaze-plugin-rt-{tag}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("isolated test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_git(repo: &Path, args: &[&str]) -> String {
    let out = ProcessCommand::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn next_event(
    event_loop: &mut calloop::EventLoop<VecDeque<Event>>,
    queue: &mut VecDeque<Event>,
) -> Event {
    let deadline = Instant::now() + Duration::from_secs(3);
    while queue.is_empty() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for plugin event"
        );
        event_loop
            .dispatch(Some(Duration::from_millis(100)), queue)
            .expect("dispatch plugin event loop");
    }
    queue.pop_front().expect("queued event")
}

fn source(code: &str) -> Source {
    Source {
        manifest: toml::from_str::<PluginManifest>(MANIFEST).expect("valid manifest"),
        code: code.into(),
        fingerprint: [0; 32],
    }
}

#[test]
fn reload_reads_edited_provider_even_when_its_view_is_unchanged() {
    let _guard = STORE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TestDir::new("reload-provider");
    let input = dir.path().join("source");
    fs::create_dir(&input).expect("source directory");
    fs::write(input.join("plugin.toml"), MANIFEST).expect("manifest");
    fs::write(
        input.join("entry.luau"),
        "return {launcher_provider=function(q) return {{text='old'}} end}",
    )
    .expect("source");
    let store = PluginStore::at(dir.path().join("installed"));
    store
        .install(&input.to_string_lossy(), None)
        .expect("install");
    store
        .set_enabled("sample", true, Some(BTreeSet::from([Permission::Http])))
        .expect("enable");
    let mut plugins = BTreeMap::new();
    refresh(&store, &mut plugins, true, false, None).expect("initial refresh");
    let search = |plugins: &BTreeMap<String, Loaded>| {
        plugins["sample"]
            .vm
            .as_ref()
            .expect("running")
            .search("", false)
            .unwrap_or_else(|e| panic!("{}", e.reason))
            .0[0]
            .text
            .clone()
    };
    assert_eq!(search(&plugins), "old");
    let old_revision = plugins["sample"].info.source_revision.clone();
    fs::write(
        store.root().join("sample/entry.luau"),
        "return {launcher_provider=function(q) return {{title='new'}} end}",
    )
    .expect("edit installed source");
    let Event::Snapshot { cleanup, .. } =
        refresh(&store, &mut plugins, true, false, Some("sample")).expect("reload")
    else {
        panic!("snapshot")
    };
    assert_eq!(cleanup, ["sample"]);
    assert_eq!(search(&plugins), "new");
    assert_ne!(plugins["sample"].info.source_revision, old_revision);
}

#[test]
fn limits_and_denials_terminate_without_affecting_other_vms() {
    let store = PluginStore::at(PathBuf::from("/unused"));
    for (code, grants, offline, reason) in [
        ("while true do end", BTreeSet::new(), false, "budget"),
        (
            "local x = table.create(4000000); return {}",
            BTreeSet::new(),
            false,
            "memory",
        ),
        (
            "kaze.exec('/usr/bin/true'); return {}",
            BTreeSet::new(),
            false,
            "denied",
        ),
        (
            "kaze.http('https://example.invalid/'); return {}",
            BTreeSet::from([Permission::Http]),
            true,
            "offline",
        ),
        (
            "for i=1,5 do kaze.after(tostring(i),1000) end; return {}",
            BTreeSet::new(),
            false,
            "four active",
        ),
    ] {
        let at = Instant::now();
        let fault = Vm::load(source(code), grants, offline, store.clone())
            .err()
            .expect("resource fault");
        assert!(
            fault.fatal && fault.reason.contains(reason),
            "{code}: {}",
            fault.reason
        );
        assert!(at.elapsed() < Duration::from_millis(100));
    }
    let (vm, view, _) = Vm::load(source("return { bar_widget={text='Hello'}, launcher_provider=function(q) return {{text=q}} end }"),
        BTreeSet::new(), false, store).unwrap_or_else(|fault| panic!("{}", fault.reason));
    assert_eq!(view.bar.expect("bar card").text, "Hello");
    assert_eq!(
        vm.search("other", false)
            .unwrap_or_else(|fault| panic!("{}", fault.reason))
            .0[0]
            .text,
        "other"
    );
}

#[test]
fn local_install_requires_explicit_grants_and_refuses_symlink_entry() {
    let _guard = STORE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("kaze-plugin-{}", std::process::id()));
    fs::create_dir(&dir).expect("isolated test directory");
    let input = dir.join("local");
    fs::create_dir(&input).expect("source directory");
    fs::write(input.join("plugin.toml"), MANIFEST).expect("manifest");
    let entry = input.join("entry.luau");
    let private = dir.join("private");
    fs::write(&private, "return {}\n").expect("private fixture");
    std::os::unix::fs::symlink(&private, &entry).expect("symlink fixture");
    let store = PluginStore::at(dir.join("installed"));
    assert!(store.install(&input.to_string_lossy(), None).is_err());
    fs::remove_file(&entry).expect("remove test symlink");
    fs::write(&entry, "return {}\n").expect("regular entry");
    assert_eq!(
        store
            .install(&input.to_string_lossy(), None)
            .expect("local install"),
        "sample"
    );
    assert!(store.grants().expect("no auto grant").is_empty());
    assert!(store
        .set_enabled("sample", true, Some(BTreeSet::from([Permission::Exec])))
        .is_err());
    store
        .set_enabled("sample", true, None)
        .expect("enable without permissions");
    assert_eq!(store.grants().expect("no exec")["sample"], BTreeSet::new());
    store.remove("sample").expect("remove");
    assert!(store.list().expect("empty install").is_empty());
    fs::remove_dir_all(dir).expect("clean fixture");
}

#[test]
fn git_install_pins_revision_and_rejects_unpinned_or_malformed_inputs() {
    let _guard = STORE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TestDir::new("git");
    let repo = dir.path().join("repo");
    fs::create_dir(&repo).expect("repo dir");
    let manifest = "id = 'git_sample'\nversion = '1.0.0'\napi_version = 1\nentry = 'main.luau'\nextension_points = ['bar_widget']\npermissions = ['http']\n";
    fs::write(repo.join("plugin.toml"), manifest).expect("write plugin.toml");
    fs::write(
        repo.join("main.luau"),
        "return { bar_widget = { text = 'from-git' } }\n",
    )
    .expect("write main.luau");

    run_git(&repo, &["init", "--quiet"]);
    run_git(&repo, &["add", "plugin.toml", "main.luau"]);
    run_git(&repo, &["commit", "--quiet", "-m", "initial"]);
    run_git(&repo, &["tag", "v1.0.0"]);
    let commit_sha = run_git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(commit_sha.len(), 40, "expected 40-char commit SHA");

    let file_url = format!("file://{}", repo.display());
    let store = PluginStore::at(dir.path().join("installed"));

    for rev in ["v1.0.0", commit_sha.as_str()] {
        assert_eq!(
            store.install(&file_url, Some(rev)).expect("git install"),
            "git_sample"
        );
        assert!(
            store.grants().expect("grants after install").is_empty(),
            "installed plugin must start disabled with empty grants"
        );
        let mut loaded = BTreeMap::new();
        let Event::Snapshot {
            plugins, parked, ..
        } = refresh(&store, &mut loaded, true, false, None).expect("refresh disabled plugin")
        else {
            panic!("expected Snapshot event");
        };
        assert!(parked, "disabled plugin alone should keep worker parked");
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].id, "git_sample");
        assert_eq!(plugins[0].status, PluginStatus::Disabled);
        assert!(plugins[0].granted.is_empty());
        store.remove("git_sample").expect("remove git_sample");
    }

    // Reject unpinned or empty revision.
    assert!(store.install(&file_url, None).is_err());
    assert!(store.install(&file_url, Some("")).is_err());

    // Reject invalid URL schemes and flag/whitespace injection.
    for bad_url in [
        "ftp://example.invalid/plugin.git",
        "--upload-pack=touch /tmp/should-not-run",
        "file:///tmp/bad --upload-pack=id",
    ] {
        assert!(
            store.install(bad_url, Some("v1.0.0")).is_err(),
            "expected error for URL {bad_url:?}"
        );
    }

    // Reject malformed revisions (leading dash, whitespace, '..').
    for bad_rev in [
        "-v1.0.0",
        "--upload-pack=id",
        "v1.0.0 extra",
        "v1..v2",
        "../heads/main",
    ] {
        assert!(
            store.install(&file_url, Some(bad_rev)).is_err(),
            "expected error for rev {bad_rev:?}"
        );
    }

    assert!(store.list().expect("list after rejections").is_empty());
}

#[test]
fn three_consecutive_action_errors_fault_plugin_without_affecting_sibling() {
    let _guard = STORE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TestDir::new("fault");
    let store = PluginStore::at(dir.path().join("installed"));

    // Verify per-plugin consecutive error counter transitions (1 -> 2 -> 3 -> Faulted).
    let flaky_manifest = "id = 'flaky'\nversion = '1.0'\napi_version = 1\nentry = 'main.luau'\nextension_points = ['bar_widget']\n";
    let flaky_code = "return { bar_widget = { text = 'flaky-ready' }, on_action = function() error('boom') end }\n";
    let (vm, view, _) = Vm::load(
        Source {
            manifest: toml::from_str::<PluginManifest>(flaky_manifest).expect("flaky manifest"),
            code: flaky_code.into(),
            fingerprint: [1; 32],
        },
        BTreeSet::new(),
        false,
        store.clone(),
    )
    .unwrap_or_else(|fault| panic!("load flaky vm: {}", fault.reason));
    let mut record = Loaded {
        info: PluginInfo {
            id: "flaky".into(),
            version: "1.0".into(),
            source_revision: None,
            status: PluginStatus::Running,
            extension_points: BTreeSet::new(),
            permissions: BTreeSet::new(),
            granted: BTreeSet::new(),
        },
        fingerprint: [1; 32],
        vm: Some(vm),
        view: Some(view),
        action_errors: 0,
        search_errors: 0,
    };
    assert!(!record.fail(
        Failure {
            reason: "boom 1".into(),
            fatal: false,
        },
        false
    ));
    assert_eq!(record.action_errors, 1);
    assert_eq!(record.info.status, PluginStatus::Running);
    assert!(record.vm.is_some());

    assert!(!record.fail(
        Failure {
            reason: "boom 2".into(),
            fatal: false,
        },
        false
    ));
    assert_eq!(record.action_errors, 2);
    assert_eq!(record.info.status, PluginStatus::Running);
    assert!(record.vm.is_some());

    assert!(record.fail(
        Failure {
            reason: "boom 3".into(),
            fatal: false,
        },
        false
    ));
    assert_eq!(record.action_errors, 3);
    assert!(matches!(
        record.info.status,
        PluginStatus::Faulted { ref reason } if reason == "boom 3"
    ));
    assert!(record.vm.is_none());
    assert!(record.view.is_none());

    // End-to-end worker test with flaky + healthy plugins running side by side.
    let flaky_src = dir.path().join("src-flaky");
    fs::create_dir(&flaky_src).expect("flaky src dir");
    fs::write(flaky_src.join("plugin.toml"), flaky_manifest).expect("flaky manifest file");
    fs::write(flaky_src.join("main.luau"), flaky_code).expect("flaky code file");

    let healthy_src = dir.path().join("src-healthy");
    fs::create_dir(&healthy_src).expect("healthy src dir");
    fs::write(
        healthy_src.join("plugin.toml"),
        "id = 'healthy'\nversion = '1.0'\napi_version = 1\nentry = 'main.luau'\nextension_points = ['bar_widget', 'desktop_widget', 'cc_shortcut', 'panel', 'launcher_provider', 'background_service']\nprefix = '/healthy'\n",
    )
    .expect("healthy manifest file");
    fs::write(
        healthy_src.join("main.luau"),
        "local label = 'healthy-init'\nreturn {\n  bar_widget = function() return { text = label } end,\n  on_action = function(name) label = 'ack:' .. tostring(name) end,\n  launcher_provider = function(q) return {{ text = 'hit:' .. tostring(q) }} end,\n}\n",
    )
    .expect("healthy code file");

    assert_eq!(
        store
            .install(&flaky_src.to_string_lossy(), None)
            .expect("install flaky"),
        "flaky"
    );
    assert_eq!(
        store
            .install(&healthy_src.to_string_lossy(), None)
            .expect("install healthy"),
        "healthy"
    );
    store
        .set_enabled("flaky", true, None)
        .expect("enable flaky");
    store
        .set_enabled("healthy", true, None)
        .expect("enable healthy");

    let (ev_tx, ev_rx) = calloop::channel::sync_channel(16);
    let mut event_loop: calloop::EventLoop<VecDeque<Event>> =
        calloop::EventLoop::try_new().expect("create event loop");
    event_loop
        .handle()
        .insert_source(ev_rx, |event, _, queue| {
            if let calloop::channel::Event::Msg(ev) = event {
                queue.push_back(ev);
            }
        })
        .expect("insert event channel");
    let mut queue = VecDeque::new();

    let cmd_tx = start(store, ev_tx).expect("start plugin worker");
    cmd_tx
        .send(Command::Refresh {
            enabled: true,
            offline: false,
            reload: None,
        })
        .expect("send refresh");
    let Event::Snapshot {
        plugins,
        views,
        parked,
        ..
    } = next_event(&mut event_loop, &mut queue)
    else {
        panic!("expected initial Snapshot");
    };
    assert!(!parked);
    assert_eq!(plugins.len(), 2);
    assert_eq!(plugins[1].id, "healthy");
    let points = plugins[1]
        .extension_points
        .iter()
        .map(|point| point.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        points,
        [
            "bar_widget",
            "desktop_widget",
            "panel",
            "cc_shortcut",
            "launcher_provider",
            "background_service"
        ]
    );
    for info in &plugins {
        assert_eq!(
            info.status,
            PluginStatus::Running,
            "plugin {} should start Running",
            info.id
        );
    }
    assert_eq!(
        views
            .get("flaky")
            .and_then(|v| v.bar.as_ref())
            .expect("flaky bar")
            .text,
        "flaky-ready"
    );

    // Failures #1 and #2: isolated without faulting flaky or stalling the worker.
    for probe in ["after-1", "after-2"] {
        cmd_tx
            .send(Command::Action {
                id: "flaky".into(),
                action: "trip".into(),
                args: Vec::new(),
            })
            .expect("send flaky action");
        cmd_tx
            .send(Command::Search {
                id: "flaky".into(),
                query: probe.into(),
            })
            .expect("query flaky between action errors");
        assert!(matches!(next_event(&mut event_loop, &mut queue),
            Event::Matches { id, items, .. } if id == "flaky" && items.is_empty()));
        cmd_tx
            .send(Command::Search {
                id: "healthy".into(),
                query: probe.into(),
            })
            .expect("send healthy barrier search");
        let Event::Matches { id, query, items } = next_event(&mut event_loop, &mut queue) else {
            panic!("expected Matches for healthy after {probe} (flaky must not fault yet)");
        };
        assert_eq!(id, "healthy");
        assert_eq!(query, probe);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text, format!("hit:{probe}"));
    }

    // Failure #3: escalates to Faulted and emits Event::Updated with view = None.
    cmd_tx
        .send(Command::Action {
            id: "flaky".into(),
            action: "trip".into(),
            args: Vec::new(),
        })
        .expect("send 3rd flaky action");
    let Event::Updated {
        info,
        view,
        effects,
    } = next_event(&mut event_loop, &mut queue)
    else {
        panic!("expected Updated event when flaky faults on 3rd error");
    };
    assert_eq!(info.id, "flaky");
    assert!(
        matches!(info.status, PluginStatus::Faulted { ref reason } if reason.contains("boom")),
        "expected Faulted containing 'boom', got {:?}",
        info.status
    );
    assert!(view.is_none(), "faulted plugin must clear its UI view");
    assert!(effects.is_empty());

    // Sibling healthy plugin remains fully responsive after flaky faults.
    cmd_tx
        .send(Command::Action {
            id: "healthy".into(),
            action: "ping".into(),
            args: Vec::new(),
        })
        .expect("send healthy action");
    let Event::Updated { info, view, .. } = next_event(&mut event_loop, &mut queue) else {
        panic!("expected Updated event from healthy plugin");
    };
    assert_eq!(info.id, "healthy");
    assert_eq!(info.status, PluginStatus::Running);
    assert_eq!(
        view.and_then(|v| v.bar).expect("healthy bar").text,
        "ack:ping"
    );

    cmd_tx
        .send(Command::Search {
            id: "healthy".into(),
            query: "still-alive".into(),
        })
        .expect("send healthy search after fault");
    let Event::Matches { id, items, .. } = next_event(&mut event_loop, &mut queue) else {
        panic!("expected Matches from healthy plugin after sibling fault");
    };
    assert_eq!(id, "healthy");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].text, "hit:still-alive");

    drop(cmd_tx);
}

#[test]
fn snapshot_parked_skips_worker_when_idle_and_yields_none_when_enabled() {
    let _guard = STORE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TestDir::new("parked");
    let src = dir.path().join("src");
    fs::create_dir(&src).expect("source directory");
    fs::write(
        src.join("plugin.toml"),
        "id = 'parked_sample'\nversion = '1.0'\napi_version = 1\nentry = 'entry.luau'\nextension_points = ['bar_widget']\n",
    )
    .expect("manifest");
    fs::write(
        src.join("entry.luau"),
        "return { bar_widget = { text = 'idle' } }\n",
    )
    .expect("entry");

    let store = PluginStore::at(dir.path().join("installed"));
    assert_eq!(
        store
            .install(&src.to_string_lossy(), None)
            .expect("install"),
        "parked_sample"
    );

    let Event::Snapshot {
        plugins,
        views,
        cleanup,
        parked,
        ..
    } = snapshot_parked(&store, true, false)
        .expect("parked snapshot")
        .expect("disabled store should not need a worker")
    else {
        panic!("expected Snapshot event");
    };
    assert!(parked);
    assert!(views.is_empty());
    assert!(cleanup.is_empty());
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].id, "parked_sample");
    assert_eq!(plugins[0].status, PluginStatus::Disabled);

    store
        .set_enabled("parked_sample", true, None)
        .expect("enable plugin");
    assert!(snapshot_parked(&store, true, false)
        .expect("check enabled grants")
        .is_none());

    let Event::Snapshot {
        plugins, parked, ..
    } = snapshot_parked(&store, false, false)
        .expect("globally disabled snapshot")
        .expect("globally disabled plugins should stay parked")
    else {
        panic!("expected Snapshot event");
    };
    assert!(parked);
    assert_eq!(plugins[0].status, PluginStatus::Disabled);

    fs::write(store.root().join("enabled.toml"), "invalid = [").expect("corrupt enabled.toml");
    assert!(snapshot_parked(&store, true, false).is_err());
}
