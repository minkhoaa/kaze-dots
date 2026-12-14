use std::ffi::{CString, OsStr};
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use kaze_core::util::file_utils::{private_directory_mode, private_file_mode};
use zeroize::{Zeroize, Zeroizing};

use crate::secure_buffer::{fill_random, security_primitives_ready, SecureKey};

pub const ENCRYPTED_FILE_MAGIC: [u8; 12] = *b"KAZESHELENC1";
pub const ENCRYPTED_FILE_FORMAT_VERSION: u8 = 1;
pub const ENCRYPTED_FILE_ALGORITHM_XCHACHA20_POLY1305: u8 = 1;
pub const ENCRYPTED_FILE_NONCE_SIZE: usize = 24;
pub const ENCRYPTED_FILE_TAG_SIZE: usize = 16;
pub const ENCRYPTED_FILE_HEADER_SIZE: usize =
    ENCRYPTED_FILE_MAGIC.len() + 2 + ENCRYPTED_FILE_NONCE_SIZE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptionContext {
    pub purpose: String,
    pub object_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncryptedReadStatus {
    Success,
    NotFound,
    IoError,
    InvalidHeader,
    UnsupportedVersion,
    UnsupportedAlgorithm,
    Oversized,
    Truncated,
    AuthenticationFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedReadResult {
    pub status: EncryptedReadStatus,
    pub plaintext: Zeroizing<Vec<u8>>,
}

impl EncryptedReadResult {
    pub fn succeeded(&self) -> bool {
        self.status == EncryptedReadStatus::Success
    }

    fn error(status: EncryptedReadStatus) -> Self {
        Self {
            status,
            plaintext: Zeroizing::default(),
        }
    }
}

fn associated_data(context: &EncryptionContext) -> Vec<u8> {
    let mut output = Vec::with_capacity(
        ENCRYPTED_FILE_MAGIC.len() + 2 + 16 + context.purpose.len() + context.object_id.len(),
    );
    output.extend_from_slice(&ENCRYPTED_FILE_MAGIC);
    output.push(ENCRYPTED_FILE_FORMAT_VERSION);
    output.push(ENCRYPTED_FILE_ALGORITHM_XCHACHA20_POLY1305);
    output.extend_from_slice(&(context.purpose.len() as u64).to_be_bytes());
    output.extend_from_slice(context.purpose.as_bytes());
    output.extend_from_slice(&(context.object_id.len() as u64).to_be_bytes());
    output.extend_from_slice(context.object_id.as_bytes());
    output
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if out.file_name().is_some() => {
                out.pop();
            }
            Component::ParentDir if path.is_absolute() => {}
            _ => out.push(component),
        }
    }
    out
}

fn resolve_atomic_write_target(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() {
        return None;
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_symlink() {
                return Some(path.to_path_buf());
            }
            if let Ok(canonical) = fs::canonicalize(path) {
                return Some(canonical);
            }
            let target = fs::read_link(path).ok()?;
            let resolved = if target.is_relative() {
                path.parent()?.join(target)
            } else {
                target
            };
            Some(lexical_normalize(&resolved))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Some(path.to_path_buf()),
        Err(_) => None,
    }
}

fn write_private_envelope(path: &Path, bytes: &[u8]) -> bool {
    let Some(target) = resolve_atomic_write_target(path) else {
        return false;
    };
    let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };
    if DirBuilder::new()
        .recursive(true)
        .mode(private_directory_mode())
        .create(parent)
        .is_err()
    {
        return false;
    }

    let tmp_path = parent.join(".kaze-enc-XXXXXX");
    let Ok(tmp) = CString::new(tmp_path.as_os_str().as_bytes()) else {
        return false;
    };

    let mut tmp = tmp.into_bytes_with_nul();
    let fd = unsafe { libc::mkostemp(tmp.as_mut_ptr().cast(), libc::O_CLOEXEC) };
    if fd < 0 {
        return false;
    }

    let tmp_path = Path::new(OsStr::from_bytes(&tmp[..tmp.len() - 1]));
    let mut file = unsafe { File::from_raw_fd(fd) };
    let written = file
        .set_permissions(Permissions::from_mode(private_file_mode()))
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all())
        .is_ok();
    drop(file);
    if !written || fs::rename(tmp_path, &target).is_err() {
        let _ = fs::remove_file(tmp_path);
        return false;
    }

    true
}

