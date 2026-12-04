use kaze_shell_bar::wallpaper_scanner::{scan_directory, WallpaperShuffleState};
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_path() -> std::path::PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("kaze-wallpaper-test-{}", stamp))
}

#[test]
fn scanning_deduplicates_symlinks_and_filters_extensions() {
    let base = temp_path();
    let root = base.join("root");
    let outside = base.join("outside");
    assert!(fs::create_dir_all(&root).is_ok());
    assert!(fs::create_dir_all(&outside).is_ok());
    assert!(fs::write(root.join("local.png"), b"x").is_ok());
    assert!(fs::write(outside.join("linked.webp"), b"x").is_ok());
    assert!(fs::write(root.join("ignored.txt"), b"x").is_ok());
    assert!(std::os::unix::fs::symlink(&outside, root.join("linked")).is_ok());
    assert!(std::os::unix::fs::symlink(&root, outside.join("loop")).is_ok());
    let entries = scan_directory(&root);
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().any(|entry| entry.name == "local.png"));
    assert!(entries.iter().any(|entry| entry.name == "linked.webp"));
    assert!(fs::remove_dir_all(base).is_ok());
}

#[test]
fn shuffle_cycles_without_repeating_until_exhausted() {
    let mut state = WallpaperShuffleState::default();
    let candidates = vec!["a.jpg".to_owned(), "b.jpg".to_owned(), "c.jpg".to_owned()];
    let first = state.pick("global", "default", &candidates, "a.jpg", 0.0);
    let second = state.pick("global", "default", &candidates, &first, 0.0);
    let third = state.pick("global", "default", &candidates, &second, 0.0);
    assert_ne!(first, second);
    assert_ne!(second, third);
    assert_ne!(first, third);
    assert!(state.toggle_favorite(first.clone()));
    assert!(!state.toggle_favorite(first));
}
