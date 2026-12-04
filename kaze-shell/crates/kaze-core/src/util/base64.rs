pub const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode(data: impl AsRef<[u8]>) -> String {
    let data = data.as_ref();
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for bytes in data.chunks(3) {
        let a = bytes[0];
        let b = bytes.get(1).copied().unwrap_or(0);
        let c = bytes.get(2).copied().unwrap_or(0);
        out.push(CHARS[(a >> 2) as usize] as char);
        out.push(CHARS[((a & 3) << 4 | b >> 4) as usize] as char);
        out.push(if bytes.len() >= 2 {
            CHARS[((b & 15) << 2 | c >> 6) as usize] as char
        } else {
            '='
        });
        out.push(if bytes.len() == 3 {
            CHARS[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

const DECODE: [u8; 256] = {
    let mut table = [u8::MAX; 256];
    let mut i = 0;
    while i < CHARS.len() {
        table[CHARS[i] as usize] = i as u8;
        i += 1;
    }
    table
};

pub fn decode(data: impl AsRef<[u8]>) -> Vec<u8> {
    let data = data.as_ref();
    let mut out = Vec::with_capacity(data.len() / 4 * 3 + data.len() % 4 * 3 / 4);
    let mut value = 0u16;
    let mut bits = 0;
    for &byte in data {
        if byte == b'=' {
            break;
        }
        let digit = DECODE[byte as usize];
        if digit == u8::MAX {
            continue;
        }
        value = (value << 6) | u16::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((value >> bits) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_vectors_and_permissive_input() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(encode(plain), coded);
            assert_eq!(decode(coded), plain.as_bytes());
        }
        assert_eq!(decode(b"Z @m\xff9v=ignored"), b"foo");
        assert_eq!(decode("Zm8"), b"fo");
        assert!(decode("Z").is_empty());
        let bytes: Vec<_> = (0..=255).collect();
        assert_eq!(decode(encode(&bytes)), bytes);
    }
}
