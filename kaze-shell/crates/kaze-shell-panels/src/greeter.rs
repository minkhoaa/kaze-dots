#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyHelperProtocol {
    Unknown,
    Legacy,
    SecureSyncV1,
}

pub fn classify_apply_helper_protocol(
    exit_code: i32,
    out: &str,
    err: &str,
    timed_out: bool,
    out_truncated: bool,
    err_truncated: bool,
) -> ApplyHelperProtocol {
    if timed_out || out_truncated || err_truncated {
        return ApplyHelperProtocol::Unknown;
    }
    if exit_code == 0 && out == "secure-sync-v1" && err.is_empty() {
        return ApplyHelperProtocol::SecureSyncV1;
    }
    let usage = format!("{}\n{}", out, err);
    if exit_code == 2
        && usage.contains("usage:")
        && usage.contains("<staging-directory>")
        && usage.contains("--setup-system")
        && usage.contains("--print-greeter-user")
        && !usage.contains("--sync <staging-directory>")
    {
        ApplyHelperProtocol::Legacy
    } else {
        ApplyHelperProtocol::Unknown
    }
}
