use super::*;
use kaze_core::plugin::{Permission, PluginManifest};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

const MANIFEST: &str = "id = 'sample'\nversion = '1.0'\napi_version = 1\nentry = 'entry.luau'\nextension_points = ['bar_widget', 'launcher_provider']\nprefix = '/sample'\npermissions = ['http']\n";

fn source(code: &str) -> Source {
    Source {
        manifest: toml::from_str::<PluginManifest>(MANIFEST).expect("valid manifest"),
        code: code.into(),
        fingerprint: [0; 32],
    }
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
