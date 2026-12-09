use std::ffi::{c_char, c_int};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

use zeroize::Zeroize;

use crate::native::{native_api, Library};

native_api!(Sodium {
    sodium_init: unsafe extern "C" fn() -> c_int,
    randombytes_buf: unsafe extern "C" fn(*mut libc::c_void, usize),
    crypto_kdf_derive_from_key: unsafe extern "C" fn(*mut u8, usize, u64, *const c_char, *const u8) -> c_int,
});

static SODIUM: LazyLock<Option<Sodium>> = LazyLock::new(|| {
    let sodium = [c"libsodium.so.26", c"libsodium.so.23", c"libsodium.so"]
        .into_iter()
        .find_map(|name| Library::open(name).and_then(Sodium::load))?;
    (unsafe { (sodium.sodium_init)() } >= 0).then_some(sodium)
});
static PRIMITIVES_READY: AtomicBool = AtomicBool::new(false);

pub fn fill_random(dest: &mut [u8]) -> bool {
    if dest.is_empty() {
        return true;
    }
    let Some(sodium) = SODIUM.as_ref() else {
        return false;
    };
    unsafe { (sodium.randombytes_buf)(dest.as_mut_ptr().cast(), dest.len()) };
    true
}

pub fn initialize_security_primitives() -> bool {
    let ready = SODIUM.is_some();
    PRIMITIVES_READY.store(ready, Ordering::Release);
    ready
}

pub fn security_primitives_ready() -> bool {
    PRIMITIVES_READY.load(Ordering::Acquire)
}

pub fn constant_time_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    if lhs.len() != rhs.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in lhs.iter().zip(rhs.iter()) {
        diff |= a ^ b;
    }
    std::hint::black_box(diff) == 0
}

pub struct SecureBuffer {
    data: Box<[u8]>,
}

impl Default for SecureBuffer {
    fn default() -> Self {
        Self::new(0)
    }
}

impl fmt::Debug for SecureBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecureBuffer([REDACTED; {} bytes])", self.data.len())
    }
}

impl SecureBuffer {
    pub fn new(size: usize) -> Self {
        Self {
            data: vec![0u8; size].into_boxed_slice(),
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut buffer = Self::new(bytes.len());
        buffer.data.copy_from_slice(bytes);
        buffer
    }

    pub fn zeroize_vec(secret: &mut Vec<u8>) {
        secret.clear();
        for slot in secret.spare_capacity_mut() {
            unsafe {
                std::ptr::write_volatile(slot.as_mut_ptr(), 0);
            }
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }

    pub fn zeroize_string(secret: &mut String) {
        let vec = unsafe { secret.as_mut_vec() };
        Self::zeroize_vec(vec);
    }

    pub fn from_string(mut secret: String) -> Self {
        let buffer = Self::from_bytes(secret.as_bytes());
        Self::zeroize_string(&mut secret);
        buffer
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn clear(&mut self) {
        if !self.data.is_empty() {
            self.data.zeroize();
            self.data = Box::new([]);
        }
    }

    pub fn constant_time_eq(&self, other: &Self) -> bool {
        constant_time_eq(self.bytes(), other.bytes())
    }
}

impl Drop for SecureBuffer {
    fn drop(&mut self) {
        self.clear();
    }
}

pub struct SecureKey {
    buffer: SecureBuffer,
}

impl fmt::Debug for SecureKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecureKey([REDACTED; 32 bytes])")
    }
}

impl SecureKey {
    pub const SIZE: usize = 32;

    pub fn from_buffer(buffer: SecureBuffer) -> Option<Self> {
        if buffer.len() != Self::SIZE {
            return None;
        }
        Some(Self { buffer })
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::SIZE {
            return None;
        }
        Self::from_buffer(SecureBuffer::from_bytes(bytes))
    }

    pub fn generate() -> Option<Self> {
        if !security_primitives_ready() {
            return None;
        }
        let mut buffer = SecureBuffer::new(Self::SIZE);
        if !fill_random(buffer.bytes_mut()) {
            return None;
        }
        Some(Self { buffer })
    }

    pub(crate) fn derive_subkey(&self, context: &[u8; 8]) -> Option<Self> {
        if !security_primitives_ready() {
            return None;
        }
        let sodium = SODIUM.as_ref()?;
        let mut buffer = SecureBuffer::new(Self::SIZE);
        let status = unsafe {
            (sodium.crypto_kdf_derive_from_key)(
                buffer.bytes_mut().as_mut_ptr(),
                Self::SIZE,
                1,
                context.as_ptr().cast(),
                self.bytes().as_ptr(),
            )
        };
        (status == 0).then_some(Self { buffer })
    }

    pub fn bytes(&self) -> &[u8; Self::SIZE] {
        self.buffer
            .bytes()
            .try_into()
            .expect("SecureKey invariant holds 32 bytes")
    }

    pub fn constant_time_eq(&self, other: &Self) -> bool {
        self.buffer.constant_time_eq(&other.buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_buffer_lifecycle_and_constant_time_compare() {
        assert!(initialize_security_primitives());
        assert!(security_primitives_ready());

        let source = [1u8, 2, 0, 4, 5];
        let mut buf = SecureBuffer::from_bytes(&source);
        assert_eq!(buf.bytes(), &source);
        assert_eq!(buf.len(), 5);
        assert!(!buf.is_empty());

        let same = SecureBuffer::from_bytes(&source);
        let diff = SecureBuffer::from_bytes(&[1, 2, 0, 4, 6]);
        let shorter = SecureBuffer::from_bytes(&[1, 2, 0, 4]);
        assert!(buf.constant_time_eq(&same));
        assert!(!buf.constant_time_eq(&diff));
        assert!(!buf.constant_time_eq(&shorter));

        let debug = format!("{buf:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("4, 5"));

        buf.clear();
        assert!(buf.is_empty());
        assert_eq!(buf.len(), 0);
    }

    #[test]
    fn secure_key_validation_and_generation() {
        assert!(initialize_security_primitives());
        assert!(SecureKey::from_buffer(SecureBuffer::new(SecureKey::SIZE - 1)).is_none());
        assert!(SecureKey::from_bytes(&[0u8; 31]).is_none());

        let key_a = SecureKey::generate().expect("generated key A");
        let key_b = SecureKey::generate().expect("generated key B");
        assert!(!key_a.constant_time_eq(&key_b));

        let copy = SecureKey::from_bytes(key_a.bytes()).expect("copy key");
        assert!(key_a.constant_time_eq(&copy));
        assert_eq!(format!("{key_a:?}"), "SecureKey([REDACTED; 32 bytes])");
    }

    #[test]
    fn secure_buffer_from_string_copies_and_redacts() {
        let mut raw = String::with_capacity(32);
        raw.push_str("s3cr3t!-trailing-bytes");
        raw.truncate(7);
        let buf = SecureBuffer::from_string(raw);
        assert_eq!(buf.bytes(), b"s3cr3t!");
        let debug = format!("{buf:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("s3cr3t"));
    }
}
