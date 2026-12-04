use crate::dmenu_ipc::MAX_FRAME;
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

pub fn run_cli(
    args: impl IntoIterator<Item = String>,
    input: impl Read,
    mut output: impl Write,
) -> io::Result<bool> {
    let mut prompt = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                writeln!(output, "Usage: kaze-shell dmenu [--prompt TEXT]\nRead launcher choices from stdin and print the selection.")?;
                return Ok(true);
            }
            "--prompt" | "-p" if prompt.is_none() => {
                prompt = Some(args.next().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "missing prompt text")
                })?);
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unknown or duplicate dmenu option",
                ))
            }
        }
    }
    run(
        &crate::dmenu_socket_path::resolve_dmenu_socket_path()?,
        prompt.as_deref().unwrap_or_default(),
        input,
        output,
    )
}

pub fn run(
    path: &Path,
    prompt: &str,
    input: impl Read,
    mut output: impl Write,
) -> io::Result<bool> {
    if prompt.contains(['\r', '\n']) || prompt.len() >= MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid prompt",
        ));
    }
    let mut frame = Vec::from(prompt.as_bytes());
    frame.push(b'\n');
    input
        .take((MAX_FRAME + 1 - frame.len()) as u64)
        .read_to_end(&mut frame)?;
    if frame.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "too many candidates",
        ));
    }
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(&frame)?;
    stream.shutdown(Shutdown::Write)?;
    let mut response = Vec::new();
    stream
        .take((MAX_FRAME + 1) as u64)
        .read_to_end(&mut response)?;
    if response.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "selection too long",
        ));
    }
    output.write_all(&response)?;
    Ok(!response.is_empty())
}
