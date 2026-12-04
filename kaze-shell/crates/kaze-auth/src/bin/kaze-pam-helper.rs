#![deny(clippy::unwrap_used)]

use kaze_auth::pam_authenticator::current_username;
use kaze_auth::pam_helper_protocol::{
    read_password, ProtocolError, Reply, Status, EXIT_PROTOCOL_ERROR, VERSION,
};
use libc::{c_char, c_int, c_void};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;
use std::ptr;
use zeroize::Zeroize;

const SUCCESS: c_int = 0;
const SYSTEM_ERR: c_int = 4;
const BUF_ERR: c_int = 5;
const CRED_INSUFFICIENT: c_int = 8;
const AUTHINFO_UNAVAIL: c_int = 9;
const USER_UNKNOWN: c_int = 10;
const CONV_ERR: c_int = 19;
const REFRESH_CRED: c_int = 0x10;
const SERVICE: &str = match option_env!("KAZE_SHELL_PAM_SERVICE") {
    Some(service) => service,
    None => "login",
};

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

#[repr(C)]
struct Conversation {
    callback:
        unsafe extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int,
    data: *mut c_void,
}

type Pam = *mut c_void;

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conv: *const Conversation,
        handle: *mut Pam,
    ) -> c_int;
    fn pam_end(handle: Pam, status: c_int) -> c_int;
    fn pam_authenticate(handle: Pam, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: Pam, flags: c_int) -> c_int;
    fn pam_setcred(handle: Pam, flags: c_int) -> c_int;
}

struct Handle(Pam, c_int);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { pam_end(self.0, self.1) };
        }
    }
}

struct Credential<'a> {
    password: &'a CStr,
    sent: bool,
}

unsafe extern "C" fn respond(
    count: c_int,
    messages: *mut *const Message,
    output: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    if !(1..=32).contains(&count) || messages.is_null() || output.is_null() || data.is_null() {
        return CONV_ERR;
    }
    unsafe {
        *output = ptr::null_mut();
        let credential = &mut *data.cast::<Credential<'_>>();
        let raw = libc::calloc(count as usize, std::mem::size_of::<Response>()).cast::<Response>();
        if raw.is_null() {
            return BUF_ERR;
        }
        let replies = std::slice::from_raw_parts_mut(raw, count as usize);
        let messages = std::slice::from_raw_parts(messages, count as usize);
        let mut code = SUCCESS;
        for (&message, reply) in messages.iter().zip(replies.iter_mut()) {
            let Some(message) = message.as_ref() else {
                code = CONV_ERR;
                break;
            };
            let text = match message.style {
                1 if !credential.sent => {
                    credential.sent = true;
                    credential.password
                }
                2 => c"",
                3 | 4 => continue,
                _ => {
                    code = CONV_ERR;
                    break;
                }
            };
            reply.text = libc::strdup(text.as_ptr());
            if reply.text.is_null() {
                code = BUF_ERR;
                break;
            }
        }
        if code == SUCCESS {
            *output = raw;
        } else {
            for reply in replies {
                if !reply.text.is_null() {
                    std::slice::from_raw_parts_mut(
                        reply.text.cast::<u8>(),
                        libc::strlen(reply.text),
                    )
                    .zeroize();
                    libc::free(reply.text.cast());
                }
            }
            libc::free(raw.cast());
        }
        code
    }
}

fn authenticate(password: &CStr) -> Reply {
    let Some(user) =
        current_username().and_then(|name| CString::new(name.as_os_str().as_bytes()).ok())
    else {
        return Reply {
            status: Status::UserUnavailable,
            pam_code: USER_UNKNOWN,
        };
    };
    let Some(service) = CString::new(SERVICE)
        .ok()
        .filter(|_| !SERVICE.is_empty() && !SERVICE.contains(['/', '\\', '"']))
    else {
        return Reply {
            status: Status::StartFailed,
            pam_code: SYSTEM_ERR,
        };
    };
    let mut credential = Credential {
        password,
        sent: false,
    };
    let conv = Conversation {
        callback: respond,
        data: ptr::from_mut(&mut credential).cast(),
    };
    let mut handle = Handle(ptr::null_mut(), SUCCESS);
    handle.1 = unsafe { pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut handle.0) };
    if handle.1 != SUCCESS || handle.0.is_null() {
        return Reply {
            status: Status::StartFailed,
            pam_code: handle.1,
        };
    }
    let mut code = unsafe { pam_authenticate(handle.0, 0) };
    if code == SUCCESS {
        let account = unsafe { pam_acct_mgmt(handle.0, 0) };
        if !matches!(account, SUCCESS | AUTHINFO_UNAVAIL | CRED_INSUFFICIENT) {
            code = account;
        }
    }
    handle.1 = if code == SUCCESS {
        unsafe { pam_setcred(handle.0, REFRESH_CRED) }
    } else {
        code
    };
    Reply {
        status: if code == SUCCESS {
            Status::Success
        } else {
            Status::Failed
        },
        pam_code: code,
    }
}

fn run(
    input: impl io::Read,
    mut output: impl Write,
    authenticate: impl FnOnce(&CStr) -> Reply,
) -> i32 {
    let password = match read_password(input) {
        Ok(password) => password,
        Err(ProtocolError::Version(_)) => {
            let _ = output.write_all(&[VERSION]);
            return EXIT_PROTOCOL_ERROR;
        }
        Err(_) => return EXIT_PROTOCOL_ERROR,
    };
    let Ok(credential) = CStr::from_bytes_with_nul(&password) else {
        return EXIT_PROTOCOL_ERROR;
    };
    let reply = authenticate(credential);
    drop(password);
    if reply.write(output).is_err() {
        EXIT_PROTOCOL_ERROR
    } else {
        reply.exit_code()
    }
}

fn main() -> ExitCode {
    let code = if std::env::args_os().len() == 1 {
        let mut input = unsafe { File::from_raw_fd(libc::STDIN_FILENO) };
        let output = unsafe { File::from_raw_fd(libc::STDOUT_FILENO) };
        run(&mut input, output, authenticate)
    } else {
        EXIT_PROTOCOL_ERROR
    };
    ExitCode::from(code as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_auth::pam_helper_protocol::request_header;

    #[test]
    fn helper_exposes_exact_protocol_without_pam() -> Result<(), ProtocolError> {
        let mut input = request_header(1)?.to_vec();
        input.push(b'x');
        let mut reply = vec![];
        let code = run(&input[..], &mut reply, |credential| {
            assert_eq!(credential, c"x");
            Reply {
                status: Status::Failed,
                pam_code: 7,
            }
        });
        assert_eq!(code, 1);
        assert_eq!(reply, [&[1, 1][..], &7_i32.to_ne_bytes()].concat());
        reply.clear();
        assert_eq!(run(&[3][..], &mut reply, |_| panic!("wrong version")), 2);
        assert_eq!(reply, [VERSION]);
        Ok(())
    }
}
