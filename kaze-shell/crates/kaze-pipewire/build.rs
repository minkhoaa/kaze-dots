use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, Output};

fn run(command: &mut Command) -> Output {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn main() {
    println!("cargo:rerun-if-changed=src/native.c");
    for name in ["CC", "AR", "PKG_CONFIG"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("build output directory"));
    let pkg_config = env::var_os("PKG_CONFIG").unwrap_or_else(|| OsString::from("pkg-config"));
    let cc = env::var_os("CC").unwrap_or_else(|| OsString::from("cc"));
    let ar = env::var_os("AR").unwrap_or_else(|| OsString::from("ar"));
    let packages = ["libpipewire-0.3", "wireplumber-0.5", "gio-2.0"];
    let flags = run(Command::new(&pkg_config).arg("--cflags").args(packages));
    let object = out.join("native.o");
    let library = out.join("libkaze_media_native.a");
    run(Command::new(cc)
        .args(["-std=gnu11", "-fPIC", "-O2", "-Wall", "-Wextra", "-Werror"])
        .args(String::from_utf8_lossy(&flags.stdout).split_whitespace())
        .args(["-c", "src/native.c", "-o"])
        .arg(&object));
    run(Command::new(ar).arg("crs").arg(&library).arg(&object));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=kaze_media_native");
    let output = run(Command::new(pkg_config).arg("--libs").args(packages));
    for flag in String::from_utf8_lossy(&output.stdout).split_whitespace() {
        if let Some(name) = flag.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={name}");
        } else if let Some(path) = flag.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={path}");
        } else {
            println!("cargo:rustc-link-arg={flag}");
        }
    }
}
