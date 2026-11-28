use std::io::{self, BufRead, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

pub const LIMIT: usize = 8 * 1024 * 1024;

pub fn connect(path: &Path) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_millis(150)))?;
    stream.set_write_timeout(Some(Duration::from_millis(150)))?;
    Ok(stream)
}

pub fn read_json_line<T: serde::de::DeserializeOwned>(
    reader: &mut impl BufRead,
) -> Result<T, String> {
    let mut line = Vec::new();
    reader
        .take(LIMIT as u64)
        .read_until(b'\n', &mut line)
        .map_err(|err| err.to_string())?;
    if line.last() != Some(&b'\n') {
        return Err("truncated or oversized compositor reply".into());
    }
    serde_json::from_slice(&line).map_err(|err| err.to_string())
}

pub fn receive(stream: &mut UnixStream, buffer: &mut Vec<u8>) -> io::Result<bool> {
    let mut bytes = [0; 8192];
    let mut total = 0;
    loop {
        match stream.read(&mut bytes) {
            Ok(0) => return Ok(true),
            Ok(n) if buffer.len().saturating_add(n) <= LIMIT => {
                buffer.extend_from_slice(&bytes[..n]);
                total += n;
                // Level-triggered sockets will get another turn. Don't monopolize calloop.
                if total >= 256 * 1024 {
                    return Ok(false);
                }
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "compositor event frame too large",
                ))
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
}
