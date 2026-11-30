use std::os::unix::fs::{symlink, PermissionsExt};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kaze_core::Color;

use super::*;

static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

struct TestHome(PathBuf);

impl TestHome {
    fn new() -> Self {
        loop {
            let sequence = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
            let root =
                env::temp_dir().join(format!("kaze-theme-test-{}-{sequence}", std::process::id()));
            match fs::create_dir(&root) {
                Ok(()) => return Self(root),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create test home: {err}"),
            }
        }
    }

    fn engine(&self) -> TemplateEngine {
        let home = self.0.join("home");
        TemplateEngine::new(
            home.clone(),
            home.join("cfg"),
            home.join("data"),
            home.join("state"),
            home.join("cache"),
        )
    }

    fn put(directory: &Path, name: &str, content: &str) {
        fs::create_dir_all(directory).expect("create test directory");
        fs::write(directory.join(name), content).expect("write test file");
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn enabled(ids: &[&str]) -> Vec<String> {
    ids.iter().map(ToString::to_string).collect()
}

#[test]
fn material_roles_render_with_all_color_formats_and_validate_expressions() {
    let mut palette = ResolvedPalette::kanagawa();
    palette.dark.primary = "#1A2b3C".into();
    let source = "{{mode}} {{theme.name}} {{primary.hex}} {{primary.hex_stripped}} {{primary.rgb}} {{primary.rgba(0.8)}}";
    assert_eq!(
        render_template(source, &palette, ThemeMode::Dark).expect("valid expressions"),
        "dark Kanagawa #1a2b3c 1a2b3c rgb(26, 43, 60) rgba(26, 43, 60, 0.8)"
    );
    for source in [
        "{{unknown.hex}}",
        "{{primary.rgba(NaN)}}",
        "{{primary.rgba(1.1)}}",
        "{{mode",
    ] {
        assert!(
            render_template(source, &palette, ThemeMode::Dark).is_err(),
            "{source}"
        );
    }
    palette.dark.primary = "a\u{e9}123".into();
    assert!(render_template("{{primary.hex}}", &palette, ThemeMode::Dark).is_err());
}

#[test]
fn builtins_generate_files_for_each_target_and_remove_disabled_outputs() {
    let home = TestHome::new();
    let mut engine = home.engine();
    let palette = ResolvedPalette::from_seed("test", Color::rgba(26, 43, 60, 255));
    let results = engine.apply(&palette, ThemeMode::Dark, &enabled(BUILTIN_TEMPLATES));
    assert_eq!(results.len(), BUILTIN_TEMPLATES.len());
    let mut paths = Vec::new();
    for result in results {
        assert!(result.ok, "{result:?}");
        let path = result.path.expect("written path");
        let body = fs::read_to_string(&path).expect("generated template");
        assert!(!body.is_empty());
        if matches!(result.id.as_str(), "yazi" | "alacritty") {
            toml::from_str::<toml::Value>(&body).expect("valid TOML");
        }
        paths.push(path);
    }
    let mut engine = home.engine();
    let disabled = engine.apply(&palette, ThemeMode::Dark, &[]);
    assert_eq!(disabled.len(), BUILTIN_TEMPLATES.len());
    assert!(disabled.iter().all(|result| result.ok), "{disabled:?}");
    assert!(paths.iter().all(|path| !path.exists()));
}

#[test]
fn hooks_retry_and_timeout_independently_and_undo_runs_once_after_restart() {
    let home = TestHome::new();
    let mut engine = home.engine();
    let [user, community] = engine.template_dirs();
    TestHome::put(
        &user,
        "working.toml",
        r#"
output_path = "results/user.txt"
body = "{{mode}}"
retry = 2
timeout_ms = 500
backoff_ms = 10
pre_hook = "printf 'pre\\n' >> pre.log"
post_hook = "printf 'post\\n' >> post.log; [ \"$(wc -l < post.log)\" -eq 2 ]"
undo_hook = "printf 'undo\\n' >> undo.log"
"#,
    );
    TestHome::put(
        &community,
        "slow.toml",
        r#"
output_path = "results/slow.txt"
body = "generated"
post_hook = { command = "sleep 15 & wait", timeout_ms = 40 }
"#,
    );
    let original = engine.config_home.join("results/user.txt");
    TestHome::put(
        original.parent().expect("parent"),
        "user.txt",
        "hand-written",
    );
    fs::set_permissions(&original, fs::Permissions::from_mode(0o640))
        .expect("original permissions");
    let palette = ResolvedPalette::kanagawa();
    let start = Instant::now();
    let results = engine.apply(&palette, ThemeMode::Dark, &enabled(&["slow", "working"]));
    assert!(start.elapsed() < Duration::from_secs(3));
    assert!(!results[0].ok);
    assert!(
        results[0].message.contains("post_hook: timed out"),
        "{results:?}"
    );
    assert!(results[1].ok, "{results:?}");
    assert_eq!(
        fs::read_to_string(user.join("pre.log")).expect("pre hook"),
        "pre\n"
    );
    assert_eq!(
        fs::read_to_string(user.join("post.log")).expect("post hook"),
        "post\npost\n"
    );
    assert_eq!(fs::read_to_string(&original).expect("output"), "dark");
    assert_eq!(
        fs::metadata(&original)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
    let mut restarted = home.engine();
    assert!(restarted
        .apply(&palette, ThemeMode::Dark, &[])
        .iter()
        .all(|result| result.ok));
    assert!(restarted.undo("working").ok);
    assert_eq!(
        fs::read_to_string(user.join("undo.log")).expect("undo hook"),
        "undo\n"
    );
    assert_eq!(
        fs::read_to_string(&original).expect("restored"),
        "hand-written"
    );
    assert!(fs::read_dir(original.parent().expect("parent"))
        .expect("list outputs")
        .all(|entry| !entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .contains(".tmp")));
}

#[test]
fn dynamic_paths_expand_mode_and_restore_the_previous_target() {
    let home = TestHome::new();
    let mut engine = home.engine();
    let [user, _] = engine.template_dirs();
    TestHome::put(
        &user,
        "dynamic.toml",
        r#"
output_path_dynamic = "${XDG_DATA_HOME}/{{theme.name}}/{{mode}}.txt"
input_path = "source.txt"
"#,
    );
    TestHome::put(&user, "source.txt", "{{mode}} {{surface.hex}}");
    let palette = ResolvedPalette::kanagawa();
    let dark_path = engine.data_home.join("Kanagawa/dark.txt");
    TestHome::put(dark_path.parent().expect("parent"), "dark.txt", "old");
    let active = enabled(&["dynamic"]);
    let dark = engine.apply(&palette, ThemeMode::Dark, &active);
    assert!(dark[0].ok, "{dark:?}");
    assert_eq!(
        fs::read_to_string(&dark_path).expect("dark output"),
        "dark #1f1f28"
    );
    let light = engine.apply(&palette, ThemeMode::Light, &active);
    assert!(light[0].ok, "{light:?}");
    assert_eq!(
        fs::read_to_string(&dark_path).expect("previous target restored"),
        "old"
    );
    let light_path = engine.data_home.join("Kanagawa/light.txt");
    assert_eq!(
        fs::read_to_string(light_path).expect("light output"),
        "light #f2ecbc"
    );
}

#[test]
fn denies_symlink_and_parent_escapes_and_preserves_manual_changes() {
    let home = TestHome::new();
    let mut engine = home.engine();
    let [user, _] = engine.template_dirs();
    let outside = home.0.join("outside");
    fs::create_dir(&outside).expect("outside dir");
    TestHome::put(
        &user,
        "symlink.toml",
        "output_path = \"link/output\"\nbody = \"result\"\n",
    );
    symlink(&outside, engine.config_home.join("link")).expect("symlink");
    TestHome::put(
        &user,
        "traversal.toml",
        "output_path = \"../../outside/output\"\nbody = \"unsafe\"\n",
    );
    TestHome::put(
        &user,
        "manual.toml",
        "output_path = \"manual.txt\"\nbody = \"generated\"\n",
    );
    TestHome::put(
        &user,
        "outside.toml",
        &format!(
            "output_path = {:?}\nallow_outside_home = true\nbody = \"explicit\"\n",
            outside.join("permitted").to_str().expect("UTF-8")
        ),
    );
    let palette = ResolvedPalette::kanagawa();
    let results = engine.apply(
        &palette,
        ThemeMode::Dark,
        &enabled(&["symlink", "traversal", "manual", "outside"]),
    );
    assert!(!results[0].ok && !results[1].ok, "{results:?}");
    assert!(results[2].ok && results[3].ok, "{results:?}");
    assert!(!outside.join("output").exists());
    assert_eq!(
        fs::read_to_string(outside.join("permitted")).expect("explicit opt-in"),
        "explicit"
    );
    let manual = engine.config_home.join("manual.txt");
    fs::write(&manual, "external edit").expect("manual change");
    let results = engine.apply(&palette, ThemeMode::Light, &enabled(&["manual"]));
    let conflict = results
        .iter()
        .find(|result| result.id == "manual")
        .expect("manual template");
    assert!(!conflict.ok && conflict.message.contains("preserved manual changes"));
    assert!(engine.undo("manual").ok);
    assert_eq!(
        fs::read_to_string(&manual).expect("manual output still present"),
        "external edit"
    );
}
