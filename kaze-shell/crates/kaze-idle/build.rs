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

fn tool(name: &str, default: &str) -> OsString {
    println!("cargo:rerun-if-env-changed={name}");
    env::var_os(name).unwrap_or_else(|| default.into())
}

fn main() {
    println!("cargo:rerun-if-changed=src/wayland_native.c");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("build output directory"));
    let pkg = tool("PKG_CONFIG", "pkg-config");
    let scanner = tool("WAYLAND_SCANNER", "wayland-scanner");
    let cc = tool("CC", "cc");
    let ar = tool("AR", "ar");
    let protocols = run(Command::new(&pkg).args(["--variable=pkgdatadir", "wayland-protocols"]));
    let protocols = PathBuf::from(String::from_utf8_lossy(&protocols.stdout).trim());
    let flags = run(Command::new(&pkg).args(["--cflags", "wayland-client"]));
    let compile = |source: PathBuf, name: &str| {
        let object = out.join(name).with_extension("o");
        run(Command::new(&cc)
            .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-fPIC"])
            .args(String::from_utf8_lossy(&flags.stdout).split_whitespace())
            .arg("-I")
            .arg(&out)
            .arg("-c")
            .arg(source)
            .arg("-o")
            .arg(&object));
        object
    };
    let mut objects = Vec::new();
    for (name, dir) in [
        ("ext-idle-notify-v1", "staging/ext-idle-notify"),
        ("idle-inhibit-unstable-v1", "unstable/idle-inhibit"),
        ("wlr-layer-shell-unstable-v1", ""),
        ("viewporter", "stable/viewporter"),
        ("xdg-shell", "stable/xdg-shell"),
    ] {
        let root = if dir.is_empty() {
            PathBuf::from("protocols")
        } else {
            protocols.join(dir)
        };
        let xml = root.join(name).with_extension("xml");
        println!("cargo:rerun-if-changed={}", xml.display());
        let header = out.join(name).with_extension("h");
        let source = out.join(name).with_extension("c");
        run(Command::new(&scanner)
            .arg("client-header")
            .arg(&xml)
            .arg(header));
        run(Command::new(&scanner)
            .arg("private-code")
            .arg(xml)
            .arg(&source));
        objects.push(compile(source, name));
    }
    objects.push(compile(
        PathBuf::from("src/wayland_native.c"),
        "wayland_native",
    ));
    run(Command::new(ar)
        .arg("crs")
        .arg(out.join("libkaze_idle_native.a"))
        .args(objects));
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=kaze_idle_native");
    let libs = run(Command::new(pkg).args(["--libs", "wayland-client"]));
    for flag in String::from_utf8_lossy(&libs.stdout).split_whitespace() {
        if let Some(name) = flag.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={name}");
        } else if let Some(path) = flag.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={path}");
        } else {
            println!("cargo:rustc-link-arg={flag}");
        }
    }
}
