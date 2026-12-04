use std::io::{self, Read, Write};
use zeroize::Zeroizing;

pub const VERSION: u8 = 1;
pub const MAX_PASSWORD_BYTES: usize = 64 * 1024;
pub const EXIT_SUCCESS: i32 = 0;
pub const EXIT_FAILURE: i32 = 1;
pub const EXIT_PROTOCOL_ERROR: i32 = 2;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    Failed = 1,
    UserUnavailable = 2,
    StartFailed = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reply {
    pub status: Status,
    pub pam_code: i32,
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("PAM helper protocol version {0}, expected {VERSION}")]
    Version(u8),
    #[error("invalid PAM credential length")]
    Length,
    #[error("invalid PAM helper status {0}")]
    Status(u8),
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub fn request_header(len: usize) -> Result<[u8; 5], ProtocolError> {
    if len > MAX_PASSWORD_BYTES {
        return Err(ProtocolError::Length);
    }
    let [a, b, c, d] = (len as u32).to_ne_bytes();
    Ok([VERSION, a, b, c, d])
}

pub fn read_password(mut input: impl Read) -> Result<Zeroizing<Vec<u8>>, ProtocolError> {
    let mut version = [0];
    input.read_exact(&mut version)?;
    if version[0] != VERSION {
        return Err(ProtocolError::Version(version[0]));
    }
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let size = u32::from_ne_bytes(size) as usize;
    request_header(size)?;
    let mut value = Zeroizing::new(vec![0; size + 1]);
    input.read_exact(&mut value[..size])?;
    Ok(value)
}

impl Reply {
    pub fn decode([status, a, b, c, d]: [u8; 5]) -> Result<Self, ProtocolError> {
        let status = match status {
            0 => Status::Success,
            1 => Status::Failed,
            2 => Status::UserUnavailable,
            3 => Status::StartFailed,
            other => return Err(ProtocolError::Status(other)),
        };
        Ok(Self {
            status,
            pam_code: i32::from_ne_bytes([a, b, c, d]),
        })
    }

    pub fn write(self, mut output: impl Write) -> io::Result<()> {
        let [a, b, c, d] = self.pam_code.to_ne_bytes();
        output.write_all(&[VERSION, self.status as u8, a, b, c, d])
    }

    pub fn exit_code(self) -> i32 {
        if self.status == Status::Success {
            EXIT_SUCCESS
        } else {
            EXIT_FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_endian_wire_frames() -> Result<(), ProtocolError> {
        let mut frame = request_header(3)?.to_vec();
        frame.extend(b"abc");
        assert_eq!(&**read_password(&frame[..])?, b"abc\0");
        assert!(read_password(&frame[..7]).is_err());
        let reply = Reply {
            status: Status::Failed,
            pam_code: -42,
        };
        let mut frame = vec![];
        reply.write(&mut frame)?;
        assert_eq!(frame[0], VERSION);
        assert_eq!(
            Reply::decode([frame[1], frame[2], frame[3], frame[4], frame[5]])?,
            reply
        );
        Ok(())
    }

    #[test]
    fn rejects_bad_headers() {
        assert!(matches!(
            read_password(&[2][..]),
            Err(ProtocolError::Version(2))
        ));
        assert!(request_header(MAX_PASSWORD_BYTES + 1).is_err());
        assert!(Reply::decode([4; 5]).is_err());
    }
}
