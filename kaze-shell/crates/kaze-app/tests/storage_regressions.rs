#![deny(clippy::unwrap_used)]

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Output};

fn cli(home: &Path, args: &[&str]) -> io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_kaze-shell"))
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CONFIG_DIRS", home.join("system"))
        .args(args)
        .output()
}

#[test]
fn inspection_and_key_init_do_not_create_or_migrate_settings() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let state = home.path().join("state/kaze-shell");
    let settings = state.join("settings.toml");
    let sidecar = state.join("state.toml");
    let legacy = "[dock]\nenabled = true\n";
    let original = "[config_migration_reminders]\nlast_reminder = 'old'\n";
    for present in [false, true] {
        if present {
            fs::write(&settings, legacy)?;
            fs::write(&sidecar, original)?;
        }
        for args in [
            &["config", "validate"][..],
            &["config", "export"],
            &["config", "export", "full"],
            &["doctor", "--offline"],
            &["storage-key-init"],
        ] {
            let output = cli(home.path(), args)?;
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            if present {
                assert_eq!(fs::read_to_string(&settings)?, legacy);
                assert_eq!(fs::read_to_string(&sidecar)?, original);
            } else {
                assert!(!settings.exists());
                assert!(!sidecar.exists());
            }
        }
    }
    assert!(state.join("storage.key").is_file());
    Ok(())
}

#[test]
fn credential_export_reads_configured_and_installed_manifests_or_fails_closed() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let config = home.path().join("config/kaze-shell");
    let source = home.path().join("source");
    let plugin = source.join("sample");
    let installed = home.path().join("data/kaze-shell/plugins/sample");
    fs::create_dir_all(&config)?;
    fs::create_dir_all(&plugin)?;
    fs::create_dir_all(installed.parent().expect("plugins"))?;
    let config_path = config.join("config.toml");
    fs::write(
        &config_path,
        format!(
            r#"
[plugins]
enabled = ["example/sample"]
[[plugins.source]]
name = "sample"
kind = "path"
location = "{}"
[plugin_settings."example/sample"]
token = "private-token"
label = "public-label"
[widget.meter]
type = "example/sample:meter"
password = "private-password"
[desktop_widgets.widget.weather]
type = "example/sample:weather"
[desktop_widgets.widget.weather.settings]
api_key = "private-api-key"
"#,
            source.display()
        ),
    )?;
    let manifest = r#"
id = "example/sample"
name = "Sample"
version = "1.0.0"
plugin_api = 60
[[setting]]
key = "token"
label_key = "token"
default = ""
secret = true
[[setting]]
key = "label"
label_key = "label"
default = ""
[[widget]]
id = "meter"
entry = "main.luau"
[[widget.setting]]
key = "password"
label_key = "password"
default = ""
secret = true
[[desktop_widget]]
id = "weather"
entry = "weather.luau"
[[desktop_widget.setting]]
key = "api_key"
label_key = "key"
default = ""
secret = true
"#;
    fs::write(plugin.join("plugin.toml"), manifest)?;
    for mode in ["omit", "blank"] {
        let out = cli(home.path(), &["config", "export", "--credentials", mode])?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let raw = String::from_utf8(out.stdout).expect("output");
        assert!(!raw.contains("private-"));
        let full = cli(
            home.path(),
            &["config", "export", "full", "--credentials", mode],
        )?;
        assert!(
            full.status.success(),
            "{}",
            String::from_utf8_lossy(&full.stderr)
        );
        let effective = String::from_utf8(full.stdout).expect("effective output");
        assert!(effective.contains("public-label"));
        assert!(!effective.contains("private-"));
        let table = raw.parse::<toml::Table>().expect("TOML");
        let settings = &table["plugin_settings"]["example/sample"];
        assert_eq!(settings["label"].as_str(), Some("public-label"));
        for (section, key) in [
            (settings, "token"),
            (&table["widget"]["meter"], "password"),
            (
                &table["desktop_widgets"]["widget"]["weather"]["settings"],
                "api_key",
            ),
        ] {
            assert_eq!(
                section.get(key).and_then(toml::Value::as_str),
                (mode == "blank").then_some("")
            );
        }
        if mode == "omit" {
            fs::rename(&plugin, &installed)?;
        }
    }
    let path = installed.join("plugin.toml");
    let disabled =
        fs::read_to_string(&config_path)?.replace("enabled = [\"example/sample\"]", "enabled = []");
    fs::write(&config_path, disabled)?;
    let out = cli(home.path(), &["config", "export", "--credentials", "omit"])?;
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("private-"));
    fs::remove_file(&path)?;
    for mode in ["omit", "blank"] {
        let out = cli(home.path(), &["config", "export", "--credentials", mode])?;
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("manifest"));
        fs::write(&path, "bad manifest")?;
    }
    fs::write(
        &config_path,
        "[widget.meter]\ntype = 'example/sample:meter'\npassword = 'private-password'\n",
    )?;
    let out = cli(home.path(), &["config", "export", "--credentials", "omit"])?;
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    Ok(())
}
