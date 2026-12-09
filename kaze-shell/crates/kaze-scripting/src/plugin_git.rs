use crate::plugin_source_paths::valid_relative_file;
use kaze_system::process::{self, EnvOverride, RunOptions};
use std::{fs, path::Path, time::Duration};

pub fn available() -> bool {
    process::command_exists("git")
}

fn run(
    repo: Option<&Path>,
    args: &[&str],
    network: bool,
    local_only: bool,
    max_output_bytes: usize,
    index: Option<&Path>,
) -> Result<Vec<u8>, String> {
    let mut argv = vec![
        "git".into(),
        "-c".into(),
        "credential.interactive=false".into(),
        "-c".into(),
        "core.hooksPath=/dev/null".into(),
        "-c".into(),
        "core.symlinks=false".into(),
        "-c".into(),
        "core.fsmonitor=false".into(),
        "-c".into(),
        "submodule.recurse=false".into(),
        "-c".into(),
        "protocol.ext.allow=never".into(),
        "-c".into(),
        "http.lowSpeedLimit=1000".into(),
        "-c".into(),
        "http.lowSpeedTime=20".into(),
    ];
    if let Some(repo) = repo {
        argv.extend(["-C".into(), repo.as_os_str().to_owned()]);
    }
    argv.extend(args.iter().map(std::ffi::OsString::from));
    let mut env: Vec<EnvOverride> = [
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_ASKPASS", "/bin/false"),
        ("SSH_ASKPASS_REQUIRE", "never"),
        ("GIT_SSH_COMMAND", "ssh -oBatchMode=yes"),
    ]
    .into_iter()
    .map(|(name, value)| (name.into(), Some(value.into())))
    .collect();
    if local_only {
        env.push(("GIT_NO_LAZY_FETCH".into(), Some("1".into())));
        env.push(("GIT_ALLOW_PROTOCOL".into(), Some("".into())));
    }
    if let Some(index) = index {
        env.push(("GIT_INDEX_FILE".into(), Some(index.as_os_str().to_owned())));
    }
    let result = process::run(
        &argv,
        &RunOptions {
            timeout: Some(Duration::from_secs(if network { 60 } else { 20 })),
            max_output_bytes,
            env: &env,
            ..RunOptions::default()
        },
    )
    .map_err(|e| e.to_string())?;
    if result.timed_out {
        return Err("git timed out".into());
    }
    if !result.success() {
        return Err(format!(
            "git exited {}: {}",
            result.exit_code,
            String::from_utf8_lossy(&result.err).trim()
        ));
    }
    if result.out_truncated {
        return Err("git output exceeds limit".into());
    }
    Ok(result.out)
}

pub fn is_commit_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn utf8(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or_else(|| "path is not UTF-8".into())
}

pub fn clone_blobless(url: &str, destination: &Path) -> Result<(), String> {
    run(
        None,
        &[
            "clone",
            "--origin",
            "origin",
            "--filter=blob:none",
            "--no-checkout",
            "--",
            url,
            utf8(destination)?,
        ],
        true,
        false,
        65536,
        None,
    )
    .map(drop)
}

pub fn ensure_repo(repo: &Path, url: &str) -> Result<(), String> {
    if repo.join(".git").is_dir() {
        run(
            Some(repo),
            &["remote", "set-url", "--", "origin", url],
            false,
            true,
            65536,
            None,
        )
        .map(drop)
    } else {
        fs::create_dir_all(repo.parent().ok_or("repository path has no parent")?)
            .map_err(|e| e.to_string())?;
        clone_blobless(url, repo)
    }
}

pub fn fetch(repo: &Path) -> Result<(), String> {
    run(Some(repo), &["fetch", "origin"], true, false, 65536, None).map(drop)
}

pub fn show_file(
    repo: &Path,
    file: &str,
    revision: &str,
    local_only: bool,
) -> Result<Vec<u8>, String> {
    if !is_commit_sha(revision) || !valid_relative_file(file) {
        return Err("invalid revision or repository file".into());
    }
    run(
        Some(repo),
        &["cat-file", "blob", &format!("{revision}:{file}")],
        false,
        local_only,
        4 * 1024 * 1024,
        None,
    )
}

pub fn has_path(repo: &Path, file: &str, revision: &str) -> bool {
    is_commit_sha(revision)
        && valid_relative_file(file)
        && run(
            Some(repo),
            &["cat-file", "-e", &format!("{revision}:{file}")],
            false,
            true,
            65536,
            None,
        )
        .is_ok()
}

pub fn export_subdir(
    repo: &Path,
    revision: &str,
    subdir: &str,
    work_tree: &Path,
) -> Result<(), String> {
    if !is_commit_sha(revision) || !crate::plugin_id::is_valid_plugin_id_segment(subdir) {
        return Err("invalid revision or repository subdirectory".into());
    }
    let tree = work_tree.canonicalize().map_err(|e| e.to_string())?;
    let index = tree.join(".git-index");
    let result = run(
        Some(repo),
        &[
            "--work-tree",
            utf8(&tree)?,
            "checkout",
            revision,
            "--",
            subdir,
        ],
        true,
        false,
        65536,
        Some(&index),
    );
    let _ = fs::remove_file(index);
    result.map(drop)
}

fn revision(repo: &Path, name: &str) -> Result<String, String> {
    let output = run(
        Some(repo),
        &["rev-parse", "--verify", name],
        false,
        true,
        65536,
        None,
    )?;
    let value = String::from_utf8_lossy(&output).trim().to_owned();
    if !is_commit_sha(&value) {
        return Err("git did not return a commit SHA".into());
    }
    Ok(value)
}

pub fn head_revision(repo: &Path) -> Result<String, String> {
    revision(repo, "HEAD")
}
pub fn remote_head(repo: &Path) -> Result<String, String> {
    revision(repo, "FETCH_HEAD")
}
pub fn set_head(repo: &Path, revision: &str) -> Result<(), String> {
    if !is_commit_sha(revision) {
        return Err("invalid revision".into());
    }
    run(
        Some(repo),
        &["update-ref", "HEAD", revision],
        false,
        true,
        65536,
        None,
    )
    .map(drop)
}
