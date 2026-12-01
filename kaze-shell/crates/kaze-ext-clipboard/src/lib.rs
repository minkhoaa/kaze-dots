#![deny(clippy::unwrap_used)]

use kaze_core::crypto::{default_master_key_path, EncryptedRecordStore, MasterKey};
use kaze_core::design::{
    AccentRole, BackgroundRole, BorderRole, ColorRole, ComponentId, ControlState, ElevationLevel,
    ForegroundRole, TypeRole, HAIRLINE, TEXT_CONTRAST,
};
use kaze_core::layout::xdg_state_home;
use kaze_core::{
    t, Anchor, AppState, Color, DirtyFlags, EdgeInsets, I18nKey, IconKind, ImeEvent, IpcResult,
    KazeExtension, KeyboardMode, Layer, PaintCmd, PointerButton, Rect, ShellAction, ShellContext,
    SurfaceSpec, SystemEvent, TextAlign, TextInputOutcome, TextInputState,
};
use kaze_ui::primitives::{self as paint, Button, Content, Control, Input};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const SURFACE_ID: &str = "clipboard:main";
const NAMESPACE: &str = "kaze-clipboard";

const KEY_TAB: u32 = 0xff09;
const KEY_UP: u32 = 0xff52;
const KEY_DOWN: u32 = 0xff54;
const KEY_PAGE_UP: u32 = 0xff55;
const KEY_PAGE_DOWN: u32 = 0xff56;
const KEY_DELETE: u32 = 0xffff;
const KEY_P_LOWER: u32 = 0x0070;
const KEY_P_UPPER: u32 = 0x0050;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: u64,
    pub sha256: [u8; 32],
    pub mime: String,
    pub payload: Vec<u8>,
    pub preview_text: String,
    pub is_image: bool,
    pub pinned: bool,
    pub timestamp: u64,
    #[serde(skip)]
    pub thumb_rgba: Option<(u32, u32, Arc<[u8]>)>,
}

pub fn default_clipboard_store_path() -> Result<PathBuf, String> {
    Ok(xdg_state_home()?.join("clipboard.enc"))
}

