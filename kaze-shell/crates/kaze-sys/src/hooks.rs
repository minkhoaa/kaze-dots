use std::env;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

pub const MAX_HOOK_DEPTH: u32 = 3;

pub fn inherited_depth() -> u32 {
    env::var("KAZE_HOOK_DEPTH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .map(|depth| depth.min(u64::from(MAX_HOOK_DEPTH)) as u32)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct HookRequest {
    pub command: String,
    pub timeout_secs: u64,
    pub event: String,
    pub old: Option<String>,
    pub new: Option<String>,
    pub value: Option<String>,
    pub depth: u32,
}

pub(crate) async fn run_queue(mut queue: tokio::sync::mpsc::Receiver<HookRequest>) {
    while let Some(req) = queue.recv().await {
        run_hook(req).await;
    }
}

/// Wait for one hook off the UI loop; on timeout kill its process group and reap the child.
async fn run_hook(req: HookRequest) {
    let cur_depth = inherited_depth().max(req.depth);
    if cur_depth >= MAX_HOOK_DEPTH {
        eprintln!(
            "kaze-sys: skipping hook '{}' (KAZE_HOOK_DEPTH={} >= {MAX_HOOK_DEPTH})",
            req.event, cur_depth
        );
        return;
    }

    let mut cmd = Command::new("sh");
    cmd.args(["-c", &req.command])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .env("KAZE_HOOK_EVENT", &req.event)
        .env("KAZE_HOOK_DEPTH", (cur_depth + 1).to_string());
    for (key, value) in [
        ("KAZE_HOOK_OLD", req.old),
        ("KAZE_HOOK_NEW", req.new),
        ("KAZE_HOOK_VALUE", req.value),
    ] {
        if let Some(value) = value {
            cmd.env(key, value);
        } else {
            cmd.env_remove(key);
        }
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("kaze-sys: failed spawning hook '{}': {err}", req.event);
            return;
        }
    };

    let timeout = Duration::from_secs(req.timeout_secs.max(1));
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) if !status.success() => {
            eprintln!("kaze-sys: hook '{}' exited with {status}", req.event);
        }
        Ok(Ok(_)) => {}
        Ok(Err(err)) => {
            eprintln!("kaze-sys: hook '{}' wait error: {err}", req.event);
        }
        Err(_) => {
            if let Some(pid) = child.id() {
                if let Ok(pgid) = libc::pid_t::try_from(pid) {
                    // SAFETY: `pgid > 0` targets the isolated hook process group only.
                    unsafe {
                        libc::kill(-pgid, libc::SIGKILL);
                    }
                }
            }
            let _ = child.wait().await;
            eprintln!(
                "kaze-sys: hook '{}' timed out after {}s and was terminated",
                req.event,
                timeout.as_secs()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn serial_hooks_keep_running_after_failure_and_timeout_but_stop_at_depth_limit() {
        let dir = std::env::temp_dir().join(format!("kaze-hook-env-{}", std::process::id()));
        std::fs::create_dir(&dir).expect("isolated hook output");
        let marker = dir.join("events");
        let record = format!(
            "printf '%s|%s|%s|%s|%s\\n' \"$KAZE_HOOK_EVENT\" \"$KAZE_HOOK_OLD\" \"$KAZE_HOOK_NEW\" \"$KAZE_HOOK_VALUE\" \"$KAZE_HOOK_DEPTH\" >> '{}'",
            marker.display()
        );
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        for (event, command, depth) in [
            (
                "theme_mode_changed",
                format!("sleep 0.05; {record}; exit 1"),
                0,
            ),
            ("layout_changed", format!("{record}; sleep 30"), 1),
            ("dnd_changed", record.clone(), 2),
            ("started", record, 3),
        ] {
            tx.try_send(HookRequest {
                command,
                timeout_secs: 1,
                event: event.into(),
                old: Some("before".into()),
                new: Some("after".into()),
                value: Some("value".into()),
                depth,
            })
            .expect("queue hook");
        }
        drop(tx);
        let start = std::time::Instant::now();
        run_queue(rx).await;
        assert!(start.elapsed() < Duration::from_secs(4));
        let recorded = std::fs::read_to_string(&marker).expect("hook marker");
        assert_eq!(recorded, "theme_mode_changed|before|after|value|1\nlayout_changed|before|after|value|2\ndnd_changed|before|after|value|3\n");
        std::fs::remove_dir_all(dir).expect("test cleanup");
    }
}
