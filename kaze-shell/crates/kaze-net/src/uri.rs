use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(10 + byte - b'a'),
        b'A'..=b'F' => Some(10 + byte - b'A'),
        _ => None,
    }
}

pub fn decode_component(text: impl AsRef<[u8]>) -> Vec<u8> {
    let mut remaining = text.as_ref();
    let mut decoded = Vec::with_capacity(remaining.len());
    while let Some((&byte, rest)) = remaining.split_first() {
        remaining = rest;
        if byte == b'%' {
            if let [high, low, tail @ ..] = remaining {
                if let Some((high, low)) = hex_value(*high).zip(hex_value(*low)) {
                    decoded.push((high << 4) | low);
                    remaining = tail;
                    continue;
                }
            }
        }
        decoded.push(byte);
    }
    decoded
}

pub fn encode_component(text: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = text.as_ref();
    let mut encoded = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    encoded
}

pub fn is_remote_url(url: &str) -> bool {
    url.get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || url
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
}

pub fn normalize_file_url(url: &str) -> PathBuf {
    if is_remote_url(url) {
        return PathBuf::new();
    }
    let Some(path) = url
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("file://"))
        .map(|_| &url[7..])
    else {
        return PathBuf::from(url);
    };
    let path = path.find('/').map_or("", |slash| &path[slash..]);
    PathBuf::from(OsString::from_vec(decode_component(path)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    #[test]
    fn encodes_octets_and_leaves_only_unreserved_characters() {
        let source = b"Az09-_.~ /&=+%\xc3\xa9\xff\x00";
        let encoded = encode_component(source);
        assert_eq!(encoded, "Az09-_.~%20%2F%26%3D%2B%25%C3%A9%FF%00");
        assert_eq!(decode_component(encoded), source);
        assert_eq!(decode_component("a+b%2b%2x%g0%%41%"), b"a+b+%2x%g0%A%");
    }

    #[test]
    fn normalizes_only_file_uris_and_preserves_native_path_bytes() {
        let cases = [
            ("/tmp/icon%2Fname.png", "/tmp/icon%2Fname.png"),
            ("/tmp/icon%00name.png", "/tmp/icon%00name.png"),
            ("/tmp/100% ready.png", "/tmp/100% ready.png"),
            ("icon%20name", "icon%20name"),
            ("file://localhost/tmp/icon%20name.png", "/tmp/icon name.png"),
            ("file://server/tmp/icon%2bname.png", "/tmp/icon+name.png"),
            ("file://server", ""),
            ("", ""),
            ("http://example.invalid/icon.png", ""),
            ("https://example.invalid/icon.png", ""),
            ("HTTPS://example.invalid/icon.png", ""),
            (
                "FILE://localhost/tmp/upper%20case.png",
                "/tmp/upper case.png",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_file_url(input), Path::new(expected));
        }
        assert!(is_remote_url("HTTP://example.invalid"));
        assert!(is_remote_url("HTTPS://example.invalid"));
        let decoded = normalize_file_url("file:///tmp/%Ff%00");
        assert_eq!(decoded.as_os_str().as_bytes(), b"/tmp/\xff\x00");
    }
}
