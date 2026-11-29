#![deny(clippy::unwrap_used)]

use std::ffi::{CStr, CString};
use std::io::{self, BufRead, Read, Write};
use std::os::raw::{c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::ptr;
use zeroize::Zeroizing;

#[repr(C)]
struct PamHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type PamConvFn = unsafe extern "C" fn(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int;

#[repr(C)]
struct PamConv {
    conv: Option<PamConvFn>,
    appdata_ptr: *mut c_void,
}

const PAM_SUCCESS: c_int = 0;
const PAM_OPEN_ERR: c_int = 1;
const PAM_SERVICE_ERR: c_int = 3;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_FAIL_DELAY: c_int = 10;

const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service_name: *const c_char,
        user: *const c_char,
        pam_conversation: *const PamConv,
        pamh: *mut *mut PamHandle,
    ) -> c_int;
    fn pam_end(pamh: *mut PamHandle, pam_status: c_int) -> c_int;
    fn pam_set_item(pamh: *mut PamHandle, item: c_int, value: *const c_void) -> c_int;
    fn pam_authenticate(pamh: *mut PamHandle, flags: c_uint) -> c_int;
    fn pam_acct_mgmt(pamh: *mut PamHandle, flags: c_uint) -> c_int;
    fn pam_strerror(pamh: *mut PamHandle, errnum: c_int) -> *const c_char;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PamOutcome {
    Authenticated,
    Failed(String),
}

pub fn default_pam_service_exists(service: &str) -> bool {
    if service.trim().is_empty() || service.contains('/') {
        return false;
    }
    Path::new("/etc/pam.d").join(service).exists()
        || Path::new("/usr/lib/pam.d").join(service).exists()
}

pub fn resolve_pam_service(preferred: &str, service_exists: impl Fn(&str) -> bool) -> String {
    let trimmed = preferred.trim();
    if trimmed.is_empty() {
        return "login".to_string();
    }
    if service_exists(trimmed) || !service_exists("login") {
        trimmed.to_string()
    } else {
        "login".to_string()
    }
}

pub fn current_username() -> String {
    if let Ok(u) = std::env::var("USER") {
        if !u.trim().is_empty() {
            return u;
        }
    }
    // SAFETY: `geteuid` and `getpwuid` are standard libc calls; pointer is checked non-null.
    unsafe {
        let uid = libc::geteuid();
        let pw = libc::getpwuid(uid);
        if !pw.is_null() && !(*pw).pw_name.is_null() {
            if let Ok(name) = CStr::from_ptr((*pw).pw_name).to_str() {
                if !name.trim().is_empty() {
                    return name.to_string();
                }
            }
        }
    }
    "user".to_string()
}

struct ConvState<'a> {
    password: &'a Zeroizing<String>,
    error_message: Option<String>,
    rejected: Option<&'a dyn Fn()>,
}

