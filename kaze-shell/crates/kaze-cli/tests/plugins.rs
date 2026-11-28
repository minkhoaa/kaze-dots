use std::{fs, io, process::Command};

#[test]
fn offline_plugin_list_publishes_declared_extension_points() -> io::Result<()> {
    let home = std::env::temp_dir().join(format!("kaze-plugin-cli-{}", std::process::id()));
    let source = home.join("source");
    fs::create_dir_all(&source)?;
    fs::write(
        source.join("plugin.toml"),
        "id = 'cli-sample'\nversion = '1.0'\napi_version = 1\nentry = 'main.luau'\nextension_points = ['desktop_widget', 'panel', 'background_service']\n",
    )?;
    fs::write(source.join("main.luau"), "return {}")?;
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kaze-shell"));
        cmd.env_clear().env("HOME", &home).arg("plugin");
        cmd
    };
    let install = cli().arg("install").arg(&source).output()?;
    assert!(install.status.success(), "{:?}", install);
    let list = cli().args(["list", "--json"]).output()?;
    assert!(list.status.success(), "{:?}", list);
    let json: serde_json::Value = serde_json::from_slice(&list.stdout).expect("plugin list JSON");
    assert_eq!(json[0]["id"], "cli-sample");
    assert_eq!(json[0]["state"], "disabled");
    assert_eq!(
        json[0]["extension_points"],
        serde_json::json!(["desktop_widget", "panel", "background_service"])
    );
    fs::remove_dir_all(home)
}
