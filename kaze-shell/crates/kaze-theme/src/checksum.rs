use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use sha2::{Digest, Sha256};

pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn sha256_file(path: impl AsRef<Path>) -> io::Result<String> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "checksum target is not a regular file",
        ));
    }
    let mut digest = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hex::encode(digest.finalize())),
            Ok(len) => digest.update(&buffer[..len]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn hashes_known_bytes() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn streams_binary_data_and_reports_unreadable_paths() -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut bytes = [0xff; 16_393];
        bytes[8191..8194].copy_from_slice(b"\0\r\n");
        bytes[16_392] = 1;
        file.write_all(&bytes)?;
        assert_eq!(sha256_file(file.path())?, sha256(&bytes));
        let dir = tempfile::tempdir()?;
        assert!(
            matches!(sha256_file(dir.path().join("missing")), Err(error) if error.kind() == io::ErrorKind::NotFound)
        );
        assert!(sha256_file(dir.path()).is_err());
        Ok(())
    }
}
