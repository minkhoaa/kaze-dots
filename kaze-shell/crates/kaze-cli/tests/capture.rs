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
    let helper = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../bin/kaze-capture");
    let socket = dir.join("custom.sock");
    let server = IpcServer::bind(socket.clone()).map_err(io::Error::other)?;

    for mut cmd in [Command::new(binary), Command::new(helper)] {
        cmd.current_dir(&dir)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("KAZE_SOCK", &socket)
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .stdout(Stdio::piped());
        if cmd.get_program() == binary {
            cmd.arg("annotate");
        } else {
            cmd.arg("--annotate");
        }
        cmd.args(["photo's source.png", "--output", "edited photo.png"]);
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
                cmd: "annotate".into(),
                args: vec![
                    dir.join("photo's source.png").display().to_string(),
                    "--output".into(),
                    dir.join("edited photo.png").display().to_string(),
                ],
            })
        );
    }
    drop(server);
    fs::remove_dir_all(dir)
}
