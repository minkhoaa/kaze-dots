use super::Track;
use std::{
    collections::{hash_map::DefaultHasher, HashSet},
    future::Future,
    hash::{Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

fn remote(url: &str) -> Option<(&str, &str)> {
    let tail = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let boundary = tail.find(['/', '?', '#']).unwrap_or(tail.len());
    Some(tail.split_at(boundary))
}

fn youtube_image(source: &str, size: &str) -> Option<String> {
    let (host, rest) = remote(source)?;
    let host = host.to_ascii_lowercase();
    let id = match host.as_str() {
        "youtu.be" => rest.strip_prefix('/')?.split(['?', '#', '/']).next()?,
        "youtube.com" | "www.youtube.com" | "music.youtube.com" | "m.youtube.com" => {
            if let Some(query) = rest.strip_prefix("/watch?") {
                query
                    .split('#')
                    .next()?
                    .split('&')
                    .find_map(|part| part.strip_prefix("v="))?
            } else {
                rest.strip_prefix("/shorts/")?
                    .split(['?', '#', '/'])
                    .next()?
            }
        }
        _ => return None,
    };
    if id.len() != 11
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return None;
    }
    Some(format!("https://i.ytimg.com/vi/{id}/{size}.jpg"))
}

pub fn effective_art_url(track: &Track) -> Option<String> {
    if remote(&track.source_url)
        .is_some_and(|(host, _)| host.eq_ignore_ascii_case("music.youtube.com"))
    {
        if let Some(url) = youtube_image(&track.source_url, "maxresdefault") {
            return Some(url);
        }
    }
    if track.art_url.is_empty() {
        return youtube_image(&track.source_url, "hqdefault");
    }
    if let Some((host, _)) = remote(&track.art_url) {
        let host = host.to_ascii_lowercase();
        if ["googleusercontent.com", "ggpht.com"]
            .iter()
            .any(|name| host == *name || host.ends_with(&format!(".{name}")))
            && !track.art_url.contains('?')
        {
            if let Some((base, _)) = track.art_url.rsplit_once('=') {
                return Some(format!("{base}=w544-h544-l90-rj"));
            }
        }
    }
    Some(track.art_url.clone())
}

pub fn fetch_candidates(url: &str) -> Vec<String> {
    if remote(url).is_none() {
        return Vec::new();
    }
    let mut candidates = vec![url.to_owned()];
    if let Some(base) = url
        .strip_suffix("/maxresdefault.jpg")
        .filter(|url| url.starts_with("https://i.ytimg.com/vi/"))
    {
        candidates.push(format!("{base}/hqdefault.jpg"));
    }
    if let Some((base, query)) = url.split_once('?') {
        let parts: Vec<_> = query
            .split('&')
            .filter(|part| !part.starts_with("size=") && *part != "size")
            .collect();
        if parts.len() < query.split('&').count() {
            candidates.push(if parts.is_empty() {
                base.to_owned()
            } else {
                format!("{base}?{}", parts.join("&"))
            });
        }
    }
    candidates
}

pub fn local_art_path(url: &str) -> Option<PathBuf> {
    let Some(encoded) = url.strip_prefix("file://") else {
        return url.starts_with('/').then(|| PathBuf::from(url));
    };
    let encoded = encoded.strip_prefix("localhost").unwrap_or(encoded);
    if !encoded.starts_with('/') || encoded.contains(['?', '#']) {
        return None;
    }
    let mut decoded = Vec::new();
    let mut input = encoded.bytes();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let hi = char::from(input.next()?).to_digit(16)?;
        let lo = char::from(input.next()?).to_digit(16)?;
        let byte = ((hi << 4) | lo) as u8;
        if byte == 0 {
            return None;
        }
        decoded.push(byte);
    }
    use std::os::unix::ffi::OsStringExt;
    Some(std::ffi::OsString::from_vec(decoded).into())
}

pub struct ArtCache {
    root: PathBuf,
    pending: Mutex<HashSet<PathBuf>>,
}

struct FetchGuard<'a> {
    cache: &'a ArtCache,
    path: PathBuf,
}

impl Drop for FetchGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.cache.pending.lock() {
            pending.remove(&self.path);
        }
    }
}

impl ArtCache {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            pending: Mutex::default(),
        }
    }

    fn cache_path(&self, url: &str) -> PathBuf {
        let mut hash = DefaultHasher::new();
        url.hash(&mut hash);
        self.root.join(format!("{:016x}.img", hash.finish()))
    }

    pub async fn resolve<F, Fut>(&self, url: &str, mut fetch: F) -> std::io::Result<Option<PathBuf>>
    where
        F: FnMut(String) -> Fut,
        Fut: Future<Output = std::io::Result<Vec<u8>>>,
    {
        if let Some(path) = local_art_path(url) {
            return Ok(Some(path));
        }
        let candidates = fetch_candidates(url);
        if candidates.is_empty() {
            return Ok(None);
        }
        let path = self.cache_path(url);
        if tokio::fs::symlink_metadata(&path)
            .await
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        {
            return Ok(Some(path));
        }
        if !self
            .pending
            .lock()
            .map_err(|_| std::io::Error::other("Album art cache lock poisoned"))?
            .insert(path.clone())
        {
            return Ok(None);
        }
        let _guard = FetchGuard {
            cache: self,
            path: path.clone(),
        };
        let mut last = None;
        for candidate in candidates {
            match fetch(candidate).await {
                Ok(bytes) if !bytes.is_empty() && bytes.len() <= 16 * 1024 * 1024 => {
                    let root = self.root.clone();
                    return tokio::task::spawn_blocking(move || {
                        std::fs::create_dir_all(&root)?;
                        let mut file = tempfile::NamedTempFile::new_in(&root)?;
                        file.write_all(&bytes)?;
                        file.persist(&path)?;
                        prune(&root)?;
                        Ok(Some(path))
                    })
                    .await?;
                }
                Ok(_) => last = Some(std::io::Error::other("Invalid album art size")),
                Err(error) => last = Some(error),
            }
        }
        last.map_or(Ok(None), Err)
    }
}

fn prune(root: &Path) -> std::io::Result<()> {
    let mut files: Vec<_> = std::fs::read_dir(root)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let metadata = entry.metadata().ok()?;
            (path.extension().is_some_and(|extension| extension == "img")
                && entry.file_type().ok()?.is_file())
            .then(|| Some((metadata.modified().ok()?, path)))
            .flatten()
        })
        .collect();
    files.sort_unstable_by(|a, b| b.cmp(a));
    for (_, path) in files.into_iter().skip(32) {
        let _result = std::fs::remove_file(path);
    }
    Ok(())
}
