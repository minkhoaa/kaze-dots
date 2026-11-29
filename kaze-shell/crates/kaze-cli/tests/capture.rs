use kaze_ipc::{IpcRequest, IpcResponse, IpcServer};
use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn installed_capture_helper_dispatches_to_the_private_socket() -> io::Result<()> {
    let dir = std::env::temp_dir().join(format!("kaze-capture-cli-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let binary = env!("CARGO_BIN_EXE_kaze-shell");
    let path_bin = dir.join("path-bin");
    fs::create_dir(&path_bin)?;
    std::os::unix::fs::symlink(binary, path_bin.join("kaze-shell"))?;
    let repo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let helper = dir.join("kaze-capture");
    std::os::unix::fs::symlink(format!("{repo}/bin/kaze-capture"), &helper)?;
    let server = IpcServer::bind(dir.join("kaze/shell.sock")).map_err(io::Error::other)?;

    let photo = dir.join("photo's source.png").display().to_string();
    for (mut cmd, args, ipc_cmd, expected_args) in [
        (
            Command::new(binary),
            &[
                "annotate",
                "photo's source.png",
                "--output",
                "edited photo.png",
            ][..],
            "annotate",
            vec![
                photo.clone(),
                "--output".into(),
                dir.join("edited photo.png").display().to_string(),
            ],
        ),
        (
            Command::new(&helper),
            &[][..],
            "capture",
            vec!["region".into()],
        ),
        (
            Command::new(&helper),
            &["--annotate", "photo's source.png"][..],
            "annotate",
            vec![photo],
        ),
    ] {
        cmd.current_dir(&dir)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("XDG_DATA_HOME", dir.join("empty-data"))
            .env_remove("LUA_PATH")
            .env_remove("LUA_PATH_5_4")
            .env_remove("KAZE_SOCK")
            .env("PATH", format!("{}:/usr/bin:/bin", path_bin.display()))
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
        assert_eq!(
            request,
            Some(IpcRequest {
                cmd: ipc_cmd.into(),
                args: expected_args,
            })
        );
    }
    drop(server);
    fs::remove_dir_all(dir)
}
