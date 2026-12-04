use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskMount {
    pub path: PathBuf,
    pub source: PathBuf,
    pub filesystem: OsString,
}

fn unescape_mount_field(mut field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    while let Some((&head, tail)) = field.split_first() {
        if let [b'\\', a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7', rest @ ..] = field {
            out.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
            field = rest;
        } else {
            out.push(head);
            field = tail;
        }
    }
    out
}

pub fn parse_mounts(bytes: &[u8]) -> Vec<DiskMount> {
    let mut by_source = HashMap::<_, DiskMount>::new();
    for line in bytes.split(|b| *b == b'\n') {
        let mut fields = line
            .split(|b| b.is_ascii_whitespace())
            .filter(|field| !field.is_empty());
        let (Some(source), Some(path), Some(filesystem)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let source = unescape_mount_field(source);
        let path = unescape_mount_field(path);
        if !source.starts_with(b"/dev/")
            || source.starts_with(b"/dev/loop")
            || filesystem == b"squashfs"
            || path == b"/boot"
            || path.starts_with(b"/boot/")
        {
            continue;
        }
        if by_source
            .get(&source)
            .is_none_or(|mount| path.len() < mount.path.as_os_str().as_bytes().len())
        {
            by_source.insert(
                source.clone(),
                DiskMount {
                    path: OsString::from_vec(path).into(),
                    source: OsString::from_vec(source).into(),
                    filesystem: OsString::from_vec(filesystem.to_vec()),
                },
            );
        }
    }
    let mut result: Vec<_> = by_source.into_values().collect();
    result.sort_by(|a, b| a.path.as_os_str().cmp(b.path.as_os_str()));
    result
}

pub fn physical_disk_mounts(path: &Path) -> Vec<DiskMount> {
    fs::read(path).map_or_else(|_| Vec::new(), |bytes| parse_mounts(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_deduplicates_mounts_by_shortest_path() {
        let mounts = parse_mounts(
            br"/dev/sda2 /home btrfs rw
/dev/sda2 / btrfs rw
/dev/sda1 /boot/efi vfat rw
/dev/loop0 /snap squashfs rw
/dev/sdb /media/two\040words\134one ext4 rw
tmpfs /run tmpfs rw
malformed
",
        );
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].path, Path::new("/"));
        assert_eq!(mounts[0].filesystem, "btrfs");
        assert_eq!(mounts[1].path, Path::new(r"/media/two words\one"));
    }
}