pub fn generate_thumbnail_rgba(payload: &[u8]) -> Option<(u32, u32, Arc<[u8]>)> {
    let img = image::load_from_memory(payload).ok()?;
    let w = img.width().max(1);
    let h = img.height().max(1);
    let resized = if w > 256 || h > 256 {
        img.thumbnail(256, 256)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let tw = rgba.width();
    let th = rgba.height();
    let mut raw = rgba.into_raw();
    // Convert straight RGBA -> premultiplied RGBA for `PaintCmd::Image`.
    let (chunks, _) = raw.as_chunks_mut::<4>();
    for px in chunks {
        let a = u16::from(px[3]);
        if a < 255 {
            px[0] = ((u16::from(px[0]) * a + 127) / 255) as u8;
            px[1] = ((u16::from(px[1]) * a + 127) / 255) as u8;
            px[2] = ((u16::from(px[2]) * a + 127) / 255) as u8;
        }
    }
    Some((tw, th, Arc::from(raw)))
}

fn summarize_entry(
    mime: &str,
    bytes: &[u8],
    thumb: Option<&(u32, u32, Arc<[u8]>)>,
) -> (bool, String) {
    if mime.starts_with("image/") {
        let label = match thumb {
            Some((tw, th, _)) => format!(
                "Image ({mime}, {tw}x{th}, {} KiB)",
                (bytes.len() / 1024).max(1)
            ),
            None => format!("Image ({mime}, {} KiB)", (bytes.len() / 1024).max(1)),
        };
        (true, label)
    } else {
        let raw = String::from_utf8_lossy(bytes);
        let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        let preview = if collapsed.chars().count() > 120 {
            let truncated: String = collapsed.chars().take(120).collect();
            format!("{truncated}...")
        } else {
            collapsed
        };
        (false, preview)
    }
}

pub fn mime_is_ignored(mime: &str, ignore_mimes: &[String]) -> bool {
    let m = mime.trim().to_ascii_lowercase();
    ignore_mimes
        .iter()
        .any(|pat| m == pat.trim().to_ascii_lowercase())
}

pub struct ClipboardExtension {
    open: bool,
    entries: Vec<ClipboardEntry>,
    next_id: u64,
    input: TextInputState,
    filtered: Vec<usize>,
    selected: usize,
    scroll_offset: usize,
    cached_spec: Option<SurfaceSpec>,
    hover: Option<String>,
    store_path: Option<PathBuf>,
    master_key: Option<MasterKey>,
}

impl Default for ClipboardExtension {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl ClipboardExtension {
    pub fn new(store_path: Option<PathBuf>, master_key: Option<MasterKey>) -> Self {
        let mut ext = Self {
            open: false,
            entries: Vec::new(),
            next_id: 1,
            input: TextInputState::new(false),
            filtered: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            cached_spec: None,
            hover: None,
            store_path,
            master_key,
        };
        ext.load_from_disk();
        ext
    }

    pub fn set_backing(&mut self, store_path: PathBuf, master_key: MasterKey) {
        self.store_path = Some(store_path);
        self.master_key = Some(master_key);
        self.load_from_disk();
    }

    pub fn entries(&self) -> &[ClipboardEntry] {
        &self.entries
    }

    fn load_from_disk(&mut self) {
        let (Some(ref path), Some(ref key)) = (&self.store_path, &self.master_key) else {
            return;
        };
        let (records, corrupted) = EncryptedRecordStore::load_records(path, key);
        if corrupted > 0 {
            eprintln!("kaze-clipboard: isolated {corrupted} corrupted record(s) from store");
        }
        let mut loaded = Vec::new();
        let mut max_id = 0u64;
        for rec in records {
            if let Ok(mut entry) = serde_json::from_slice::<ClipboardEntry>(&rec) {
                if entry.is_image {
                    entry.thumb_rgba = generate_thumbnail_rgba(&entry.payload);
                }
                max_id = max_id.max(entry.id);
                loaded.push(entry);
            }
        }
        self.entries = loaded;
        self.next_id = max_id + 1;
        if corrupted > 0 {
            self.save_to_disk();
        }
    }

    fn save_to_disk(&self) {
        let (Some(ref path), Some(ref key)) = (&self.store_path, &self.master_key) else {
            return;
        };
        let mut encoded = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            if let Ok(buf) = serde_json::to_vec(e) {
                encoded.push(buf);
            }
        }
        let slices: Vec<&[u8]> = encoded.iter().map(Vec::as_slice).collect();
        if let Err(err) = EncryptedRecordStore::save_records(path, key, &slices) {
            eprintln!("kaze-clipboard: failed persisting encrypted store: {err}");
        }
    }

    pub fn record_offer(&mut self, mime: &str, bytes: Vec<u8>, state: &AppState) -> bool {
        let cfg = &state.config.clipboard;
        if !cfg.enabled || bytes.is_empty() || bytes.len() > cfg.max_item_bytes {
            return false;
        }
        if mime_is_ignored(mime, &cfg.ignore_mimes) {
            return false;
        }
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        if let Some(pos) = self.entries.iter().position(|e| e.sha256 == digest) {
            let mut existing = self.entries.remove(pos);
            existing.timestamp = now;
            self.entries.insert(0, existing);
            self.save_to_disk();
            return true;
        }

        let thumb_rgba = if mime.starts_with("image/") {
            generate_thumbnail_rgba(&bytes)
        } else {
            None
        };
        let (is_image, preview_text) = summarize_entry(mime, &bytes, thumb_rgba.as_ref());
        if preview_text.trim().is_empty() && !is_image {
            return false;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.entries.insert(
            0,
            ClipboardEntry {
                id,
                sha256: digest,
                mime: mime.to_string(),
                payload: bytes,
                preview_text,
                is_image,
                pinned: false,
                timestamp: now,
                thumb_rgba,
            },
        );

        let max_items = cfg.max_items.max(1);
        while self.entries.len() > max_items {
            if let Some(pos) = self.entries.iter().rposition(|e| !e.pinned) {
                self.entries.remove(pos);
            } else {
                break;
            }
        }
        self.save_to_disk();
        true
    }

    fn effective_query(&self) -> String {
        if self.input.preedit.is_empty() {
            self.input.text.clone()
        } else {
            let cur = self.input.cursor.min(self.input.text.len());
            format!(
                "{}{}{}",
                &self.input.text[..cur],
                self.input.preedit,
                &self.input.text[cur..]
            )
        }
    }

    fn refilter(&mut self, max_rows: usize) {
        let q = self.effective_query().trim().to_lowercase();
        self.filtered.clear();
        // Pinned items sort first if query is empty? Wait: preserve chronological MRU order,
        // or show [PIN] badge inline so newly copied items are always right at row 0.
        for (idx, entry) in self.entries.iter().enumerate() {
            if q.is_empty()
                || entry.preview_text.to_lowercase().contains(&q)
                || entry.mime.to_lowercase().contains(&q)
            {
                self.filtered.push(idx);
            }
        }
        if self.filtered.is_empty() {
            self.selected = 0;
            self.scroll_offset = 0;
        } else {
            self.selected = self.selected.min(self.filtered.len() - 1);
            self.clamp_scroll(max_rows);
        }
    }

    fn clamp_scroll(&mut self, max_rows: usize) {
        let rows = max_rows.max(1);
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + rows {
            self.scroll_offset = self.selected + 1 - rows;
        }
        let max_off = self.filtered.len().saturating_sub(rows);
        self.scroll_offset = self.scroll_offset.min(max_off);
    }

    fn move_selection(&mut self, delta: isize, max_rows: usize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.clamp_scroll(max_rows);
    }

    fn open_overlay(&mut self, state: &AppState) -> DirtyFlags {
        self.open = true;
        self.input.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.refilter(state.config.launcher.max_rows);
        self.rebuild(state);
        DirtyFlags::CLIPBOARD | DirtyFlags::LAYOUT
    }

    fn close_overlay(&mut self) -> DirtyFlags {
        if !self.open {
            return DirtyFlags::NONE;
        }
        self.open = false;
        self.hover = None;
        self.input.clear();
        self.filtered.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.cached_spec = None;
        DirtyFlags::CLIPBOARD | DirtyFlags::LAYOUT
    }

    fn select_by_index(&mut self, entry_idx: usize, ctx: &mut ShellContext) -> bool {
        if entry_idx >= self.entries.len() {
            return false;
        }
        let entry = self.entries[entry_idx].clone();
        ctx.push_action(ShellAction::SetClipboardSelection {
            mime: entry.mime.clone(),
            bytes: entry.payload.clone(),
        });
        let moved = self.entries.remove(entry_idx);
        self.entries.insert(0, moved);
        self.save_to_disk();
        true
    }

    fn toggle_pin_index(&mut self, entry_idx: usize) -> bool {
        if let Some(e) = self.entries.get_mut(entry_idx) {
            e.pinned = !e.pinned;
            self.save_to_disk();
            true
        } else {
            false
        }
    }

    fn delete_index(&mut self, entry_idx: usize) -> bool {
        if entry_idx < self.entries.len() {
            self.entries.remove(entry_idx);
            self.save_to_disk();
            true
        } else {
            false
        }
    }

    fn clear_history(&mut self, include_pinned: bool) {
        if include_pinned {
            self.entries.clear();
        } else {
            self.entries.retain(|e| e.pinned);
        }
        self.save_to_disk();
    }

    fn rebuild(&mut self, state: &AppState) {
        if !self.open || !state.config.clipboard.enabled {
            self.cached_spec = None;
            return;
        }
        self.cached_spec = Some(build_clipboard_surface(
            state,
            &self.input,
            &self.entries,
            &self.filtered,
            self.selected,
            self.scroll_offset,
            self.hover.as_deref(),
        ));
    }
}

impl KazeExtension for ClipboardExtension {
    fn id(&self) -> &'static str {
        "clipboard"
    }

    fn on_init(&mut self, _ctx: &mut ShellContext) {
        if self.store_path.is_none() {
            if let Ok(path) = default_clipboard_store_path() {
                self.store_path = Some(path);
            }
        }
        if self.master_key.is_none() {
            if let Ok(key_path) = default_master_key_path() {
                if let Ok(key) = kaze_core::crypto::load_or_create_keyfile(&key_path) {
                    self.master_key = Some(key);
                }
            }
        }
        self.load_from_disk();
    }

    fn on_event(&mut self, event: &SystemEvent, ctx: &mut ShellContext) -> DirtyFlags {
        match event {
            SystemEvent::ClipboardOfferCaptured {
                mime,
                bytes,
                source_is_self,
            } => {
                if *source_is_self {
                    return DirtyFlags::NONE;
                }
                if self.record_offer(mime, bytes.clone(), ctx.state) && self.open {
                    self.refilter(ctx.state.config.launcher.max_rows);
                    self.rebuild(ctx.state);
                    return DirtyFlags::CLIPBOARD;
                }
                DirtyFlags::NONE
            }
            SystemEvent::ClipboardTextPasted { surface_id, text }
                if surface_id == SURFACE_ID && self.open =>
            {
                if self.input.paste_text(text) {
                    self.selected = 0;
                    self.refilter(ctx.state.config.launcher.max_rows);
                    self.rebuild(ctx.state);
                    return DirtyFlags::CLIPBOARD;
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerEnter { surface_id, x, y }
            | SystemEvent::PointerMotion { surface_id, x, y }
                if surface_id == SURFACE_ID && self.open =>
            {
                let next = self
                    .cached_spec
                    .as_ref()
                    .and_then(|spec| {
                        spec.hit_targets
                            .iter()
                            .find(|hit| hit.rect.contains(*x, *y))
                    })
                    .map(|hit| hit.id.as_str());
                if self.hover.as_deref() == next {
                    return DirtyFlags::NONE;
                }
                self.hover = next.map(str::to_owned);
                self.rebuild(ctx.state);
                DirtyFlags::CLIPBOARD
            }
            SystemEvent::PointerLeave { surface_id }
                if surface_id == SURFACE_ID && self.hover.take().is_some() =>
            {
                self.rebuild(ctx.state);
                DirtyFlags::CLIPBOARD
            }
            SystemEvent::PointerClick {
                surface_id,
                target_id,
                button,
            } if surface_id == SURFACE_ID => {
                if *button == PointerButton::Right {
                    return self.close_overlay();
                }
                if *button == PointerButton::Left {
                    if target_id == "clip:preview:copy" {
                        if let Some(&entry_idx) = self.filtered.get(self.selected) {
                            self.select_by_index(entry_idx, ctx);
                            return self.close_overlay();
                        }
                        return DirtyFlags::NONE;
                    }
                    if target_id == "clip:preview:pin" {
                        if let Some(&entry_idx) = self.filtered.get(self.selected) {
                            self.toggle_pin_index(entry_idx);
                            self.refilter(ctx.state.config.launcher.max_rows);
                            self.rebuild(ctx.state);
                            return DirtyFlags::CLIPBOARD;
                        }
                        return DirtyFlags::NONE;
                    }
                    if target_id == "clip:preview:delete" {
                        if let Some(&entry_idx) = self.filtered.get(self.selected) {
                            self.delete_index(entry_idx);
                            self.refilter(ctx.state.config.launcher.max_rows);
                            self.rebuild(ctx.state);
                            return DirtyFlags::CLIPBOARD;
                        }
                        return DirtyFlags::NONE;
                    }
                    if let Some(idx_str) = target_id.strip_prefix("clip:pin:") {
                        if let Ok(vis) = idx_str.parse::<usize>() {
                            if let Some(&entry_idx) = self.filtered.get(vis) {
                                self.toggle_pin_index(entry_idx);
                                self.refilter(ctx.state.config.launcher.max_rows);
                                self.rebuild(ctx.state);
                                return DirtyFlags::CLIPBOARD;
                            }
                        }
                    }
                    if let Some(idx_str) = target_id.strip_prefix("clip:row:") {
                        if let Ok(vis) = idx_str.parse::<usize>() {
                            if let Some(&entry_idx) = self.filtered.get(vis) {
                                self.select_by_index(entry_idx, ctx);
                                return self.close_overlay();
                            }
                        }
                    }
                }
                DirtyFlags::NONE
            }
            SystemEvent::PointerScroll {
                surface_id,
                delta_y,
                ..
            } if surface_id == SURFACE_ID => {
                let delta = if *delta_y > 0.0 { 1 } else { -1 };
                self.move_selection(delta, ctx.state.config.launcher.max_rows);
                self.rebuild(ctx.state);
                DirtyFlags::CLIPBOARD
            }
            SystemEvent::KeyInput { surface_id, key }
                if surface_id == SURFACE_ID && key.pressed =>
            {
                let max_rows = ctx.state.config.launcher.max_rows;
                if key.modifiers.ctrl && (key.keysym == KEY_P_LOWER || key.keysym == KEY_P_UPPER) {
                    if let Some(&entry_idx) = self.filtered.get(self.selected) {
                        self.toggle_pin_index(entry_idx);
                        self.refilter(max_rows);
                        self.rebuild(ctx.state);
                        return DirtyFlags::CLIPBOARD;
                    }
                    return DirtyFlags::NONE;
                }
                if key.modifiers.shift && key.keysym == KEY_DELETE {
                    if let Some(&entry_idx) = self.filtered.get(self.selected) {
                        self.delete_index(entry_idx);
                        self.refilter(max_rows);
                        self.rebuild(ctx.state);
                        return DirtyFlags::CLIPBOARD;
                    }
                    return DirtyFlags::NONE;
                }
                match key.keysym {
                    KEY_DOWN => {
                        self.move_selection(1, max_rows);
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    }
                    KEY_UP => {
                        self.move_selection(-1, max_rows);
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    }
                    KEY_TAB => {
                        self.move_selection(if key.modifiers.shift { -1 } else { 1 }, max_rows);
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    }
                    KEY_PAGE_DOWN => {
                        self.move_selection(max_rows as isize, max_rows);
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    }
                    KEY_PAGE_UP => {
                        self.move_selection(-(max_rows as isize), max_rows);
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    }
                    _ => match self.input.handle_key(key, &ctx.state.config.input.keybinds) {
                        TextInputOutcome::Cancel => self.close_overlay(),
                        TextInputOutcome::Submit => {
                            if let Some(&entry_idx) = self.filtered.get(self.selected) {
                                self.select_by_index(entry_idx, ctx);
                            }
                            self.close_overlay()
                        }
                        TextInputOutcome::Copy(s) | TextInputOutcome::Cut(s) => {
                            ctx.push_action(ShellAction::SetClipboardText(s));
                            self.refilter(max_rows);
                            self.rebuild(ctx.state);
                            DirtyFlags::CLIPBOARD
                        }
                        TextInputOutcome::RequestPaste => {
                            ctx.push_action(ShellAction::RequestClipboardPaste {
                                surface_id: SURFACE_ID.to_string(),
                            });
                            DirtyFlags::NONE
                        }
                        TextInputOutcome::Changed => {
                            self.selected = 0;
                            self.refilter(max_rows);
                            self.rebuild(ctx.state);
                            DirtyFlags::CLIPBOARD
                        }
                        TextInputOutcome::None => DirtyFlags::NONE,
                    },
                }
            }
            SystemEvent::ImeInput { surface_id, ime } if surface_id == SURFACE_ID => {
                if self.input.handle_ime(ime) {
                    if matches!(
                        ime,
                        ImeEvent::Commit(_) | ImeEvent::DeleteSurrounding { .. }
                    ) {
                        self.selected = 0;
                    }
                    self.refilter(ctx.state.config.launcher.max_rows);
                    self.rebuild(ctx.state);
                    DirtyFlags::CLIPBOARD
                } else {
                    DirtyFlags::NONE
                }
            }
            SystemEvent::SurfaceClosed { surface_id }
            | SystemEvent::KeyboardFocusLost { surface_id }
                if surface_id == SURFACE_ID =>
            {
                self.close_overlay()
            }
            SystemEvent::ConfigReloaded
            | SystemEvent::ThemeChanged(_)
            | SystemEvent::LayoutPresetChanged(_) => {
                if !ctx.state.config.clipboard.enabled {
                    return self.close_overlay();
                }
                if self.open {
                    self.clamp_scroll(ctx.state.config.launcher.max_rows);
                    self.rebuild(ctx.state);
                    DirtyFlags::CLIPBOARD | DirtyFlags::THEME
                } else {
                    DirtyFlags::NONE
                }
            }
            _ => DirtyFlags::NONE,
        }
    }

    fn on_ipc(&mut self, cmd: &str, args: &[String], ctx: &mut ShellContext) -> IpcResult {
        match cmd {
            "clipboard-toggle" => {
                if !ctx.state.config.clipboard.enabled {
                    return IpcResult::Handled {
                        ok: false,
                        message: "clipboard history disabled in config".into(),
                        dirty: DirtyFlags::NONE,
                    };
                }
                if self.open {
                    let dirty = self.close_overlay();
                    IpcResult::Handled {
                        ok: true,
                        message: "closed".into(),
                        dirty,
                    }
                } else {
                    let dirty = self.open_overlay(ctx.state);
                    IpcResult::Handled {
                        ok: true,
                        message: "opened".into(),
                        dirty,
                    }
                }
            }
            "clipboard-list" => {
                if args.iter().any(|a| a == "--json") {
                    let list: Vec<_> = self
                        .entries
                        .iter()
                        .map(|e| {
                            serde_json::json!({
                                "id": e.id,
                                "mime": e.mime,
                                "pinned": e.pinned,
                                "is_image": e.is_image,
                                "bytes": e.payload.len(),
                                "preview": e.preview_text,
                            })
                        })
                        .collect();
                    let json = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
                    return IpcResult::Handled {
                        ok: true,
                        message: json,
                        dirty: DirtyFlags::NONE,
                    };
                }
                let lines: Vec<String> = self
                    .entries
                    .iter()
                    .map(|e| {
                        format!(
                            "{}\t{}\t{}\t{}",
                            e.id,
                            if e.pinned { "PIN" } else { "-" },
                            e.mime,
                            e.preview_text
                        )
                    })
                    .collect();
                IpcResult::Handled {
                    ok: true,
                    message: lines.join("\n"),
                    dirty: DirtyFlags::NONE,
                }
            }
            "clipboard-select" => {
                let Some(id) = args.first().and_then(|s| s.parse::<u64>().ok()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: clipboard-select <id>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
                    self.select_by_index(pos, ctx);
                    let dirty = self.close_overlay();
                    IpcResult::Handled {
                        ok: true,
                        message: format!("selected {id}"),
                        dirty,
                    }
                } else {
                    IpcResult::Handled {
                        ok: false,
                        message: format!("clipboard entry {id} not found"),
                        dirty: DirtyFlags::NONE,
                    }
                }
            }
            "clipboard-pin" => {
                let Some(id) = args.first().and_then(|s| s.parse::<u64>().ok()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: clipboard-pin <id>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
                    self.toggle_pin_index(pos);
                    let pinned = self.entries[pos].pinned;
                    let dirty = if self.open {
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    } else {
                        DirtyFlags::NONE
                    };
                    IpcResult::Handled {
                        ok: true,
                        message: format!("{id} pinned={pinned}"),
                        dirty,
                    }
                } else {
                    IpcResult::Handled {
                        ok: false,
                        message: format!("clipboard entry {id} not found"),
                        dirty: DirtyFlags::NONE,
                    }
                }
            }
            "clipboard-delete" => {
                let Some(id) = args.first().and_then(|s| s.parse::<u64>().ok()) else {
                    return IpcResult::Handled {
                        ok: false,
                        message: "usage: clipboard-delete <id>".into(),
                        dirty: DirtyFlags::NONE,
                    };
                };
                if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
                    self.delete_index(pos);
                    let dirty = if self.open {
                        self.refilter(ctx.state.config.launcher.max_rows);
                        self.rebuild(ctx.state);
                        DirtyFlags::CLIPBOARD
                    } else {
                        DirtyFlags::NONE
                    };
                    IpcResult::Handled {
                        ok: true,
                        message: format!("deleted {id}"),
                        dirty,
                    }
                } else {
                    IpcResult::Handled {
                        ok: false,
                        message: format!("clipboard entry {id} not found"),
                        dirty: DirtyFlags::NONE,
                    }
                }
            }
            "clipboard-clear" => {
                let all = match args {
                    [] => false,
                    [flag] if flag == "--all" => true,
                    _ => {
                        return IpcResult::Handled {
                            ok: false,
                            message: "usage: clipboard-clear [--all]".into(),
                            dirty: DirtyFlags::NONE,
                        }
                    }
                };
                self.clear_history(all);
                let dirty = if self.open {
                    self.refilter(ctx.state.config.launcher.max_rows);
                    self.rebuild(ctx.state);
                    DirtyFlags::CLIPBOARD
                } else {
                    DirtyFlags::NONE
                };
                IpcResult::Handled {
                    ok: true,
                    message: if all {
                        "cleared all entries".into()
                    } else {
                        "cleared unpinned entries".into()
                    },
                    dirty,
                }
            }
            _ => IpcResult::Unhandled,
        }
    }

    fn surfaces(&self) -> Vec<SurfaceSpec> {
        self.cached_spec.iter().cloned().collect()
    }
}

const MIN_CLIPBOARD_WIDTH: u32 = 560;
const PREVIEW_MIN_HEIGHT: f32 = 160.0;
const MAX_PREVIEW_CHARACTERS: usize = 800;

fn build_clipboard_surface(
    state: &AppState,
    input: &TextInputState,
    entries: &[ClipboardEntry],
    filtered: &[usize],
    selected: usize,
    scroll_offset: usize,
    hover: Option<&str>,
) -> SurfaceSpec {
    let cfg = &state.config.launcher;
    let tokens = &state.design;
    let parent = BackgroundRole::Popover;
    let foreground = tokens.color(ColorRole::Foreground(ForegroundRole::Primary));
    let muted = tokens.color(ColorRole::Foreground(ForegroundRole::Muted));
    let divider = tokens.color(ColorRole::Border(BorderRole::Divider));
    let inset = tokens.geometry.panel_inset.0;
    let gap = tokens.geometry.item_gap.0;
    let search = tokens.components.metrics(ComponentId::SearchInput);
    let badge = tokens.components.metrics(ComponentId::LabelBadge);
    let row = tokens.components.metrics(ComponentId::DetailRow);
    let thumb = tokens.components.metrics(ComponentId::Thumbnail);
    let pin = tokens.components.metrics(ComponentId::CompactIconButton);
    let title = tokens.typography.style(TypeRole::LabelMd);
    let caption = tokens.typography.style(TypeRole::Caption);
    let preferred = cfg.width.clamp(MIN_CLIPBOARD_WIDTH, 960);
    let width = state
        .focused_monitor
        .as_ref()
        .and_then(|name| state.outputs.get(name))
        .filter(|output| output.width > 0)
        .map_or(preferred, |output| {
            preferred.min((output.width as f32 - 2.0 * inset).max(1.0) as u32)
        });
    let w = width as f32;
    let inner = (w - inset * 2.0).max(1.0);
    let row_count = filtered.len().clamp(1, cfg.max_rows.max(1));
    let rows_h = row_count as f32 * row.height.0 + row_count.saturating_sub(1) as f32 * gap;
    let divider_y = inset + search.height.0 + gap;
    let list_y = divider_y + gap;
    let list_w = (inner - 2.0 * gap).max(1.0) * 0.47;
    let split_x = inset + list_w + gap;
    let prev_x = split_x + gap;
    let prev_w = (w - inset - prev_x).max(1.0);
    let btn_h = tokens.geometry.control_height.0;
    let btn_widths = [
        tokens
            .components
            .metrics(ComponentId::PrimaryButton)
            .min_width
            .0,
        tokens
            .components
            .metrics(ComponentId::SecondaryButton)
            .min_width
            .0,
        tokens
            .components
            .metrics(ComponentId::DangerButton)
            .min_width
            .0,
    ];
    let buttons_w = btn_widths.iter().sum::<f32>() + gap * 2.0;
    let stacked = buttons_w > prev_w;
    let buttons_h = if stacked {
        btn_h * 3.0 + gap * 2.0
    } else {
        btn_h
    };
    let content_h = if filtered.is_empty() {
        rows_h
    } else {
        rows_h.max(buttons_h + caption.line_height.0 + gap * 2.0 + PREVIEW_MIN_HEIGHT)
    };
    let total_h = (list_y + content_h + inset).ceil() as u32;
    let mut commands = Vec::with_capacity(row_count * 6 + 20);
    let mut hit_targets = Vec::with_capacity(row_count * 2 + 3);

    let prompt = t(I18nKey::LauncherPromptClip);
    let count_w = (badge.min_width.0 + 2.0 * badge.pad_x.0 + title.size_px.0).min(inner * 0.2);
    let prompt_w = (prompt.chars().count() as f32 * title.size_px.0 * 0.62 + title.size_px.0)
        .min((inner - search.min_width.0 - count_w - 2.0 * gap).max(0.0));
    paint::draw_text(
        &mut commands,
        tokens,
        Rect::new(inset, inset, prompt_w, search.height.0),
        prompt,
        foreground,
        TypeRole::LabelMd,
        TextAlign::Left,
        1,
    );
    let search_x = inset + prompt_w + gap;
    let search_layout = paint::draw_search(
        &mut commands,
        tokens,
        Control::new(
            Rect::new(
                search_x,
                inset,
                (inner - prompt_w - count_w - 2.0 * gap).max(1.0),
                search.height.0,
            ),
            parent,
        )
        .with_state(ControlState {
            keyboard_focus: true,
            ..Default::default()
        }),
        Input {
            text: &input.text,
            preedit: &input.preedit,
            cursor_byte: input.cursor,
            selection: input.selection_range(),
            placeholder: t(I18nKey::LauncherPlaceholderClip),
            password: false,
            error: false,
        },
    );
    let caret = search_layout.content;
    paint::draw_badge(
        &mut commands,
        tokens,
        Rect::new(
            w - inset - count_w,
            inset + (search.height.0 - badge.height.0) * 0.5,
            count_w,
            badge.height.0,
        ),
        &format!("{}/{}", filtered.len(), entries.len()),
        AccentRole::Accent,
    );
    paint::draw_hairline(
        &mut commands,
        Rect::new(inset, divider_y, inner, 0.0),
        false,
        divider,
    );

    if filtered.is_empty() {
        paint::draw_text(
            &mut commands,
            tokens,
            Rect::new(inset, list_y, inner, row.height.0),
            t(I18nKey::ClipboardEmpty),
            muted,
            TypeRole::BodyMd,
            TextAlign::Center,
            1,
        );
    }
    let end = scroll_offset.saturating_add(row_count).min(filtered.len());
    let start = scroll_offset.min(end);
    for (vis_idx, &entry_idx) in filtered[start..end].iter().enumerate() {
        let entry = &entries[entry_idx];
        let list_pos = start + vis_idx;
        let row_id = format!("clip:row:{list_pos}");
        let pin_id = format!("clip:pin:{list_pos}");
        let style = ControlState {
            selected: list_pos == selected,
            hovered: hover == Some(row_id.as_str()),
            ..Default::default()
        };
        let rect = Rect::new(
            inset,
            list_y + vis_idx as f32 * (row.height.0 + gap),
            list_w,
            row.height.0,
        );
        let layout = paint::draw_list_row(
            &mut commands,
            tokens,
            Control::new(rect, parent).with_state(style),
            Content::default(),
        );

        let mut text_x = layout.content.x;
        let pin_rect = Rect::new(
            rect.x + rect.w - row.pad_x.0 - pin.min_width.0,
            rect.y + (rect.h - pin.height.0) * 0.5,
            pin.min_width.0,
            pin.height.0,
        );
        let pin_layout = paint::draw_button(
            &mut commands,
            tokens,
            Control::new(pin_rect, parent).with_state(ControlState {
                selected: entry.pinned,
                hovered: hover == Some(pin_id.as_str()),
                ..Default::default()
            }),
            Button::CompactIcon,
            Content {
                icon: Some(IconKind::Pin),
                text: "",
            },
        );
        hit_targets.extend(pin_layout.hit_target(pin_id));
        hit_targets.extend(layout.hit_target(row_id));
        let fill = tokens.tonal_background(parent, style, AccentRole::Accent);
        if let Some((tw, th, rgba)) = &entry.thumb_rgba {
            let thumb_w = thumb.min_width.0.min((pin_rect.x - text_x).max(1.0) * 0.4);
            let thumb_h = thumb.height.0;
            let thumbnail = Rect::new(text_x, rect.y + (rect.h - thumb_h) * 0.5, thumb_w, thumb_h);
            commands.push(preview_image(thumbnail, *tw, *th, rgba));
            text_x += thumb_w + row.icon_gap.0;
        } else {
            let side = row.icon_size.0;
            let icon = if entry.is_image {
                IconKind::Photo
            } else {
                IconKind::FileText
            };
            let ink = tokens.foreground_for(
                ColorRole::Foreground(ForegroundRole::Muted),
                fill,
                TEXT_CONTRAST,
            );
            paint::draw_icon(
                &mut commands,
                Rect::new(text_x, rect.y + (rect.h - side) * 0.5, side, side),
                icon,
                ink,
                false,
                None,
            );
            text_x += side + row.icon_gap.0;
        }
        let text_w = (pin_rect.x - row.icon_gap.0 - text_x).max(0.0);
        let text_y = rect.y + (rect.h - title.line_height.0 - caption.line_height.0).max(0.0) * 0.5;
        let ink = tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Primary),
            fill,
            TEXT_CONTRAST,
        );
        let hint = tokens.foreground_for(
            ColorRole::Foreground(ForegroundRole::Muted),
            fill,
            TEXT_CONTRAST,
        );
        paint::draw_text(
            &mut commands,
            tokens,
            Rect::new(text_x, text_y, text_w, title.line_height.0),
            entry.preview_text.as_str(),
            ink,
            TypeRole::LabelMd,
            TextAlign::Left,
            1,
        );
        paint::draw_text(
            &mut commands,
            tokens,
            Rect::new(
                text_x,
                text_y + title.line_height.0,
                text_w,
                caption.line_height.0,
            ),
            format!("#{} - {}", entry.id, entry.mime),
            hint,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );
    }

    if let Some(entry) = filtered.get(selected).and_then(|idx| entries.get(*idx)) {
        paint::draw_hairline(
            &mut commands,
            Rect::new(
                split_x,
                divider_y,
                0.0,
                (total_h as f32 - inset - divider_y).max(0.0),
            ),
            true,
            divider,
        );
        let actions = [
            ("clip:preview:copy", "Copy", Button::Primary, false),
            (
                "clip:preview:pin",
                if entry.pinned { "Unpin" } else { "Pin" },
                Button::Secondary,
                entry.pinned,
            ),
            ("clip:preview:delete", "Delete", Button::Danger, false),
        ];
        let extra_w = (prev_w - buttons_w).max(0.0) / actions.len() as f32;
        let mut x = prev_x;
        let mut y = list_y;
        for ((id, text, variant, selected), min_w) in actions.into_iter().zip(btn_widths) {
            let btn_w = if stacked { prev_w } else { min_w + extra_w };
            let rect = Rect::new(x, y, btn_w, btn_h);
            let layout = paint::draw_button(
                &mut commands,
                tokens,
                Control::new(rect, parent).with_state(ControlState {
                    selected,
                    hovered: hover == Some(id),
                    ..Default::default()
                }),
                variant,
                Content { text, icon: None },
            );
            hit_targets.extend(layout.hit_target(id));
            if stacked {
                y += btn_h + gap;
            } else {
                x += btn_w + gap;
            }
        }
        let meta_y = list_y + buttons_h + gap;
        paint::draw_text(
            &mut commands,
            tokens,
            Rect::new(prev_x, meta_y, prev_w, caption.line_height.0),
            format!(
                "#{} - {} - {} B{}",
                entry.id,
                entry.mime,
                entry.payload.len(),
                if entry.pinned { " - Pinned" } else { "" }
            ),
            muted,
            TypeRole::Caption,
            TextAlign::Left,
            1,
        );

        let box_y = meta_y + caption.line_height.0 + gap;
        let box_h = (list_y + content_h - box_y).max(1.0);
        let preview = Rect::new(prev_x, box_y, prev_w, box_h);
        paint::draw_tonal_card(
            &mut commands,
            tokens,
            Control::new(preview, parent),
            tokens.geometry.card_radius.0,
        );
        let card_pad = gap.max(10.0);
        let padded = Rect::new(
            preview.x + card_pad,
            preview.y + card_pad,
            (preview.w - 2.0 * card_pad).max(1.0),
            (preview.h - 2.0 * card_pad).max(1.0),
        );
        if let Some((tw, th, rgba)) = &entry.thumb_rgba {
            commands.push(preview_image(padded, *tw, *th, rgba));
        } else {
            let raw = String::from_utf8_lossy(&entry.payload);
            let full_preview: String = raw.chars().take(MAX_PREVIEW_CHARACTERS).collect();
            paint::draw_text(
                &mut commands,
                tokens,
                padded,
                full_preview,
                foreground,
                TypeRole::BodyMd,
                TextAlign::Left,
                10,
            );
        }
    }
    let mut spec = SurfaceSpec {
        id: SURFACE_ID.into(),
        namespace: NAMESPACE.into(),
        output: None,
        layer: Layer::Overlay,
        keyboard_interactivity: KeyboardMode::Exclusive,
        anchor: Anchor::TOP,
        exclusive_zone: 0,
        width,
        height: total_h,
        margin: EdgeInsets {
            top: (cfg.offset_y - state.top_bar_reserved_height())
                .max(kaze_core::design::POPOVER_GAP),
            ..Default::default()
        },
        corner_radius: tokens.geometry.panel_radius.0,
        background: Color::TRANSPARENT,
        border_color: Color::TRANSPARENT,
        border_width: 0.0,
        commands,
        hit_targets,
        animating: false,
        input_regions: None,
        ime_cursor_rect: Some(Rect::new(caret.x, caret.y, f32::from(HAIRLINE.0), caret.h)),
        track_pointer_motion: true,
    };
    paint::draw_surface_frame(&mut spec, tokens, ElevationLevel::Level2);
    spec
}

