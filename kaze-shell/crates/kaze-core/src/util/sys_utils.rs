use std::ffi::OsStr;

fn flag_on(value: &OsStr) -> bool {
    !value.is_empty() && !["0", "false", "no", "off"].iter().any(|&off| value == off)
}

pub fn is_env_flag_on(name: impl AsRef<OsStr>) -> bool {
    std::env::var_os(name).as_deref().is_some_and(flag_on)
}

pub fn is_cpu_n(name: &str) -> bool {
    name.strip_prefix("cpu")
        .is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_exact_false_values_and_cpu_names() {
        for value in ["", "0", "false", "no", "off"] {
            assert!(!flag_on(OsStr::new(value)));
        }
        for value in ["1", "FALSE", " off ", "true"] {
            assert!(flag_on(OsStr::new(value)));
        }
        assert!(is_cpu_n("cpu00"));
        assert!(is_cpu_n("cpu1024"));
        for value in ["cpu", "CPU0", "cpu-1", "cpu2 ", "cpu\u{0661}"] {
            assert!(!is_cpu_n(value));
        }
    }
}
