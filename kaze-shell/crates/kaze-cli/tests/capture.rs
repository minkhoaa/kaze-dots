use kaze_ipc::{IpcRequest, IpcResponse, IpcServer};
use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn capture_helper_and_annotate_send_paths_to_the_private_socket() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("kaze-capture-cli-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let binary = env!("CARGO_BIN_EXE_kaze-shell");
    std::os::unix::fs::symlink(binary, dir.join("kaze-shell"))?;
    let repo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let helper = dir.join("kaze-capture");
    std::os::unix::fs::symlink(format!("{repo}/bin/kaze-capture"), &helper)?;
    let data = dir.join("data");
    fs::create_dir_all(data.join("kaze-dots"))?;
    std::os::unix::fs::symlink(format!("{repo}/lua"), data.join("kaze-dots/lua"))?;
    let server = IpcServer::bind(dir.join("kaze/shell.sock")).map_err(io::Error::other)?;

    for (mut cmd, args) in [
        (
            Command::new(binary),
            &[
                "annotate",
                "photo's source.png",
                "--output",
                "edited photo.png",
            ][..],
        ),
        (
            Command::new(&helper),
            &["--annotate", "photo's source.png"][..],
        ),
    ] {
        cmd.current_dir(&dir)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("XDG_DATA_HOME", &data)
            .env_remove("KAZE_SOCK")
            .env("PATH", "/usr/bin:/bin")
            .stdout(Stdio::piped())
            .args(args);
        let child = cmd.spawn()?;
        let mut request = None;
        let deadline = Instant::now() + Duration::from_secs(4);
        while request.is_none() && Instant::now() < deadline {
            server.accept_and_dispatch(|req| {
                request = Some(req);
                IpcResponse::ok("opened")
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        let output = child.wait_with_output()?;
        assert!(output.status.success());
        assert_eq!(output.stdout, b"opened\n");
        let mut expected = vec![dir.join("photo's source.png").display().to_string()];
        if args.len() == 4 {
            expected.extend([
                "--output".into(),
                dir.join("edited photo.png").display().to_string(),
            ]);
        }
        assert_eq!(
            request,
            Some(IpcRequest {
                cmd: "annotate".into(),
                args: expected
            })
        );
    }
    drop(server);
    fs::remove_dir_all(dir)
}