pub fn write_encrypted_file(
    path: &Path,
    plaintext: &[u8],
    key: &SecureKey,
    context: &EncryptionContext,
) -> bool {
    if !security_primitives_ready() {
        return false;
    }

    let aad = associated_data(context);
    let mut nonce_bytes = [0u8; ENCRYPTED_FILE_NONCE_SIZE];
    if !fill_random(&mut nonce_bytes) {
        return false;
    }

    let Some(capacity) =
        (ENCRYPTED_FILE_HEADER_SIZE + ENCRYPTED_FILE_TAG_SIZE).checked_add(plaintext.len())
    else {
        return false;
    };

    let mut envelope = Vec::with_capacity(capacity);
    envelope.extend_from_slice(&ENCRYPTED_FILE_MAGIC);
    envelope.push(ENCRYPTED_FILE_FORMAT_VERSION);
    envelope.push(ENCRYPTED_FILE_ALGORITHM_XCHACHA20_POLY1305);
    envelope.extend_from_slice(&nonce_bytes);
    envelope.extend_from_slice(plaintext);
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key.bytes()));
    let nonce = XNonce::from_slice(&nonce_bytes);
    let Ok(tag) =
        cipher.encrypt_in_place_detached(nonce, &aad, &mut envelope[ENCRYPTED_FILE_HEADER_SIZE..])
    else {
        envelope.zeroize();
        nonce_bytes.zeroize();
        return false;
    };
    nonce_bytes.zeroize();
    envelope.extend_from_slice(&tag);

    write_private_envelope(path, &envelope)
}