unsafe extern "C" fn pam_failure_delay(status: c_int, usec: c_uint, data: *mut c_void) {
    if status != PAM_SUCCESS && usec != 0 {
        // SAFETY: PAM passes back the live conversation's appdata pointer.
        if let Some(rejected) =
            unsafe { data.cast::<ConvState<'_>>().as_ref() }.and_then(|state| state.rejected)
        {
            rejected();
        }
        // Show feedback now, but keep PAM's randomized rate limit before another attempt.
        std::thread::sleep(std::time::Duration::from_micros(u64::from(usec)));
    }
}

unsafe extern "C" fn pam_conversation(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }

    // SAFETY: caller ensures `appdata_ptr` points to a live `ConvState` for the duration of PAM.
    let state = unsafe { &mut *(appdata_ptr as *mut ConvState<'_>) };
    let count = num_msg as usize;

    // SAFETY: libpam expects `resp` to be allocated with `calloc` and frees both `resp` and `resp[i].resp`.
    let responses =
        unsafe { libc::calloc(count, std::mem::size_of::<PamResponse>()) } as *mut PamResponse;
    if responses.is_null() {
        return PAM_BUF_ERR;
    }

    for i in 0..count {
        // SAFETY: `msg` holds `num_msg` message pointers supplied by libpam.
        let m_ptr = unsafe { *msg.add(i) };
        if m_ptr.is_null() {
            // SAFETY: free any strings allocated so far before returning error.
            unsafe {
                free_responses(responses, i);
            }
            return PAM_CONV_ERR;
        }
        // SAFETY: `m_ptr` is verified non-null above.
        let m = unsafe { &*m_ptr };
        match m.msg_style {
            PAM_PROMPT_ECHO_OFF | PAM_PROMPT_ECHO_ON => {
                let mut pw_bytes = Zeroizing::new(state.password.as_bytes().to_vec());
                if pw_bytes.contains(&0) {
                    // SAFETY: cleanup previously allocated entries.
                    unsafe {
                        free_responses(responses, i);
                    }
                    return PAM_CONV_ERR;
                }
                pw_bytes.push(0);
                // SAFETY: `strdup` allocates a `free()`-able buffer copied from NUL-terminated `pw_bytes`.
                let dup = unsafe { libc::strdup(pw_bytes.as_ptr() as *const c_char) };
                if dup.is_null() {
                    // SAFETY: cleanup previously allocated entries.
                    unsafe {
                        free_responses(responses, i);
                    }
                    return PAM_BUF_ERR;
                }
                // SAFETY: `responses` has `count` elements.
                unsafe {
                    (*responses.add(i)).resp = dup;
                    (*responses.add(i)).resp_retcode = 0;
                }
            }
            PAM_ERROR_MSG => {
                if !m.msg.is_null() {
                    // SAFETY: PAM guarantees NUL-terminated message strings.
                    if let Ok(text) = unsafe { CStr::from_ptr(m.msg) }.to_str() {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            state.error_message = Some(trimmed.to_string());
                        }
                    }
                }
            }
            PAM_TEXT_INFO => {}
            _ => {}
        }
    }

    // SAFETY: `resp` is non-null output pointer from libpam.
    unsafe {
        *resp = responses;
    }
    PAM_SUCCESS
}

unsafe fn free_responses(responses: *mut PamResponse, allocated: usize) {
    for j in 0..allocated {
        // SAFETY: freeing partial buffer entries on conversation abort.
        unsafe {
            let ptr = (*responses.add(j)).resp;
            if !ptr.is_null() {
                let len = libc::strlen(ptr);
                libc::explicit_bzero(ptr as *mut c_void, len);
                libc::free(ptr as *mut c_void);
            }
        }
    }
    // SAFETY: `responses` was allocated via `libc::calloc`.
    unsafe {
        libc::free(responses as *mut c_void);
    }
}

pub fn authenticate(
    preferred_service: &str,
    username: &str,
    password: Zeroizing<String>,
    rejected: &dyn Fn(),
) -> PamOutcome {
    let service = resolve_pam_service(preferred_service, default_pam_service_exists);
    let outcome = authenticate_with_service(&service, username, &password, Some(rejected));
    match outcome {
        Err(rc) if (rc == PAM_SERVICE_ERR || rc == PAM_OPEN_ERR) && service != "login" => {
            authenticate_with_service("login", username, &password, Some(rejected))
                .unwrap_or_else(|e| PamOutcome::Failed(format!("Authentication error ({e})")))
        }
        Err(rc) => PamOutcome::Failed(format!("Authentication error ({rc})")),
        Ok(res) => res,
    }
}

fn authenticate_with_service(
    service: &str,
    username: &str,
    password: &Zeroizing<String>,
    rejected: Option<&dyn Fn()>,
) -> Result<PamOutcome, c_int> {
    let c_service = CString::new(service).map_err(|_| PAM_SERVICE_ERR)?;
    let c_user = CString::new(username).map_err(|_| PAM_CONV_ERR)?;

    let mut conv_state = ConvState {
        password,
        error_message: None,
        rejected,
    };
    let conv = PamConv {
        conv: Some(pam_conversation),
        appdata_ptr: (&mut conv_state as *mut ConvState<'_>).cast::<c_void>(),
    };

    let mut pamh: *mut PamHandle = ptr::null_mut();
    // SAFETY: valid C strings and `PamConv` pointer passed for start.
    let start_rc = unsafe { pam_start(c_service.as_ptr(), c_user.as_ptr(), &conv, &mut pamh) };
    if start_rc != PAM_SUCCESS || pamh.is_null() {
        if !pamh.is_null() {
            // SAFETY: clean up failed handle if initialized.
            unsafe {
                pam_end(pamh, start_rc);
            }
        }
        return Err(start_rc);
    }

    if rejected.is_some() {
        // SAFETY: Linux-PAM expects the delay callback itself as the item value.
        unsafe { pam_set_item(pamh, PAM_FAIL_DELAY, pam_failure_delay as *const c_void) };
    }
    // SAFETY: `pamh` is valid until `pam_end`.
    let auth_rc = unsafe { pam_authenticate(pamh, 0) };
    let final_rc = if auth_rc == PAM_SUCCESS {
        // SAFETY: verify account validity when auth succeeds.
        unsafe { pam_acct_mgmt(pamh, 0) }
    } else {
        auth_rc
    };

    let err_detail = if final_rc != PAM_SUCCESS {
        conv_state.error_message.clone().or_else(|| {
            // SAFETY: `pam_strerror` returns static/handle-scoped message string.
            let p = unsafe { pam_strerror(pamh, final_rc) };
            if p.is_null() {
                None
            } else {
                // SAFETY: non-null string returned by libpam.
                unsafe { CStr::from_ptr(p) }
                    .to_str()
                    .ok()
                    .map(|s| s.to_string())
            }
        })
    } else {
        None
    };

    // SAFETY: always end PAM transaction.
    unsafe {
        pam_end(pamh, final_rc);
    }

    if final_rc == PAM_SUCCESS {
        Ok(PamOutcome::Authenticated)
    } else {
        Ok(PamOutcome::Failed(
            err_detail.unwrap_or_else(|| "Incorrect password".to_string()),
        ))
    }
}

fn read_polkit_password(input: impl Read) -> Option<Zeroizing<String>> {
    let mut bytes = Zeroizing::new(Vec::new());
    io::BufReader::new(input.take(512))
        .read_until(b'\n', &mut bytes)
        .ok()?;
    if bytes.pop() != Some(b'\n') || bytes.len() > 510 || bytes.contains(&0) {
        return None;
    }
    Some(Zeroizing::new(std::str::from_utf8(&bytes).ok()?.to_owned()))
}

/// Short-lived PAM child for a same-user private Polkit authority, never the system authority.
pub fn run_private_polkit_pam_worker(user: &str) -> bool {
    // Do not trust USER (or an arbitrary username passed to this CLI subcommand).
    // SAFETY: the CLI worker is single-threaded here; the passwd entry is used immediately.
    let self_auth = unsafe {
        let uid = libc::getuid();
        let account = libc::getpwuid(uid);
        uid != 0
            && uid == libc::geteuid()
            && !account.is_null()
            && !(*account).pw_name.is_null()
            && CStr::from_ptr((*account).pw_name).to_bytes() == user.as_bytes()
    };
    if !self_auth {
        return false;
    }
    let mut output = io::stdout().lock();
    if writeln!(output, "PAM_PROMPT_ECHO_OFF Password:")
        .and_then(|()| output.flush())
        .is_err()
    {
        return false;
    }
    let success = read_polkit_password(io::stdin().lock()).is_some_and(|password| {
        // The distro's polkit-1 stack belongs to the privileged helper. Use the
        // same unprivileged self-authentication stack (and login fallback) as lock.
        authenticate("kaze-shell", user, password, &|| {}) == PamOutcome::Authenticated
    });
    let _ = writeln!(output, "{}", if success { "SUCCESS" } else { "FAILURE" });
    let _ = output.flush();
    success
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_pam_rejection_notifies_the_lock_but_success_does_not() {
        let notified = std::cell::Cell::new(false);
        let reject = || notified.set(true);
        let mut state = ConvState {
            password: &Zeroizing::new(String::new()),
            error_message: None,
            rejected: Some(&reject),
        };
        let data = (&mut state as *mut ConvState<'_>).cast();
        // SAFETY: the test supplies the same live conversation data as PAM.
        unsafe { pam_failure_delay(PAM_SUCCESS, 1, data) };
        assert!(!notified.get());
        // SAFETY: same as above.
        unsafe { pam_failure_delay(PAM_CONV_ERR, 1, data) };
        assert!(notified.get());
    }

    #[test]
    fn polkit_pam_worker_requires_a_bounded_complete_password_line() {
        assert_eq!(
            read_polkit_password(&b"secret\n"[..])
                .as_deref()
                .map(String::as_str),
            Some("secret")
        );
        assert!(read_polkit_password(&b"truncated"[..]).is_none());
        assert!(read_polkit_password(&b"bad\0data\n"[..]).is_none());
        let too_long = format!("{}\n", "x".repeat(511));
        assert!(read_polkit_password(too_long.as_bytes()).is_none());
    }

    #[test]
    fn resolve_service_uses_preferred_when_present_else_login() {
        let s1 = resolve_pam_service("kaze-shell", |name| name == "kaze-shell" || name == "login");
        assert_eq!(s1, "kaze-shell");

        let s2 = resolve_pam_service("kaze-shell", |name| name == "login");
        assert_eq!(s2, "login");

        let s3 = resolve_pam_service("", |name| name == "login");
        assert_eq!(s3, "login");
    }
}
