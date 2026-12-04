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
    let object = out.join("ical_bridge.o");
    run(
        Command::new(env::var_os("CC").unwrap_or_else(|| "cc".into()))
            .args(["-std=c11", "-O2", "-fPIC", "-c", "src/ical_bridge.c", "-o"])
            .arg(&object),
    )?;
    run(
        Command::new(env::var_os("AR").unwrap_or_else(|| "ar".into()))
            .arg("crs")
            .arg(out.join("libical_bridge.a"))
            .arg(object),
    )?;
    println!("cargo:rerun-if-changed=src/ical_bridge.c");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=AR");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=ical_bridge");
    println!("cargo:rustc-link-lib=ical");
    Ok(())
}