pub fn read_encrypted_file(
    path: &Path,
    key: &SecureKey,
    context: &EncryptionContext,
    max_plaintext_bytes: usize,
) -> EncryptedReadResult {
    if !security_primitives_ready() {
        return EncryptedReadResult::error(EncryptedReadStatus::IoError);
    }

    let mut input = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        Ok(input) => input,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return EncryptedReadResult::error(EncryptedReadStatus::NotFound);
        }
        Err(_) => return EncryptedReadResult::error(EncryptedReadStatus::IoError),
    };
    let Ok(metadata) = input.metadata() else {
        return EncryptedReadResult::error(EncryptedReadStatus::IoError);
    };
    if !metadata.is_file() {
        return EncryptedReadResult::error(EncryptedReadStatus::IoError);
    }

    let file_size = metadata.len();
    let min_size = (ENCRYPTED_FILE_HEADER_SIZE + ENCRYPTED_FILE_TAG_SIZE) as u64;
    if file_size < min_size {
        return EncryptedReadResult::error(EncryptedReadStatus::Truncated);
    }

    let ciphertext_size = file_size - ENCRYPTED_FILE_HEADER_SIZE as u64;
    let plaintext_size = ciphertext_size - ENCRYPTED_FILE_TAG_SIZE as u64;
    let Ok(ciphertext_size) = usize::try_from(ciphertext_size) else {
        return EncryptedReadResult::error(EncryptedReadStatus::Oversized);
    };
    if plaintext_size > max_plaintext_bytes as u64 {
        return EncryptedReadResult::error(EncryptedReadStatus::Oversized);
    }

    let mut header = [0u8; ENCRYPTED_FILE_HEADER_SIZE];
    if input.read_exact(&mut header).is_err() {
        return EncryptedReadResult::error(EncryptedReadStatus::Truncated);
    }
    if header[..ENCRYPTED_FILE_MAGIC.len()] != ENCRYPTED_FILE_MAGIC {
        return EncryptedReadResult::error(EncryptedReadStatus::InvalidHeader);
    }
    if header[ENCRYPTED_FILE_MAGIC.len()] != ENCRYPTED_FILE_FORMAT_VERSION {
        return EncryptedReadResult::error(EncryptedReadStatus::UnsupportedVersion);
    }
    if header[ENCRYPTED_FILE_MAGIC.len() + 1] != ENCRYPTED_FILE_ALGORITHM_XCHACHA20_POLY1305 {
        return EncryptedReadResult::error(EncryptedReadStatus::UnsupportedAlgorithm);
    }

    let mut plaintext = Zeroizing::new(Vec::new());
    if plaintext.try_reserve_exact(ciphertext_size).is_err() {
        return EncryptedReadResult::error(EncryptedReadStatus::Oversized);
    }
    plaintext.resize(ciphertext_size, 0);
    if input.read_exact(&mut plaintext).is_err() {
        return EncryptedReadResult::error(EncryptedReadStatus::Truncated);
    }

    let mut trailing = [0u8; 1];
    loop {
        match input.read(&mut trailing) {
            Ok(0) => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            _ => return EncryptedReadResult::error(EncryptedReadStatus::IoError),
        }
    }

    let aad = associated_data(context);
    let nonce = XNonce::from_slice(&header[ENCRYPTED_FILE_MAGIC.len() + 2..]);
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key.bytes()));
    if cipher
        .decrypt_in_place(nonce, &aad, &mut *plaintext)
        .is_err()
    {
        return EncryptedReadResult::error(EncryptedReadStatus::AuthenticationFailed);
    }

    EncryptedReadResult {
        status: EncryptedReadStatus::Success,
        plaintext,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure_buffer::initialize_security_primitives;
    use std::os::unix::fs::PermissionsExt;

    fn make_key(seed: u8) -> SecureKey {
        let mut bytes = [0u8; SecureKey::SIZE];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = seed.wrapping_add(index as u8);
        }
        SecureKey::from_bytes(&bytes).expect("valid key")
    }

    #[test]
    fn round_trips_empty_binary_and_large_payloads() {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let key = make_key(7);
        let context = EncryptionContext {
            purpose: "test-data-v1".to_owned(),
            object_id: "round-trip".to_owned(),
        };

        let fixtures: Vec<Vec<u8>> = vec![
            vec![],
            b"hello".to_vec(),
            vec![0, 1, 2, 0, 255],
            vec![0x5a; 1024 * 1024],
        ];
        for (idx, fixture) in fixtures.iter().enumerate() {
            let path = root.path().join(format!("{idx}.enc"));
            assert!(write_encrypted_file(&path, fixture, &key, &context));
            let result = read_encrypted_file(&path, &key, &context, fixture.len());
            assert!(result.succeeded());
            assert_eq!(result.plaintext.as_slice(), fixture.as_slice());
        }
    }

    #[test]
    fn cloned_read_results_keep_plaintext_guarded_and_redacted() {
        let result = EncryptedReadResult {
            status: EncryptedReadStatus::Success,
            plaintext: Zeroizing::new(vec![17, 42, 93]),
        };
        let mut copy = result.clone();
        assert!(!format!("{copy:?}").contains("17, 42, 93"));
        copy.plaintext.zeroize();
        assert!(copy.plaintext.is_empty());
        assert_eq!(result.plaintext.as_slice(), &[17, 42, 93]);
    }

    #[test]
    fn reads_existing_libsodium_v1_envelope() {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("cpp.enc");
        let key = SecureKey::from_bytes(&[0xab; 32]).expect("valid key");
        let context = EncryptionContext {
            purpose: "test-data-v1".to_owned(),
            object_id: "cpp-fixture".to_owned(),
        };
        let nonce = [
            0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
        ];
        let aad = associated_data(&context);
        let mut envelope =
            Vec::with_capacity(ENCRYPTED_FILE_HEADER_SIZE + ENCRYPTED_FILE_TAG_SIZE + 18);
        envelope.extend_from_slice(&ENCRYPTED_FILE_MAGIC);
        envelope.push(ENCRYPTED_FILE_FORMAT_VERSION);
        envelope.push(ENCRYPTED_FILE_ALGORITHM_XCHACHA20_POLY1305);
        envelope.extend_from_slice(&nonce);
        envelope.extend_from_slice(b"inherited\0payload\xff");
        let cipher = XChaCha20Poly1305::new(Key::from_slice(key.bytes()));
        let tag = cipher
            .encrypt_in_place_detached(
                XNonce::from_slice(&nonce),
                &aad,
                &mut envelope[ENCRYPTED_FILE_HEADER_SIZE..],
            )
            .expect("encrypt fixture");
        envelope.extend_from_slice(&tag);
        fs::write(&path, envelope).expect("write fixture");
        let result = read_encrypted_file(&path, &key, &context, 32);
        assert!(result.succeeded());
        assert_eq!(result.plaintext.as_slice(), b"inherited\0payload\xff");
    }

    #[test]
    fn atomic_write_preserves_symlinks_and_does_not_touch_fixed_temp_sibling() {
        use std::os::unix::fs::symlink;

        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let link = root.path().join("link.enc");
        let target = root.path().join("private/payload.enc");
        let sibling = root.path().join("private/payload.enc.tmp");
        let sentinel = root.path().join("sentinel");
        let parent = target.parent().expect("target parent");
        fs::create_dir(parent).expect("create target directory");
        fs::write(&sentinel, b"keep").expect("write sentinel");
        symlink("private/payload.enc", &link).expect("link target");
        symlink(&sentinel, &sibling).expect("link sibling");

        let key = make_key(8);
        let context = EncryptionContext {
            purpose: "envelope".to_owned(),
            object_id: "through-link".to_owned(),
        };
        assert!(write_encrypted_file(&link, b"private", &key, &context));
        assert_eq!(
            fs::read_link(&link).expect("keep link"),
            Path::new("private/payload.enc")
        );
        assert_eq!(fs::read_link(&sibling).expect("keep sibling"), sentinel);
        assert_eq!(fs::read(&sentinel).expect("keep contents"), b"keep");
        assert_eq!(
            read_encrypted_file(&target, &key, &context, 7)
                .plaintext
                .as_slice(),
            b"private"
        );
    }

    #[test]
    fn failed_atomic_replace_reports_failure_and_cleans_up() -> io::Result<()> {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir()?;
        let path = root.path().join("directory");
        fs::create_dir(&path)?;
        let context = EncryptionContext {
            purpose: "envelope".to_owned(),
            object_id: "failed-replace".to_owned(),
        };
        assert!(!write_encrypted_file(
            &path,
            b"private",
            &make_key(9),
            &context
        ));
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(root.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn unique_nonces_and_plaintext_hiding() {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let key = make_key(17);
        let context = EncryptionContext {
            purpose: "test-data-v1".to_owned(),
            object_id: "nonce".to_owned(),
        };
        let secret = b"distinct plaintext marker 90210";
        let first_path = root.path().join("first.enc");
        let second_path = root.path().join("second.enc");

        assert!(write_encrypted_file(&first_path, secret, &key, &context));
        assert!(write_encrypted_file(&second_path, secret, &key, &context));
        let first = fs::read(&first_path).expect("read first");
        let second = fs::read(&second_path).expect("read second");
        assert_ne!(first, second);
        assert!(!first.windows(secret.len()).any(|w| w == secret));
    }

    #[test]
    fn detects_tampering_wrong_key_and_swapped_context() {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let key = make_key(27);
        let wrong_key = make_key(28);
        let context = EncryptionContext {
            purpose: "test-data-v1".to_owned(),
            object_id: "alpha".to_owned(),
        };
        let path = root.path().join("auth.enc");
        assert!(write_encrypted_file(&path, &[4, 3, 2, 1], &key, &context));

        assert_eq!(
            read_encrypted_file(&path, &wrong_key, &context, 64).status,
            EncryptedReadStatus::AuthenticationFailed
        );
        assert_eq!(
            read_encrypted_file(
                &path,
                &key,
                &EncryptionContext {
                    purpose: "other-purpose-v1".to_owned(),
                    object_id: "alpha".to_owned(),
                },
                64
            )
            .status,
            EncryptedReadStatus::AuthenticationFailed
        );
        assert_eq!(
            read_encrypted_file(
                &path,
                &key,
                &EncryptionContext {
                    purpose: "test-data-v1".to_owned(),
                    object_id: "beta".to_owned(),
                },
                64
            )
            .status,
            EncryptedReadStatus::AuthenticationFailed
        );

        let mut tampered = fs::read(&path).expect("read envelope");
        let last = tampered.len() - 1;
        tampered[last] ^= 0x80;
        fs::write(&path, &tampered).expect("write tampered");
        let modified = read_encrypted_file(&path, &key, &context, 64);
        assert_eq!(modified.status, EncryptedReadStatus::AuthenticationFailed);
        assert!(modified.plaintext.is_empty());
    }

    #[test]
    fn parser_failures_and_private_atomic_permissions() {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let key = make_key(37);
        let context = EncryptionContext {
            purpose: "test-data-v1".to_owned(),
            object_id: "parser".to_owned(),
        };
        let canonical_path = root.path().join("canonical.enc");
        let plaintext = [1u8, 2, 3, 4, 5, 6];
        assert!(write_encrypted_file(
            &canonical_path,
            &plaintext,
            &key,
            &context
        ));
        let canonical = fs::read(&canonical_path).expect("read canonical");

        let check_mutation = |name: &str, bytes: Vec<u8>, expected: EncryptedReadStatus| {
            let p = root.path().join(format!("{name}.enc"));
            fs::write(&p, bytes).expect("write mutation");
            assert_eq!(read_encrypted_file(&p, &key, &context, 64).status, expected);
        };

        let mut bad_magic = canonical.clone();
        bad_magic[0] ^= 1;
        check_mutation("magic", bad_magic, EncryptedReadStatus::InvalidHeader);

        let mut bad_ver = canonical.clone();
        bad_ver[ENCRYPTED_FILE_MAGIC.len()] = 2;
        check_mutation("version", bad_ver, EncryptedReadStatus::UnsupportedVersion);

        let mut bad_alg = canonical.clone();
        bad_alg[ENCRYPTED_FILE_MAGIC.len() + 1] = 2;
        check_mutation("alg", bad_alg, EncryptedReadStatus::UnsupportedAlgorithm);

        let mut bad_nonce = canonical.clone();
        bad_nonce[ENCRYPTED_FILE_MAGIC.len() + 2] ^= 1;
        check_mutation(
            "nonce",
            bad_nonce,
            EncryptedReadStatus::AuthenticationFailed,
        );

        let mut appended = canonical.clone();
        appended.push(0);
        check_mutation(
            "appended",
            appended,
            EncryptedReadStatus::AuthenticationFailed,
        );

        let mut trunc_hdr = canonical.clone();
        trunc_hdr.truncate(ENCRYPTED_FILE_HEADER_SIZE - 1);
        check_mutation("trunc_hdr", trunc_hdr, EncryptedReadStatus::Truncated);

        let mut trunc_tag = canonical;
        trunc_tag.truncate(ENCRYPTED_FILE_HEADER_SIZE + ENCRYPTED_FILE_TAG_SIZE - 1);
        check_mutation("trunc_tag", trunc_tag, EncryptedReadStatus::Truncated);

        assert_eq!(
            read_encrypted_file(&canonical_path, &key, &context, plaintext.len() - 1).status,
            EncryptedReadStatus::Oversized
        );
        assert_eq!(
            read_encrypted_file(&root.path().join("absent.enc"), &key, &context, 64).status,
            EncryptedReadStatus::NotFound
        );

        let priv_dir = root.path().join("private/store");
        let priv_file = priv_dir.join("payload.enc");
        assert!(write_encrypted_file(&priv_file, &[1, 2, 3], &key, &context));
        assert!(write_encrypted_file(
            &priv_file,
            &[4, 5, 6, 7],
            &key,
            &context
        ));
        assert_eq!(
            fs::metadata(&priv_dir)
                .expect("dir meta")
                .permissions()
                .mode()
                & 0o777,
            private_directory_mode()
        );
        assert_eq!(
            fs::metadata(&priv_file)
                .expect("file meta")
                .permissions()
                .mode()
                & 0o777,
            private_file_mode()
        );
        assert!(!priv_dir.join("payload.enc.tmp").exists());
        let restored = read_encrypted_file(&priv_file, &key, &context, 64);
        assert!(restored.succeeded());
        assert_eq!(restored.plaintext.as_slice(), &[4, 5, 6, 7]);
    }

    #[test]
    fn rejects_non_regular_files_without_blocking() {
        assert!(initialize_security_primitives());
        let root = tempfile::tempdir().expect("tempdir");
        let key = make_key(12);
        let context = EncryptionContext {
            purpose: "test-data-v1".to_owned(),
            object_id: "non-regular".to_owned(),
        };

        let dir_res = read_encrypted_file(root.path(), &key, &context, 64);
        assert_eq!(dir_res.status, EncryptedReadStatus::IoError);
        assert!(dir_res.plaintext.is_empty());

        let fifo_path = root.path().join("pipe.enc");
        let fifo_cstr = CString::new(fifo_path.as_os_str().as_bytes()).expect("fifo cstr");
        assert_eq!(unsafe { libc::mkfifo(fifo_cstr.as_ptr(), 0o600) }, 0);
        let fifo_res = read_encrypted_file(&fifo_path, &key, &context, 64);
        assert_eq!(fifo_res.status, EncryptedReadStatus::IoError);
        assert!(fifo_res.plaintext.is_empty());
    }
}
