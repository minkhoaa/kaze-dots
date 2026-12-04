use std::io::{self, Read, Write};

use serde_json::{json, Value};

pub const MAX_MESSAGE_SIZE: usize = 1024 * 1024;

pub fn write_message(out: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_MESSAGE_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native message exceeds 1 MiB",
        ));
    }
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

#[derive(Default)]
pub struct StdinReader {
    header: [u8; 4],
    header_read: usize,
    body: Vec<u8>,
    body_read: usize,
    eof: bool,
}

impl StdinReader {
    pub fn try_read(&mut self, input: &mut impl Read) -> io::Result<Option<Value>> {
        if self.eof {
            return Ok(None);
        }
        if self.header_read < self.header.len() {
            self.eof = fill(input, &mut self.header, &mut self.header_read)?;
            if self.eof || self.header_read < self.header.len() {
                return Ok(None);
            }
            let size = u32::from_le_bytes(self.header) as usize;
            if size > MAX_MESSAGE_SIZE {
                self.eof = true;
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "native message exceeds 1 MiB",
                ));
            }
            self.body.resize(size, 0);
        }
        self.eof = fill(input, &mut self.body, &mut self.body_read)?;
        if self.eof || self.body_read < self.body.len() {
            return Ok(None);
        }
        let result = match serde_json::from_slice(&self.body) {
            Ok(value) => value,
            Err(_) => json!({"action": "action:invalid"}),
        };
        self.header_read = 0;
        self.body_read = 0;
        Ok(Some(result))
    }

    pub fn eof(&self) -> bool {
        self.eof
    }
}

fn fill(input: &mut impl Read, bytes: &mut [u8], filled: &mut usize) -> io::Result<bool> {
    while *filled < bytes.len() {
        match input.read(&mut bytes[*filled..]) {
            Ok(0) => return Ok(true),
            Ok(count) => *filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}
