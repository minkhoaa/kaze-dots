#![deny(clippy::unwrap_used)]

use std::{env, io, path::PathBuf, process::Command};

fn run(command: &mut Command) -> io::Result<()> {
    if command.status()?.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{command:?} failed")))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("missing OUT_DIR"))?);
    let object = out.join("qalculate_bridge.o");
    run(
        Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
            .args([
                "-std=c++17",
                "-O2",
                "-fPIC",
                "-c",
                "src/qalculate_bridge.cc",
                "-o",
            ])
            .arg(&object),
    )?;
    run(
        Command::new(env::var_os("AR").unwrap_or_else(|| "ar".into()))
            .arg("crs")
            .arg(out.join("libqalculate_bridge.a"))
            .arg(object),
    )?;
    println!("cargo:rerun-if-changed=src/qalculate_bridge.cc");
    println!("cargo:rerun-if-env-changed=CXX");
    println!("cargo:rerun-if-env-changed=AR");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=qalculate_bridge");
    println!("cargo:rustc-link-lib=qalculate");
    println!("cargo:rustc-link-lib=stdc++");
    Ok(())
}
