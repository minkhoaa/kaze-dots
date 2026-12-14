#![deny(clippy::unwrap_used)]

use kaze_auth::pam_authenticator::current_username;
use kaze_auth::pam_helper_protocol::{
    read_password, ProtocolError, Reply, Status, EXIT_PROTOCOL_ERROR, VERSION,
};
use libc::{c_char, c_int, c_void};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;
use std::ptr;
use zeroize::Zeroize;

const SUCCESS: c_int = 0;
const SYSTEM_ERR: c_int = 4;
const BUF_ERR: c_int = 5;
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

fn evaluate_pam_outcome(
    auth: c_int,
    check_account: impl FnOnce() -> c_int,
    refresh_credentials: impl FnOnce() -> c_int,
) -> (Reply, c_int) {
    let mut code = auth;
    if code == SUCCESS {
        code = check_account();
    }
    if code == SUCCESS {
        code = refresh_credentials();
    }
    let reply = Reply {
        status: if code == SUCCESS {
            Status::Success
        } else {
            Status::Failed
        },
        pam_code: code,
    };
    (reply, code)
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
    let mut raw: Pam = ptr::null_mut();
    let start = unsafe { pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut raw) };
    if start != SUCCESS || raw.is_null() {
        return Reply {
            status: Status::StartFailed,
            pam_code: start,
        };
    }
    let mut handle = Handle(raw, SUCCESS);
    let (reply, pam_end_status) = evaluate_pam_outcome(
        unsafe { pam_authenticate(handle.0, 0) },
        || unsafe { pam_acct_mgmt(handle.0, 0) },
        || unsafe { pam_setcred(handle.0, REFRESH_CRED) },
    );
    handle.1 = pam_end_status;
    reply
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
        let (Ok(input), Ok(output)) = (
            io::stdin().as_fd().try_clone_to_owned().map(File::from),
            io::stdout().as_fd().try_clone_to_owned().map(File::from),
        ) else {
            return ExitCode::from(EXIT_PROTOCOL_ERROR as u8);
        };
        run(input, output, authenticate)
    } else {
        EXIT_PROTOCOL_ERROR
    };
    ExitCode::from(code as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaze_auth::pam_helper_protocol::request_header;
    use std::cell::Cell;

    const AUTH_ERR: c_int = 7;
    const CRED_INSUFFICIENT: c_int = 8;
    const AUTHINFO_UNAVAIL: c_int = 9;
    const NEW_AUTHTOK_REQD: c_int = 12;
    const ACCT_EXPIRED: c_int = 13;
    const CRED_UNAVAIL: c_int = 15;
    const CRED_ERR: c_int = 17;
    const IGNORE: c_int = 25;

    #[test]
    fn authentication_failure_skips_account_and_credentials() {
        let (reply, pam_end_status) = evaluate_pam_outcome(
            AUTH_ERR,
            || panic!("account check ran after authentication failed"),
            || panic!("credential refresh ran after authentication failed"),
        );
        assert_eq!(reply.status, Status::Failed);
        assert_eq!(reply.pam_code, AUTH_ERR);
        assert_eq!(pam_end_status, AUTH_ERR);
    }

    #[test]
    fn account_failure_skips_credentials() {
        for code in [
            CRED_INSUFFICIENT,
            AUTHINFO_UNAVAIL,
            NEW_AUTHTOK_REQD,
            ACCT_EXPIRED,
        ] {
            let (reply, pam_end_status) = evaluate_pam_outcome(
                SUCCESS,
                || code,
                || panic!("credential refresh ran after account check failed"),
            );
            assert_eq!(reply.status, Status::Failed);
            assert_eq!(reply.pam_code, code);
            assert_eq!(pam_end_status, code);
        }
    }

    #[test]
    fn credential_failure_is_reported_in_reply_and_pam_end_status() {
        for code in [CRED_ERR, USER_UNKNOWN, CRED_UNAVAIL, IGNORE] {
            let (reply, pam_end_status) = evaluate_pam_outcome(SUCCESS, || SUCCESS, || code);
            assert_eq!(reply.status, Status::Failed);
            assert_eq!(reply.pam_code, code);
            assert_eq!(pam_end_status, code);
        }
    }

    #[test]
    fn successful_account_check_and_credential_refresh_run_in_order() {
        let account_checked = Cell::new(false);
        let (reply, pam_end_status) = evaluate_pam_outcome(
            SUCCESS,
            || {
                account_checked.set(true);
                SUCCESS
            },
            || {
                assert!(account_checked.get());
                SUCCESS
            },
        );
        assert_eq!(reply.status, Status::Success);
        assert_eq!(reply.pam_code, SUCCESS);
        assert_eq!(pam_end_status, SUCCESS);
    }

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