fn preview_image(rect: Rect, width: u32, height: u32, rgba: &Arc<[u8]>) -> PaintCmd {
    let scale = (rect.w / width.max(1) as f32).min(rect.h / height.max(1) as f32);
    let w = width as f32 * scale;
    let h = height as f32 * scale;
    PaintCmd::Image {
        rect: Rect::new(
            rect.x + (rect.w - w) * 0.5,
            rect.y + (rect.h - h) * 0.5,
            w,
            h,
        ),
        width,
        height,
        rgba_premul: Arc::clone(rgba),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};
    use kaze_core::Config;
    use std::io::Cursor;

    fn make_png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, Rgba([0xe6, 0x19, 0x19, 0xff]));
        let mut cursor = Cursor::new(Vec::new());
        img.write_to(&mut cursor, ImageFormat::Png)
            .expect("png encode");
        cursor.into_inner()
    }

    #[test]
    fn rejects_secret_mime_and_oversized_50mib_items_without_storing() {
        let state = AppState::new(Config::default());
        let mut ext = ClipboardExtension::default();

        // Secret MIME rejected with 0 bytes stored.
        assert!(!ext.record_offer(
            "x-kde-passwordManagerHint",
            b"super-secret-password".to_vec(),
            &state
        ));
        assert!(ext.entries().is_empty());

        // 50 MiB item exceeds 10 MiB limit and is rejected cleanly.
        let huge = vec![b'A'; 50 * 1024 * 1024];
        assert!(!ext.record_offer("text/plain", huge, &state));
        assert!(ext.entries().is_empty());
    }

    #[test]
    fn creates_real_thumbnail_le_256px_and_deduplicates_sha256() {
        let mut state = AppState::new(Config::default());
        let mut ext = ClipboardExtension::default();
        let png = make_png(500, 500);
        assert!(ext.record_offer("image/png", png.clone(), &state));
        assert!(ext.record_offer("text/plain", b"hello".to_vec(), &state));
        // Duplicate PNG pushes existing entry back to index 0 without creating a 3rd entry.
        assert!(ext.record_offer("image/png", png, &state));
        assert_eq!(ext.entries().len(), 2);
        let first = &ext.entries()[0];
        let (tw, th, _) = first.thumb_rgba.as_ref().expect("thumbnail generated");
        assert!(*tw <= 256 && *th <= 256 && *tw > 0 && *th > 0);

        let mut ctx = ShellContext::new(&mut state);
        ext.on_ipc("clipboard-toggle", &[], &mut ctx);
        let specs = ext.surfaces();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].width, MIN_CLIPBOARD_WIDTH);
        assert!(specs[0]
            .commands
            .iter()
            .any(|c| matches!(c, PaintCmd::Image { .. })));
        assert!(specs[0]
            .hit_targets
            .iter()
            .any(|h| h.id == "clip:preview:copy"));
        assert!(specs[0]
            .hit_targets
            .iter()
            .any(|h| h.id == "clip:preview:pin"));
        assert!(specs[0]
            .hit_targets
            .iter()
            .any(|h| h.id == "clip:preview:delete"));
    }

    #[test]
    fn pin_survives_250_inserts_and_clear_and_disk_store_has_zero_plaintext() {
        let dir = std::env::temp_dir().join("kaze-clipboard-5c-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let store_path = dir.join("clipboard.enc");
        let key = MasterKey::generate();

        let mut state = AppState::new(Config::default());
        let mut ext = ClipboardExtension::new(Some(store_path.clone()), Some(key.clone()));
        assert!(ext.record_offer("text/plain", b"PINNED_SECRET_TOKEN_XYZ".to_vec(), &state));
        let pinned_id = ext.entries()[0].id;
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("clipboard-toggle", &[], &mut ctx);
            ext.on_event(
                &SystemEvent::KeyInput {
                    surface_id: SURFACE_ID.into(),
                    key: kaze_core::KeyEvent {
                        keysym: KEY_P_LOWER,
                        utf8: None,
                        modifiers: kaze_core::KeyModifiers {
                            ctrl: true,
                            ..Default::default()
                        },
                        pressed: true,
                    },
                },
                &mut ctx,
            );
            assert!(ext.entries()[0].pinned);
        }

        for i in 0..250u32 {
            assert!(ext.record_offer("text/plain", format!("entry-item-{i}").into_bytes(), &state));
        }
        assert!(ext.entries().len() <= 200);
        assert!(ext.entries().iter().any(|e| e.id == pinned_id && e.pinned));

        // Verify zero plaintext leaks into encrypted store on disk!
        let disk_bytes = std::fs::read(&store_path).expect("read encrypted store");
        assert!(!disk_bytes
            .windows(b"PINNED_SECRET_TOKEN_XYZ".len())
            .any(|w| w == b"PINNED_SECRET_TOKEN_XYZ"));

        // `clipboard-clear` preserves pinned item; reload from disk still has it.
        {
            let mut ctx = ShellContext::new(&mut state);
            assert!(matches!(
                ext.on_ipc(
                    "clipboard-clear",
                    &["--all".into(), "unexpected".into()],
                    &mut ctx
                ),
                IpcResult::Handled { ok: false, .. }
            ));
            ext.on_ipc("clipboard-clear", &[], &mut ctx);
        }
        assert_eq!(ext.entries().len(), 1);
        assert_eq!(ext.entries()[0].id, pinned_id);

        let reloaded = ClipboardExtension::new(Some(store_path.clone()), Some(key));
        assert_eq!(reloaded.entries().len(), 1);
        assert_eq!(reloaded.entries()[0].payload, b"PINNED_SECRET_TOKEN_XYZ");

        // `clipboard-clear --all` removes pinned item too.
        {
            let mut ctx = ShellContext::new(&mut state);
            ext.on_ipc("clipboard-clear", &["--all".into()], &mut ctx);
        }
        assert!(ext.entries().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
