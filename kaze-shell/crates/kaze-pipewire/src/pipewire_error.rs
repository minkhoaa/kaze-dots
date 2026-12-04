use std::io;

#[derive(Debug, thiserror::Error)]
pub enum PipeWireError {
    #[error("PipeWire {operation}: {source}")]
    Native {
        operation: &'static str,
        source: io::Error,
    },
    #[error("PipeWire remote disconnected: {0}")]
    Disconnected(String),
    #[error("PipeWire error on object {id} ({code}): {message}")]
    Server { id: u32, code: i32, message: String },
    #[error("PipeWire connection is not ready")]
    NotReady,
    #[error("invalid PipeWire node {0}")]
    Node(u32),
    #[error("invalid audio argument")]
    Argument,
    #[error("audio operation could not be queued")]
    Capacity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorDisposition {
    Reconnect,
    StaleObject,
    Report,
}

pub fn classify_error(id: u32, result: i32) -> ErrorDisposition {
    if id == 0 && result == -libc::EPIPE {
        ErrorDisposition::Reconnect
    } else if result == -libc::ENOENT || result == -libc::ESTALE {
        ErrorDisposition::StaleObject
    } else {
        ErrorDisposition::Report
    }
}

impl PipeWireError {
    pub(crate) fn native(operation: &'static str, result: i32) -> Self {
        Self::Native {
            operation,
            source: io::Error::from_raw_os_error(result.saturating_abs()),
        }
    }

    pub(crate) fn check(operation: &'static str, result: i32) -> Result<(), Self> {
        if result < 0 {
            Err(Self::native(operation, result))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_reconnect_stale_and_report_errors() {
        assert_eq!(classify_error(0, -libc::EPIPE), ErrorDisposition::Reconnect);
        assert_eq!(
            classify_error(0, -libc::ENOENT),
            ErrorDisposition::StaleObject
        );
        assert_eq!(
            classify_error(37, -libc::ESTALE),
            ErrorDisposition::StaleObject
        );
        assert_eq!(classify_error(37, -libc::EPIPE), ErrorDisposition::Report);
        assert_eq!(classify_error(0, -libc::EACCES), ErrorDisposition::Report);
    }
}
