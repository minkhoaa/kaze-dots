use std::{
    collections::{HashSet, VecDeque},
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use wayland_client::{
    backend::ObjectId, protocol::wl_seat::WlSeat, Connection, Dispatch, Proxy, QueueHandle,
};
use zeroize::Zeroize;

use super::clipboard_globals::{ext, wlr, ClipboardGlobals, ExtDevice, WlrDevice};
use ext::{
    ext_data_control_device_v1 as ext_device,
    ext_data_control_offer_v1::{self as ext_offer, ExtDataControlOfferV1 as ExtOffer},
    ext_data_control_source_v1::{self as ext_source, ExtDataControlSourceV1 as ExtSource},
};
use wlr::{
    zwlr_data_control_device_v1 as wlr_device,
    zwlr_data_control_offer_v1::{self as wlr_offer, ZwlrDataControlOfferV1 as WlrOffer},
    zwlr_data_control_source_v1::{self as wlr_source, ZwlrDataControlSourceV1 as WlrSource},
};

const TEXT: &[&str] = &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];
const IMAGE: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/jxl",
    "image/avif",
    "image/heic",
    "image/heif",
    "image/webp",
];
const SENSITIVE_MIMES: &[&str] = &[
    "x-kde-passwordManagerHint",
    "application/x-nspasteboard-concealed-type",
    "ExcludeClipboardContentFromMonitorProcessing",
];
const HISTORY_BYTES: usize = 16 * 1024 * 1024;
const MAX_DESERIALIZE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_CLIPBOARD_TEXT_BYTES: usize = 4 * 1024 * 1024;
const MAX_BACKUP_BYTES: usize = 200 * 1024 * 1024;
const MAX_ARCHIVE_QUEUE: usize = 256;
const MAX_WRITES: usize = 16;
const MAX_TRANSFER_TIME: Duration = Duration::from_secs(4);
const IO_BUDGET: usize = 256 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClipboardEntry {
    pub mime_type: String,
    pub mime_types: Vec<String>,
    #[serde(
        serialize_with = "serialize_data",
        deserialize_with = "deserialize_data"
    )]
    pub data: Arc<[u8]>,
    pub captured_at: SystemTime,
    pub pinned: bool,
}

const BASE64_ENCODE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_ENCODE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(BASE64_ENCODE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ENCODE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ENCODE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn decode_base64(input: &str) -> Result<Vec<u8>, &'static str> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length");
    }
    let pad = if bytes.ends_with(b"==") {
        2
    } else {
        usize::from(bytes.ends_with(b"="))
    };
    let decoded_len = bytes.len() / 4 * 3 - pad;
    if decoded_len > MAX_DESERIALIZE_BYTES {
        return Err("base64 payload exceeds limit");
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(decoded_len);
    for (idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = (idx + 1) * 4 == bytes.len();
        let a = val(chunk[0]).ok_or("invalid base64 character")?;
        let b = val(chunk[1]).ok_or("invalid base64 character")?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] == b'=' {
            if !is_last || chunk[3] != b'=' || b & 15 != 0 {
                return Err("invalid base64 padding");
            }
            break;
        }
        let c = val(chunk[2]).ok_or("invalid base64 character")?;
        out.push((b << 4) | (c >> 2));
        if chunk[3] == b'=' {
            if !is_last || c & 3 != 0 {
                return Err("invalid base64 padding");
            }
            break;
        }
        let d = val(chunk[3]).ok_or("invalid base64 character")?;
        out.push((c << 6) | d);
    }
    Ok(out)
}

fn serialize_data<S: serde::Serializer>(data: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    if data.len() > MAX_DESERIALIZE_BYTES {
        return Err(serde::ser::Error::custom("clipboard payload exceeds limit"));
    }
    serializer.serialize_str(&encode_base64(data))
}

fn deserialize_data<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Arc<[u8]>, D::Error> {
    struct DataVisitor;

    impl<'de> serde::de::Visitor<'de> for DataVisitor {
        type Value = Arc<[u8]>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a base64 string or byte sequence")
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
            decode_base64(value)
                .map(Arc::from)
                .map_err(serde::de::Error::custom)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let cap = seq.size_hint().unwrap_or(0).min(64 * 1024);
            let mut bytes = Vec::with_capacity(cap);
            while let Some(byte) = seq.next_element::<u8>()? {
                if bytes.len() >= MAX_DESERIALIZE_BYTES {
                    return Err(serde::de::Error::custom("clipboard payload exceeds limit"));
                }
                bytes.push(byte);
            }
            Ok(Arc::from(bytes))
        }
    }

    deserializer.deserialize_any(DataVisitor)
}

impl ClipboardEntry {
    pub fn valid_for_history(&self) -> bool {
        valid_payload(&self.mime_type, &self.data)
    }

    fn fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (&self.mime_type, &self.data).hash(&mut hasher);
        hasher.finish()
    }

    pub fn is_image(&self) -> bool {
        self.mime_type.starts_with("image/")
    }
    pub fn plain_text(&self) -> Option<String> {
        entry_plain_text(self)
    }
    pub fn text_preview(&self) -> Option<String> {
        if self.is_image() {
            return None;
        }
        Some(
            String::from_utf8_lossy(&self.data[..self.data.len().min(200)])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardPersistenceState {
    Opening,
    Ready,
    #[default]
    Unavailable,
    Cancelled,
    DeniedOrLocked,
    MissingKey,
    RecoveryRequired,
    BackendError,
}

pub trait ClipboardPersistence {
    fn generation(&self) -> u64 {
        0
    }
    fn prepare_save(&mut self) {}
    fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState>;
    fn save(&mut self, entries: &VecDeque<ClipboardEntry>)
        -> Result<(), ClipboardPersistenceState>;
}

#[derive(PartialEq, Eq)]
enum Device {
    Ext(ExtDevice),
    Wlr(WlrDevice),
}
enum Offer {
    Ext(ExtOffer),
    Wlr(WlrOffer),
}
enum Source {
    Ext(ExtSource),
    Wlr(WlrSource),
}

impl Device {
    fn id(&self) -> ObjectId {
        match self {
            Self::Ext(p) => p.id(),
            Self::Wlr(p) => p.id(),
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        match self {
            Self::Ext(p) if p.is_alive() => p.destroy(),
            Self::Wlr(p) if p.is_alive() => p.destroy(),
            _ => {}
        }
    }
}

impl Offer {
    fn id(&self) -> ObjectId {
        match self {
            Self::Ext(p) => p.id(),
            Self::Wlr(p) => p.id(),
        }
    }
    fn receive(&self, mime: String, fd: BorrowedFd<'_>) {
        match self {
            Self::Ext(p) => p.receive(mime, fd),
            Self::Wlr(p) => p.receive(mime, fd),
        }
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        match self {
            Self::Ext(p) if p.is_alive() => p.destroy(),
            Self::Wlr(p) if p.is_alive() => p.destroy(),
            _ => {}
        }
    }
}

impl Source {
    fn id(&self) -> ObjectId {
        match self {
            Self::Ext(p) => p.id(),
            Self::Wlr(p) => p.id(),
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        match self {
            Self::Ext(p) if p.is_alive() => p.destroy(),
            Self::Wlr(p) if p.is_alive() => p.destroy(),
            _ => {}
        }
    }
}

struct Offered {
    offer: Offer,
    mimes: Vec<String>,
    sensitive: bool,
}
struct Transfer {
    id: u64,
    fd: File,
    deadline: Instant,
}
#[derive(Default)]
struct SecretText(Vec<u8>);

impl Drop for SecretText {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

fn scrub(bytes: &mut [u8]) {
    bytes.zeroize();
}

fn receive_mime(mimes: &[String], sensitive: bool) -> Option<&'static str> {
    TEXT.iter()
        .chain(IMAGE.iter().filter(|_| !sensitive))
        .copied()
        .find(|mime| mimes.iter().any(|offered| offered == mime))
}

struct Incoming {
    transfer: Transfer,
    _offer: Offer,
    mime: String,
    data: SecretText,
    sensitive: bool,
}
struct Outgoing {
    transfer: Transfer,
    source: ObjectId,
    data: Arc<[u8]>,
    offset: usize,
}

const MAX_OFFERS: usize = 16;

struct OfferQueue<T> {
    items: VecDeque<(ObjectId, T)>,
}

impl<T> Default for OfferQueue<T> {
    fn default() -> Self {
        Self {
            items: VecDeque::new(),
        }
    }
}

impl<T> OfferQueue<T> {
    fn insert(&mut self, id: ObjectId, value: T) {
        if let Some(pos) = self.items.iter().position(|(existing, _)| *existing == id) {
            self.items.remove(pos);
        }
        while self.items.len() >= MAX_OFFERS {
            self.items.pop_front();
        }
        self.items.push_back((id, value));
    }

    fn get_mut(&mut self, id: &ObjectId) -> Option<&mut T> {
        self.items
            .iter_mut()
            .find_map(|(existing, value)| (existing == id).then_some(value))
    }

    fn remove(&mut self, id: &ObjectId) -> Option<T> {
        let pos = self.items.iter().position(|(existing, _)| existing == id)?;
        self.items.remove(pos).map(|(_, value)| value)
    }

    fn clear(&mut self) {
        self.items.clear();
    }

    fn shrink_to_fit(&mut self) {
        self.items.shrink_to_fit();
    }
}

pub struct ClipboardService {
    device: Option<Device>,
    seat: Option<WlSeat>,
    manager: Option<ObjectId>,
    offers: OfferQueue<Offered>,
    source: Option<(Source, ClipboardEntry)>,
    read: Option<Incoming>,
    writes: Vec<Outgoing>,
    history: VecDeque<ClipboardEntry>,
    revision: u64,
    next_transfer: u64,
    selection: Option<ClipboardEntry>,
    sensitive_selection: Option<SecretText>,
    backup: Option<ClipboardEntry>,
    orphan: bool,
    retain: bool,
    paused: bool,
    keep_from_closed_apps: bool,
    history_limit: usize,
    history_bytes: usize,
    image_history_bytes: usize,
    archive_capture_enabled: bool,
    pending_archived_texts: VecDeque<(SystemTime, String, String)>,
    last_archived_text: Option<String>,
    persistence: Option<Box<dyn ClipboardPersistence>>,
    persistence_state: ClipboardPersistenceState,
    loaded_generation: Option<u64>,
    cleared_before_restore: bool,
    unpinned_cleared_before_restore: bool,
    deleted_before_restore: HashSet<u64>,
    unsaved: bool,
}

impl Default for ClipboardService {
    fn default() -> Self {
        Self {
            device: None,
            seat: None,
            manager: None,
            offers: OfferQueue::default(),
            source: None,
            read: None,
            writes: Vec::new(),
            history: VecDeque::new(),
            revision: 0,
            next_transfer: 0,
            selection: None,
            sensitive_selection: None,
            backup: None,
            orphan: false,
            retain: true,
            paused: false,
            keep_from_closed_apps: true,
            history_limit: 100,
            history_bytes: HISTORY_BYTES,
            image_history_bytes: HISTORY_BYTES,
            archive_capture_enabled: false,
            pending_archived_texts: VecDeque::new(),
            last_archived_text: None,
            persistence: None,
            persistence_state: ClipboardPersistenceState::Unavailable,
            loaded_generation: None,
            cleared_before_restore: false,
            unpinned_cleared_before_restore: false,
            deleted_before_restore: HashSet::new(),
            unsaved: false,
        }
    }
}

impl ClipboardService {
    pub fn bind<S: Dispatch<ExtDevice, ()> + Dispatch<WlrDevice, ()> + 'static>(
        &mut self,
        globals: &ClipboardGlobals,
        seat: &WlSeat,
        queue: &QueueHandle<S>,
    ) {
        let ext = globals.ext.as_ref().filter(|p| p.is_alive());
        let wlr = globals.wlr.as_ref().filter(|p| p.is_alive());
        let manager = ext.map(Proxy::id).or_else(|| wlr.map(Proxy::id));
        if self.device.is_some() && self.seat.as_ref() == Some(seat) && self.manager == manager {
            return;
        }
        self.cleanup();
        if seat.is_alive() {
            self.device = ext
                .map(|p| Device::Ext(p.get_data_device(seat, queue, ())))
                .or_else(|| wlr.map(|p| Device::Wlr(p.get_data_device(seat, queue, ()))));
            self.seat = Some(seat.clone());
            self.manager = manager;
        }
    }

    pub fn cleanup(&mut self) {
        self.read = None;
        self.writes.clear();
        self.source = None;
        self.offers.clear();
        self.device = None;
        self.seat = None;
        self.manager = None;
        self.sensitive_selection = None;
        self.backup = None;
        self.orphan = false;
        if self.selection.take().is_some() {
            self.revision += 1;
        }
    }

    pub fn is_available(&self) -> bool {
        self.device.as_ref().is_some_and(|device| match device {
            Device::Ext(p) => p.is_alive(),
            Device::Wlr(p) => p.is_alive(),
        })
    }
    pub fn change_serial(&self) -> u64 {
        self.revision
    }
    pub fn history(&self) -> &VecDeque<ClipboardEntry> {
        &self.history
    }
    pub fn clipboard_text(&self) -> Option<String> {
        if let Some(secret) = &self.sensitive_selection {
            return std::str::from_utf8(&secret.0)
                .ok()
                .filter(|s| !s.contains('\0'))
                .map(str::to_owned);
        }
        self.selection.as_ref().and_then(entry_plain_text)
    }
    pub fn owns_selection(&self) -> bool {
        self.source.is_some()
    }
    pub fn owned_clipboard_text(&self) -> Option<Option<String>> {
        self.source
            .as_ref()
            .map(|(_, entry)| entry_plain_text(entry))
    }
    pub fn history_bytes_used(&self) -> usize {
        self.history.iter().map(|entry| entry.data.len()).sum()
    }
    pub fn trim_idle(&mut self) {
        self.history.shrink_to_fit();
        self.offers.shrink_to_fit();
        self.writes.shrink_to_fit();
        self.pending_archived_texts.shrink_to_fit();
    }
    pub fn has_pending_orphan_adopt(&self) -> bool {
        self.orphan
    }
    pub fn persistence_state(&self) -> ClipboardPersistenceState {
        if self.persistence_state == ClipboardPersistenceState::Ready && !self.has_baseline() {
            return ClipboardPersistenceState::Opening;
        }
        self.persistence_state
    }

    fn has_baseline(&self) -> bool {
        self.persistence
            .as_ref()
            .is_some_and(|store| self.loaded_generation == Some(store.generation()))
    }

    pub fn set_persistence(&mut self, persistence: Box<dyn ClipboardPersistence>) {
        self.persistence = Some(persistence);
        self.loaded_generation = None;
        self.retry_persistence();
    }

    pub fn retry_persistence(&mut self) {
        if !self.retain {
            return;
        }
        if self.has_baseline() {
            self.persistence_state = ClipboardPersistenceState::Ready;
            self.sync_persistence();
            return;
        }
        let Some(store) = &mut self.persistence else {
            return;
        };
        let entries = match store.load() {
            Ok(entries) => entries,
            Err(error) => {
                self.persistence_state = error;
                return;
            }
        };
        let authoritative = self.loaded_generation.is_some() && self.unsaved;
        self.loaded_generation = Some(store.generation());
        self.persistence_state = ClipboardPersistenceState::Ready;
        let live = std::mem::take(&mut self.history);
        let loaded_len = entries.len();
        if !self.cleared_before_restore && !authoritative {
            for entry in entries.into_iter().rev() {
                if (self.unpinned_cleared_before_restore && !entry.pinned)
                    || (!self.deleted_before_restore.is_empty()
                        && self.deleted_before_restore.contains(&entry.fingerprint()))
                {
                    continue;
                }
                self.add_history(entry);
            }
        }
        self.deleted_before_restore.clear();
        self.cleared_before_restore = false;
        self.unpinned_cleared_before_restore = false;
        self.unsaved = authoritative || self.history.len() != loaded_len;
        for entry in live.into_iter().rev() {
            self.add_history(entry);
        }
    }

    pub fn sync_persistence(&mut self) {
        if !self.retain
            || !self.unsaved
            || self.persistence_state != ClipboardPersistenceState::Ready
        {
            return;
        }
        if let Some(store) = &mut self.persistence {
            store.prepare_save();
        }
        if !self.has_baseline() {
            self.retry_persistence();
            if !self.has_baseline() {
                return;
            }
        }
        if let Some(persistence) = &mut self.persistence {
            match persistence.save(&self.history) {
                Ok(()) => self.unsaved = false,
                Err(error) => self.persistence_state = error,
            }
        }
    }

    pub fn set_history_retention(&mut self, retain: bool) {
        if self.retain == retain {
            return;
        }
        self.retain = retain;
        self.revision += 1;
        if retain {
            self.retry_persistence();
        } else {
            let latest = self.history.drain(..).find(|entry| !entry.pinned);
            self.history.extend(latest);
            self.set_archive_capture_enabled(false);
            self.loaded_generation = None;
            self.persistence_state = ClipboardPersistenceState::Unavailable;
            self.unsaved = false;
        }
    }
    pub fn history_retention(&self) -> bool {
        self.retain
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.sensitive_selection = None;
            self.read = None;
            self.orphan = false;
            self.backup = None;
        }
    }
    pub fn set_keep_from_closed_apps(&mut self, keep: bool) {
        self.keep_from_closed_apps = keep;
        if !keep {
            self.backup = None;
        }
    }
    pub fn set_history_limits(&mut self, entries: usize, bytes: usize) {
        self.set_history_limits_split(entries, bytes, bytes);
    }

    pub fn set_history_limits_split(
        &mut self,
        entries: usize,
        total_bytes: usize,
        image_bytes: usize,
    ) {
        self.history_limit = entries;
        self.history_bytes = total_bytes;
        self.image_history_bytes = image_bytes.min(total_bytes);
        let before = self.history.len();
        self.trim_history();
        if self.history.len() != before {
            self.history_changed();
        }
    }

    pub fn set_archive_capture_enabled(&mut self, enabled: bool) {
        self.archive_capture_enabled = enabled && self.retain;
        if !self.archive_capture_enabled {
            self.pending_archived_texts.clear();
            self.last_archived_text = None;
        }
    }

    pub fn drain_archived_texts(&mut self) -> Vec<(SystemTime, String, String)> {
        self.pending_archived_texts.drain(..).collect()
    }

    fn pinned_count(&self) -> usize {
        self.history.partition_point(|entry| entry.pinned)
    }

    pub fn set_entry_pinned(&mut self, index: usize, pinned: bool) -> bool {
        if !self.retain {
            return false;
        }
        if self
            .history
            .get(index)
            .is_some_and(|entry| entry.pinned == pinned)
        {
            return true;
        }
        let Some(mut entry) = self.history.remove(index) else {
            return false;
        };
        entry.pinned = pinned;
        let target = if pinned { 0 } else { self.pinned_count() };
        self.history.insert(target, entry);
        self.trim_history();
        self.history_changed();
        true
    }

    pub fn promote_entry(&mut self, index: usize) -> bool {
        let target = self.pinned_count();
        if index <= target {
            return index < self.history.len();
        }
        let Some(mut entry) = self.history.remove(index) else {
            return false;
        };
        entry.captured_at = SystemTime::now();
        self.history.insert(target, entry);
        self.history_changed();
        true
    }

    pub fn remove_history_entry(&mut self, index: usize) -> bool {
        if let Some(entry) = self.history.remove(index) {
            if self.retain && !self.has_baseline() {
                self.deleted_before_restore.insert(entry.fingerprint());
            }
            self.history_changed();
            true
        } else {
            false
        }
    }
    pub fn clear_unpinned_history(&mut self) {
        self.unpinned_cleared_before_restore |= self.retain && !self.has_baseline();
        self.history.retain(|entry| entry.pinned);
        self.history_changed();
    }
    pub fn clear_history(&mut self) {
        self.cleared_before_restore |= self.retain && !self.has_baseline();
        self.history.clear();
        self.history_changed();
    }

    pub fn copy_text<S: Dispatch<ExtSource, ()> + Dispatch<WlrSource, ()> + 'static>(
        &mut self,
        globals: &ClipboardGlobals,
        text: String,
        queue: &QueueHandle<S>,
    ) -> bool {
        self.copy_entry(globals, make_entry(TEXT[0], text.into_bytes()), queue)
    }

    pub fn copy_image_png<S: Dispatch<ExtSource, ()> + Dispatch<WlrSource, ()> + 'static>(
        &mut self,
        globals: &ClipboardGlobals,
        png: Vec<u8>,
        queue: &QueueHandle<S>,
    ) -> bool {
        self.copy_entry(globals, make_entry("image/png", png), queue)
    }

    pub fn copy_entry<S: Dispatch<ExtSource, ()> + Dispatch<WlrSource, ()> + 'static>(
        &mut self,
        globals: &ClipboardGlobals,
        entry: ClipboardEntry,
        queue: &QueueHandle<S>,
    ) -> bool {
        self.copy_entry_internal(globals, entry, queue, true)
    }

    fn copy_entry_internal<S: Dispatch<ExtSource, ()> + Dispatch<WlrSource, ()> + 'static>(
        &mut self,
        globals: &ClipboardGlobals,
        entry: ClipboardEntry,
        queue: &QueueHandle<S>,
        record_archive: bool,
    ) -> bool {
        if !valid_selection(
            &entry.mime_type,
            &entry.data,
            !record_archive && self.keep_from_closed_apps,
        ) || !self.is_available()
        {
            return false;
        }
        let entry = make_entry(&entry.mime_type, entry.data);
        let source = match self.device.as_ref() {
            Some(Device::Ext(device)) => {
                let Some(manager) = globals.ext.as_ref().filter(|p| p.is_alive()) else {
                    return false;
                };
                let source = manager.create_data_source(queue, ());
                if !source.is_alive() {
                    return false;
                }
                for mime in &entry.mime_types {
                    source.offer(mime.clone());
                }
                device.set_selection(Some(&source));
                Source::Ext(source)
            }
            Some(Device::Wlr(device)) => {
                let Some(manager) = globals.wlr.as_ref().filter(|p| p.is_alive()) else {
                    return false;
                };
                let source = manager.create_data_source(queue, ());
                if !source.is_alive() {
                    return false;
                }
                for mime in &entry.mime_types {
                    source.offer(mime.clone());
                }
                device.set_selection(Some(&source));
                Source::Wlr(source)
            }
            None => return false,
        };
        self.read = None;
        self.orphan = false;
        self.backup = None;
        self.sensitive_selection = None;
        self.source = Some((source, entry.clone()));
        self.selection = Some(entry.clone());
        if !self.paused {
            if record_archive {
                self.record_text_for_archive(&entry);
            }
            self.add_history(entry);
        }
        self.revision += 1;
        true
    }

    pub fn adopt_orphan<S: Dispatch<ExtSource, ()> + Dispatch<WlrSource, ()> + 'static>(
        &mut self,
        globals: &ClipboardGlobals,
        queue: &QueueHandle<S>,
    ) -> bool {
        if !std::mem::take(&mut self.orphan) || !self.keep_from_closed_apps {
            return false;
        }
        self.backup
            .take()
            .is_some_and(|entry| self.copy_entry_internal(globals, entry, queue, false))
    }

    fn transfer(&mut self, fd: File) -> Transfer {
        self.next_transfer = self.next_transfer.wrapping_add(1);
        Transfer {
            id: self.next_transfer,
            fd,
            deadline: Instant::now() + MAX_TRANSFER_TIME,
        }
    }

    fn announce(&mut self, offer: Offer) {
        self.offers.insert(
            offer.id(),
            Offered {
                offer,
                mimes: Vec::new(),
                sensitive: false,
            },
        );
    }

    fn drop_offer(&mut self, id: &ObjectId) -> bool {
        self.offers.remove(id).is_some()
    }

    fn offer_mime(&mut self, offer: &ObjectId, mime: String) {
        if let Some(state) = self.offers.get_mut(offer) {
            if SENSITIVE_MIMES
                .iter()
                .any(|hint| hint.eq_ignore_ascii_case(&mime))
            {
                state.sensitive = true;
            }
            if state.mimes.len() < 128 && mime.len() <= 256 && !state.mimes.contains(&mime) {
                state.mimes.push(mime);
            }
        }
    }

    fn select(&mut self, id: Option<ObjectId>) -> bool {
        self.read = None;
        self.sensitive_selection = None;
        if self.selection.take().is_some() {
            self.revision += 1;
        }
        if self.paused {
            let claimed = id.is_some_and(|id| self.offers.remove(&id).is_some());
            self.orphan = false;
            self.backup = None;
            return claimed;
        }
        let Some(id) = id else {
            self.orphan = self.keep_from_closed_apps && self.backup.is_some();
            return false;
        };
        self.orphan = false;
        self.backup = None;
        let Some(Offered {
            offer,
            mimes,
            sensitive,
        }) = self.offers.remove(&id)
        else {
            return false;
        };
        let Some(mime) = receive_mime(&mimes, sensitive) else {
            return true;
        };
        let Ok((read, write)) = receive_pipe() else {
            return true;
        };
        offer.receive(mime.to_owned(), write.as_fd());
        self.read = Some(Incoming {
            transfer: self.transfer(read),
            _offer: offer,
            mime: mime.to_owned(),
            data: SecretText(Vec::with_capacity(if sensitive {
                MAX_CLIPBOARD_TEXT_BYTES
            } else {
                0
            })),
            sensitive,
        });
        true
    }

    fn queue_send(&mut self, id: ObjectId, mime: &str, fd: OwnedFd) {
        if self.writes.len() >= MAX_WRITES {
            return;
        }
        if let Some((_, entry)) = self.source.as_ref().filter(|(source, entry)| {
            source.id() == id
                && entry.mime_types.iter().any(|offered| offered == mime)
                && nonblocking(fd.as_fd()).is_ok()
        }) {
            let data = Arc::clone(&entry.data);
            let transfer = self.transfer(File::from(fd));
            self.writes.push(Outgoing {
                transfer,
                source: id,
                data,
                offset: 0,
            });
        }
    }

    fn cancel_source(&mut self, id: &ObjectId) {
        if self
            .source
            .as_ref()
            .is_some_and(|(source, _)| source.id() == *id)
        {
            self.source = None;
        }
        self.writes.retain(|item| item.source != *id);
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.read
            .iter()
            .map(|item| item.transfer.deadline)
            .chain(self.writes.iter().map(|item| item.transfer.deadline))
            .min()
    }

    pub(crate) fn expire(&mut self, now: Instant) {
        if self
            .read
            .as_ref()
            .is_some_and(|item| now >= item.transfer.deadline)
        {
            self.read = None;
        }
        self.writes.retain(|item| now < item.transfer.deadline);
    }

    pub(crate) fn poll_fds(&self) -> impl Iterator<Item = (u64, libc::pollfd)> + '_ {
        let poll = |transfer: &Transfer, events| {
            (
                transfer.id,
                libc::pollfd {
                    fd: transfer.fd.as_raw_fd(),
                    events,
                    revents: 0,
                },
            )
        };
        self.read
            .iter()
            .map(move |item| poll(&item.transfer, libc::POLLIN))
            .chain(
                self.writes
                    .iter()
                    .map(move |item| poll(&item.transfer, libc::POLLOUT)),
            )
    }

    pub(crate) fn dispatch_fd(&mut self, id: u64, events: i16) {
        if events == 0 {
            return;
        }
        if self
            .read
            .as_ref()
            .is_some_and(|item| item.transfer.id == id)
        {
            let Some(mut item) = self.read.take() else {
                return;
            };
            if events & (libc::POLLERR | libc::POLLNVAL) != 0 {
                return;
            }
            let mut buffer = [0; 16384];
            let mut budget = IO_BUDGET;
            let backup = self.keep_from_closed_apps && !item.sensitive;
            while budget > 0 {
                match item.transfer.fd.read(&mut buffer) {
                    Ok(0) => {
                        self.finish_selection(&item.mime, item.data, item.sensitive);
                        return;
                    }
                    Ok(count) => {
                        if item.data.0.len() + count > selection_limit(&item.mime, backup) {
                            scrub(&mut buffer[..count]);
                            return;
                        }
                        item.data.0.extend_from_slice(&buffer[..count]);
                        if item.sensitive {
                            scrub(&mut buffer[..count]);
                        }
                        budget -= count.min(budget);
                    }
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            || error.kind() == io::ErrorKind::Interrupted =>
                    {
                        break
                    }
                    Err(_) => return,
                }
            }
            self.read = Some(item);
        } else if let Some(index) = self.writes.iter().position(|item| item.transfer.id == id) {
            let item = &mut self.writes[index];
            if events & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                self.writes.swap_remove(index);
                return;
            }
            let end = (item.offset + IO_BUDGET).min(item.data.len());
            match item.transfer.fd.write(&item.data[item.offset..end]) {
                Ok(count) if count > 0 && item.offset + count < item.data.len() => {
                    item.offset += count
                }
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        || error.kind() == io::ErrorKind::Interrupted => {}
                _ => {
                    self.writes.swap_remove(index);
                }
            }
        }
    }

    fn finish_selection(&mut self, mime: &str, mut data: SecretText, sensitive: bool) {
        let backup = self.keep_from_closed_apps && !sensitive;
        if !valid_selection(mime, &data.0, backup) || (sensitive && !TEXT.contains(&mime)) {
            return;
        }
        self.selection = None;
        self.sensitive_selection = None;
        self.backup = None;
        if sensitive {
            self.sensitive_selection = Some(data);
        } else {
            let entry = make_entry(mime, std::mem::take(&mut data.0));
            self.backup = backup.then(|| entry.clone());
            if entry.valid_for_history() {
                self.record_text_for_archive(&entry);
                self.add_history(entry.clone());
            }
            self.selection = Some(entry);
        }
        self.revision += 1;
    }

    fn record_text_for_archive(&mut self, entry: &ClipboardEntry) {
        if !self.archive_capture_enabled {
            return;
        }
        let Some(text) = entry_plain_text(entry) else {
            return;
        };
        if self.last_archived_text.as_deref() == Some(text.as_str()) {
            return;
        }
        self.last_archived_text = Some(text.clone());
        while self.pending_archived_texts.len() >= MAX_ARCHIVE_QUEUE {
            self.pending_archived_texts.pop_front();
        }
        self.pending_archived_texts
            .push_back((entry.captured_at, entry.mime_type.clone(), text));
    }

    fn add_history(&mut self, mut entry: ClipboardEntry) {
        if !valid_payload(&entry.mime_type, &entry.data) {
            return;
        }
        if !self.retain {
            self.history.clear();
            entry.pinned = false;
            self.history.push_front(entry);
            self.revision += 1;
            return;
        }
        if !entry.pinned
            && (entry.data.len() > self.history_bytes
                || (entry.is_image() && entry.data.len() > self.image_history_bytes))
        {
            return;
        }
        if let Some(index) = self
            .history
            .iter()
            .position(|item| item.mime_type == entry.mime_type && item.data == entry.data)
        {
            if self.history[index].pinned {
                return;
            }
            self.history.remove(index);
        }
        let target = if entry.pinned { 0 } else { self.pinned_count() };
        self.history.insert(target, entry);
        self.trim_history();
        self.history_changed();
    }

    fn trim_history(&mut self) {
        let mut bytes = 0;
        let mut image_bytes = 0;
        let mut unpinned = 0usize;
        for entry in self.history.iter().filter(|entry| !entry.pinned) {
            unpinned += 1;
            bytes += entry.data.len();
            if entry.is_image() {
                image_bytes += entry.data.len();
            }
        }
        while image_bytes > self.image_history_bytes {
            let Some(index) = self
                .history
                .iter()
                .rposition(|entry| !entry.pinned && entry.is_image())
            else {
                break;
            };
            if let Some(entry) = self.history.remove(index) {
                bytes -= entry.data.len();
                image_bytes -= entry.data.len();
                unpinned -= 1;
            }
        }
        while bytes > self.history_bytes {
            let index = self
                .history
                .iter()
                .rposition(|entry| !entry.pinned && entry.is_image())
                .or_else(|| self.history.iter().rposition(|entry| !entry.pinned));
            let Some(index) = index else {
                break;
            };
            if let Some(entry) = self.history.remove(index) {
                bytes -= entry.data.len();
                unpinned -= 1;
            }
        }
        while unpinned > self.history_limit {
            let Some(index) = self.history.iter().rposition(|entry| !entry.pinned) else {
                break;
            };
            if self.history.remove(index).is_some() {
                unpinned -= 1;
            }
        }
    }

    fn history_changed(&mut self) {
        self.revision += 1;
        self.unsaved = self.retain;
    }
}

fn entry_plain_text(entry: &ClipboardEntry) -> Option<String> {
    if !TEXT.contains(&entry.mime_type.as_str()) || entry.data.contains(&0) {
        return None;
    }
    std::str::from_utf8(&entry.data).ok().map(str::to_owned)
}

fn make_entry(mime: &str, data: impl Into<Arc<[u8]>>) -> ClipboardEntry {
    ClipboardEntry {
        mime_type: mime.to_owned(),
        mime_types: if TEXT.contains(&mime) {
            TEXT.iter().map(|mime| (*mime).to_owned()).collect()
        } else {
            vec![mime.to_owned()]
        },
        data: data.into(),
        captured_at: SystemTime::now(),
        pinned: false,
    }
}

fn limit(mime: &str) -> usize {
    if mime.starts_with("image/") {
        MAX_DESERIALIZE_BYTES
    } else {
        MAX_CLIPBOARD_TEXT_BYTES
    }
}

fn valid_payload(mime: &str, data: &[u8]) -> bool {
    valid_selection(mime, data, false)
}

fn selection_limit(mime: &str, backup: bool) -> usize {
    if backup {
        MAX_BACKUP_BYTES
    } else {
        limit(mime)
    }
}

fn valid_selection(mime: &str, data: &[u8], backup: bool) -> bool {
    data.len() <= selection_limit(mime, backup)
        && (TEXT.contains(&mime) || IMAGE.contains(&mime))
        && match mime {
            "image/png" => data.ends_with(b"\x00\x00\x00\x00IEND\xaeB\x60\x82"),
            "image/jpeg" => data.ends_with(b"\xff\xd9"),
            _ => !data.is_empty(),
        }
}

fn nonblocking(fd: BorrowedFd<'_>) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0
        || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn receive_pipe() -> io::Result<(File, OwnedFd)> {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    nonblocking(read.as_fd())?;
    Ok((File::from(read), write))
}

macro_rules! dispatch_data_control {
    ($device:ty, $device_mod:ident, $offer:ty, $offer_mod:ident, $source:ty, $source_mod:ident, $variant:ident) => {
        impl<S: AsMut<Self> + Dispatch<$device, ()> + Dispatch<$offer, ()> + 'static> Dispatch<$device, (), S> for ClipboardService {
            fn event(state: &mut S, device: &$device, event: $device_mod::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {
                let state = state.as_mut();
                let current = state.device.as_ref().is_some_and(|active| active.id() == device.id());
                match event {
                    $device_mod::Event::DataOffer { id } if current => state.announce(Offer::$variant(id)),
                    $device_mod::Event::DataOffer { id } => id.destroy(),
                    $device_mod::Event::Selection { id: Some(id) } if current => {
                        if !state.select(Some(id.id())) && id.is_alive() {
                            id.destroy();
                        }
                    }
                    $device_mod::Event::Selection { id: None } if current => {
                        let _ = state.select(None);
                    }
                    $device_mod::Event::Selection { id: Some(id) } => {
                        if !state.drop_offer(&id.id()) && id.is_alive() {
                            id.destroy();
                        }
                    }
                    $device_mod::Event::PrimarySelection { id: Some(id) } => {
                        if !state.drop_offer(&id.id()) && id.is_alive() {
                            id.destroy();
                        }
                    }
                    $device_mod::Event::Finished if current => state.cleanup(),
                    _ => {}
                }
            }
            wayland_client::event_created_child!(S, $device, [$device_mod::EVT_DATA_OFFER_OPCODE => ($offer, ())]);
        }
        impl<S: AsMut<Self> + Dispatch<$offer, ()>> Dispatch<$offer, (), S> for ClipboardService {
            fn event(state: &mut S, offer: &$offer, event: $offer_mod::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {
                if let $offer_mod::Event::Offer { mime_type } = event { state.as_mut().offer_mime(&offer.id(), mime_type); }
            }
        }
        impl<S: AsMut<Self> + Dispatch<$source, ()>> Dispatch<$source, (), S> for ClipboardService {
            fn event(state: &mut S, source: &$source, event: $source_mod::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {
                match event {
                    $source_mod::Event::Send { mime_type, fd } => state.as_mut().queue_send(source.id(), &mime_type, fd),
                    $source_mod::Event::Cancelled => state.as_mut().cancel_source(&source.id()),
                    _ => {}
                }
            }
        }
    };
}

dispatch_data_control!(ExtDevice, ext_device, ExtOffer, ext_offer, ExtSource, ext_source, Ext);
dispatch_data_control!(WlrDevice, wlr_device, WlrOffer, wlr_offer, WlrSource, wlr_source, Wlr);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_app_backup_and_sensitive_text_are_never_archived() {
        let mut svc = ClipboardService::default();
        svc.set_keep_from_closed_apps(true);
        svc.set_archive_capture_enabled(true);
        assert_eq!(selection_limit(TEXT[0], true), 200 * 1024 * 1024);
        for mime in [TEXT[0], "image/webp"] {
            let data = SecretText(vec![1; limit(mime) + 1]);
            svc.finish_selection(mime, data, false);
            assert!(svc.backup.as_ref().is_some_and(|e| !e.valid_for_history()));
            svc.select(None);
            assert!(svc.has_pending_orphan_adopt());
        }
        assert_eq!(receive_mime(&["image/png".into()], true), None);
        svc.finish_selection(TEXT[0], SecretText(b"secret".to_vec()), true);
        assert!(svc.selection.is_none() && svc.backup.is_none());
        assert_eq!(svc.clipboard_text().as_deref(), Some("secret"));
        svc.select(None);
        assert!(svc.sensitive_selection.is_none());
        assert!(svc.history().is_empty() && svc.drain_archived_texts().is_empty());
        let mut bytes = *b"password";
        scrub(&mut bytes);
        assert_eq!(bytes, [0; 8]);
    }

    #[test]
    fn history_deduplicates_and_preserves_pins_when_trimming() {
        let mut service = ClipboardService::default();
        service.set_history_limits(2, 2);
        service.add_history(make_entry(TEXT[0], b"a".to_vec()));
        assert!(service.set_entry_pinned(0, true));
        service.add_history(make_entry(TEXT[0], b"b".to_vec()));
        service.add_history(make_entry(TEXT[0], b"c".to_vec()));
        assert_eq!(service.history()[0].data.as_ref(), b"a");
        service.add_history(make_entry(TEXT[0], b"a".to_vec()));
        assert!(service.history()[0].pinned);
        assert_eq!(service.history().len(), 3);
    }

    #[test]
    fn truncated_image_is_discarded() {
        assert!(!valid_payload("image/png", b"IEND"));
        assert!(valid_payload("image/jpeg", b"\xff\xd8\xff\xd9"));
    }

    #[test]
    fn clipboard_text_returns_none_for_png_selection_and_base64_roundtrips_legacy() {
        let mut service = ClipboardService::default();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[1, 2, 3, 4]);
        png.extend_from_slice(b"\x00\x00\x00\x00IEND\xaeB\x60\x82");
        let png_entry = make_entry("image/png", png.clone());
        assert_eq!(entry_plain_text(&png_entry), None);
        assert_eq!(service.owned_clipboard_text(), None);
        assert!(!service.owns_selection());
        service.selection = Some(png_entry);
        assert_eq!(service.clipboard_text(), None);

        let text_entry = make_entry(TEXT[0], b"hello".to_vec());
        assert_eq!(entry_plain_text(&text_entry).as_deref(), Some("hello"));
        let nul_entry = make_entry(TEXT[0], b"hel\0lo".to_vec());
        assert_eq!(entry_plain_text(&nul_entry), None);
        service.selection = Some(text_entry);
        assert_eq!(service.clipboard_text().as_deref(), Some("hello"));

        let entry = make_entry("image/png", png.clone());
        let encoded = serde_json::to_string(&entry).expect("serialize base64 entry");
        assert!(encoded.contains("\"data\":\""));
        let decoded: ClipboardEntry =
            serde_json::from_str(&encoded).expect("deserialize base64 entry");
        assert_eq!(decoded.data.as_ref(), png.as_slice());

        let legacy_json = serde_json::json!({
            "mime_type": "image/png",
            "mime_types": ["image/png"],
            "data": png,
            "captured_at": entry.captured_at,
            "pinned": false,
        });
        let legacy: ClipboardEntry =
            serde_json::from_value(legacy_json).expect("deserialize legacy byte array");
        assert_eq!(legacy.data.as_ref(), decoded.data.as_ref());
    }

    #[test]
    fn clipboard_history_stays_bounded_over_1000_png_churn_cycles() {
        let mut service = ClipboardService::default();
        let cap = 4 * 1024 * 1024;
        service.set_history_limits(100, cap);
        let trailer = b"\x00\x00\x00\x00IEND\xaeB\x60\x82";
        for idx in 0u32..1100 {
            let mut png = vec![0x42u8; 96 * 1024];
            png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            png[8..12].copy_from_slice(&idx.to_le_bytes());
            let end = png.len() - trailer.len();
            png[end..].copy_from_slice(trailer);
            let entry = make_entry("image/png", png);
            service.selection = Some(entry.clone());
            service.add_history(entry);
        }
        service.trim_idle();
        assert!(service.history().len() <= 100);
        assert!(service.history_bytes_used() <= cap);
        assert!(service.history().capacity() <= service.history().len().saturating_add(16));
        assert_eq!(service.clipboard_text(), None);

        let serialized = serde_json::to_vec(service.history()).expect("serialize history");
        assert!(
            serialized.len() < 6 * 1024 * 1024,
            "base64 serialization should stay compact, got {} bytes",
            serialized.len()
        );
    }

    #[test]
    fn offer_queue_evicts_oldest_unclaimed_offer_instead_of_dropping_newest() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wayland_client::protocol::wl_registry::WlRegistry;
        struct DummyState;
        wayland_client::delegate_noop!(DummyState: ignore WlRegistry);
        struct Tracked {
            id: usize,
            drops: Arc<AtomicUsize>,
        }
        impl Drop for Tracked {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::Relaxed);
            }
        }
        let (_a, b) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let conn = Connection::from_socket(b).expect("wayland conn");
        let queue = conn.new_event_queue::<DummyState>();
        let qh = queue.handle();
        let drops = Arc::new(AtomicUsize::new(0));
        let mut offers: OfferQueue<Tracked> = OfferQueue::default();
        let mut ids = Vec::new();
        for idx in 0..(MAX_OFFERS + 4) {
            let proxy = conn.display().get_registry(&qh, ());
            let oid = proxy.id();
            ids.push(oid.clone());
            offers.insert(
                oid,
                Tracked {
                    id: idx,
                    drops: Arc::clone(&drops),
                },
            );
        }
        assert_eq!(drops.load(Ordering::Relaxed), 4);
        assert!(offers.remove(&ids[0]).is_none());
        assert!(offers.remove(&ids[3]).is_none());
        let newest = offers
            .remove(&ids[MAX_OFFERS + 3])
            .expect("newest retained");
        assert_eq!(newest.id, MAX_OFFERS + 3);
    }

    #[test]
    fn wire_eviction_destroys_oldest_offers_and_selects_newest_without_double_destroy() {
        use crate::{
            core_wl::wayland_connection::{ConnectionPurpose, WaylandConnection},
            shell_wl::{state::ShellWayland, wayland_protocol_policy::CompositorKind},
        };
        use std::os::unix::net::UnixStream;
        fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_ne_bytes)
        }
        fn read_req(peer: &mut UnixStream) -> Option<(u32, u16, Vec<u8>)> {
            let mut header = [0; 8];
            match peer.read_exact(&mut header) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return None,
                Err(e) => panic!("unexpected wire read error: {e}"),
            }
            let mut h = words(&header);
            let sender = h.next().expect("sender");
            let size_op = h.next().expect("size_op");
            let mut body = vec![0; (size_op >> 16) as usize - 8];
            peer.read_exact(&mut body).expect("body");
            Some((sender, size_op as u16, body))
        }
        fn send_event(peer: &mut UnixStream, obj: u32, op: u16, args: &[u8]) {
            peer.write_all(&obj.to_ne_bytes()).expect("obj");
            let hdr = ((args.len() as u32 + 8) << 16) | u32::from(op);
            peer.write_all(&hdr.to_ne_bytes()).expect("hdr");
            peer.write_all(args).expect("args");
        }
        fn push_str(buf: &mut Vec<u8>, s: &str) {
            let len = s.len() + 1;
            buf.extend_from_slice(&(len as u32).to_ne_bytes());
            buf.extend_from_slice(s.as_bytes());
            buf.push(0);
            while !buf.len().is_multiple_of(4) {
                buf.push(0);
            }
        }
        fn announce(peer: &mut UnixStream, reg: u32, name: u32, iface: &str, ver: u32) {
            let mut data = name.to_ne_bytes().to_vec();
            push_str(&mut data, iface);
            data.extend_from_slice(&ver.to_ne_bytes());
            send_event(peer, reg, 0, &data);
        }

        let (client, mut peer) = UnixStream::pair().expect("socket pair");
        peer.set_read_timeout(Some(Duration::from_millis(200)))
            .expect("timeout");
        let conn = Connection::from_socket(client).expect("wayland conn");
        let mut core = WaylandConnection::from_connection(conn.clone(), ConnectionPurpose::Primary);
        let mut shell = ShellWayland::new(&core, CompositorKind::Hyprland).expect("shell");
        conn.flush().expect("flush");
        let (_, _, body) = read_req(&mut peer).expect("get_registry");
        let reg = words(&body).next().expect("reg id");
        announce(&mut peer, reg, 1, "wl_seat", 7);
        announce(&mut peer, reg, 2, "ext_data_control_manager_v1", 1);
        conn.prepare_read().expect("prep").read().expect("read");
        core.dispatch_pending().expect("core dispatch");
        shell.synchronize(&mut core);
        conn.flush().expect("flush binds");
        peer.set_nonblocking(true).expect("nonblocking");
        let mut reqs = Vec::new();
        while let Some(r) = read_req(&mut peer) {
            reqs.push(r);
        }
        let device_id = reqs
            .iter()
            .find(|(_, op, body)| *op == 1 && body.len() == 8)
            .map(|(_, _, body)| words(body).next().expect("device id"))
            .expect("get_data_device");

        let base_offer = 0xff00_0000u32;
        for idx in 0..(MAX_OFFERS as u32 + 3) {
            let oid = base_offer + idx;
            send_event(&mut peer, device_id, 0, &oid.to_ne_bytes());
            let mut mime = Vec::new();
            push_str(&mut mime, "text/plain;charset=utf-8");
            send_event(&mut peer, oid, 0, &mime);
        }
        let evicted_id = base_offer;
        let primary_id = base_offer + MAX_OFFERS as u32 + 1;
        let newest_id = base_offer + MAX_OFFERS as u32 + 2;
        send_event(&mut peer, device_id, 3, &primary_id.to_ne_bytes());
        send_event(&mut peer, device_id, 1, &evicted_id.to_ne_bytes());
        send_event(&mut peer, device_id, 1, &newest_id.to_ne_bytes());

        conn.prepare_read().expect("prep").read().expect("read");
        shell.dispatch_pending().expect("shell dispatch");
        conn.flush().expect("flush responses");

        let mut wire_reqs = Vec::new();
        while let Some(r) = read_req(&mut peer) {
            wire_reqs.push(r);
        }
        let evicted_destroys = wire_reqs
            .iter()
            .filter(|(sender, op, _)| *sender == evicted_id && *op == 1)
            .count();
        assert_eq!(evicted_destroys, 1);
        let primary_destroys = wire_reqs
            .iter()
            .filter(|(sender, op, _)| *sender == primary_id && *op == 1)
            .count();
        assert_eq!(primary_destroys, 1);
        assert!(wire_reqs
            .iter()
            .any(|(sender, op, _)| *sender == newest_id && *op == 0));
    }

    #[test]
    fn sensitive_hint_survives_mime_flood_and_select_none_avoids_spurious_orphan() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut service = ClipboardService::default();
        assert!(!service.select(None));
        assert!(!service.has_pending_orphan_adopt());

        service.backup = Some(make_entry(TEXT[0], b"cached".to_vec()));
        service.set_keep_from_closed_apps(false);
        assert!(!service.select(None));
        assert!(!service.has_pending_orphan_adopt());

        let huge_b64 = "AAAA".repeat((MAX_DESERIALIZE_BYTES / 3) + 2);
        assert!(decode_base64(&huge_b64).is_err());

        struct MockStore {
            entries: Vec<ClipboardEntry>,
            saves: Arc<AtomicUsize>,
        }
        impl ClipboardPersistence for MockStore {
            fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
                Ok(self.entries.clone())
            }
            fn save(
                &mut self,
                _entries: &VecDeque<ClipboardEntry>,
            ) -> Result<(), ClipboardPersistenceState> {
                self.saves.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }

        let saves = Arc::new(AtomicUsize::new(0));
        let mut clean = ClipboardService::default();
        clean.set_persistence(Box::new(MockStore {
            entries: vec![make_entry(TEXT[0], b"persisted".to_vec())],
            saves: Arc::clone(&saves),
        }));
        clean.sync_persistence();
        assert_eq!(saves.load(Ordering::Relaxed), 0);
        assert_eq!(clean.history().len(), 1);
        assert_eq!(clean.history()[0].data.as_ref(), b"persisted");

        let mut with_live = ClipboardService::default();
        with_live.add_history(make_entry(TEXT[0], b"fresh-live".to_vec()));
        with_live.set_persistence(Box::new(MockStore {
            entries: vec![make_entry(TEXT[0], b"older-disk".to_vec())],
            saves: Arc::clone(&saves),
        }));
        assert_eq!(with_live.history().len(), 2);
        assert_eq!(with_live.history()[0].data.as_ref(), b"fresh-live");
        assert_eq!(with_live.history()[1].data.as_ref(), b"older-disk");
        with_live.sync_persistence();
        assert_eq!(saves.load(Ordering::Relaxed), 1);

        let (_a2, mut peer) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let conn2 = Connection::from_socket(_a2).expect("wayland conn2");
        let mut core = crate::core_wl::wayland_connection::WaylandConnection::from_connection(
            conn2.clone(),
            crate::core_wl::wayland_connection::ConnectionPurpose::Primary,
        );
        let mut shell = crate::shell_wl::state::ShellWayland::new(
            &core,
            crate::shell_wl::wayland_protocol_policy::CompositorKind::Hyprland,
        )
        .expect("shell");
        conn2.flush().expect("flush");
        let mut hdr = [0u8; 8];
        peer.read_exact(&mut hdr).expect("hdr");
        let size = u32::from_ne_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) >> 16;
        let mut body = vec![0u8; size as usize - 8];
        peer.read_exact(&mut body).expect("body");
        let reg = u32::from_ne_bytes([body[0], body[1], body[2], body[3]]);
        let send_ev =
            |peer: &mut std::os::unix::net::UnixStream, obj: u32, op: u16, args: &[u8]| {
                peer.write_all(&obj.to_ne_bytes()).expect("obj");
                let h = ((args.len() as u32 + 8) << 16) | u32::from(op);
                peer.write_all(&h.to_ne_bytes()).expect("hdr");
                peer.write_all(args).expect("args");
            };
        let push_s = |buf: &mut Vec<u8>, s: &str| {
            let len = s.len() + 1;
            buf.extend_from_slice(&(len as u32).to_ne_bytes());
            buf.extend_from_slice(s.as_bytes());
            buf.push(0);
            while !buf.len().is_multiple_of(4) {
                buf.push(0);
            }
        };
        for (name, iface, ver) in [
            (1u32, "wl_seat", 7u32),
            (2u32, "ext_data_control_manager_v1", 1u32),
        ] {
            let mut d = name.to_ne_bytes().to_vec();
            push_s(&mut d, iface);
            d.extend_from_slice(&ver.to_ne_bytes());
            send_ev(&mut peer, reg, 0, &d);
        }
        conn2.prepare_read().expect("prep").read().expect("read");
        core.dispatch_pending().expect("core");
        shell.synchronize(&mut core);
        conn2.flush().expect("flush");
        peer.set_nonblocking(true).expect("nb");
        let mut device_id = 0u32;
        while peer.read_exact(&mut hdr).is_ok() {
            let sz_op = u32::from_ne_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
            let op = sz_op as u16;
            let sz = (sz_op >> 16) as usize;
            let mut b = vec![0u8; sz - 8];
            peer.read_exact(&mut b).expect("req body");
            if op == 1 && b.len() == 8 {
                device_id = u32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
            }
        }
        assert_ne!(device_id, 0);
        let offer_id = 0xff00_0000u32;
        send_ev(&mut peer, device_id, 0, &offer_id.to_ne_bytes());
        let mut m = Vec::new();
        push_s(&mut m, "text/plain;charset=utf-8");
        send_ev(&mut peer, offer_id, 0, &m);
        for idx in 0..140 {
            let mut flood = Vec::new();
            push_s(&mut flood, &format!("application/x-dummy-{idx}"));
            send_ev(&mut peer, offer_id, 0, &flood);
            conn2
                .prepare_read()
                .expect("prep")
                .read()
                .expect("read MIME");
        }
        let mut secret_mime = Vec::new();
        push_s(&mut secret_mime, "x-kde-passwordManagerHint");
        send_ev(&mut peer, offer_id, 0, &secret_mime);
        send_ev(&mut peer, device_id, 1, &offer_id.to_ne_bytes());
        conn2.prepare_read().expect("prep").read().expect("read");
        shell.dispatch_pending().expect("dispatch");
        assert!(shell
            .state
            .clipboard
            .read
            .as_ref()
            .is_some_and(|r| r.sensitive));
    }

    #[derive(Default)]
    struct StoreState {
        disk: Vec<ClipboardEntry>,
        generation: u64,
        loads: usize,
        writes: usize,
        locked: bool,
        fail_write: bool,
    }

    #[derive(Clone, Default)]
    struct TestStore(std::rc::Rc<std::cell::RefCell<StoreState>>);

    impl ClipboardPersistence for TestStore {
        fn generation(&self) -> u64 {
            self.0.borrow().generation
        }
        fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
            let mut state = self.0.borrow_mut();
            state.loads += 1;
            if state.locked {
                return Err(ClipboardPersistenceState::DeniedOrLocked);
            }
            Ok(state.disk.clone())
        }
        fn save(
            &mut self,
            entries: &VecDeque<ClipboardEntry>,
        ) -> Result<(), ClipboardPersistenceState> {
            let mut state = self.0.borrow_mut();
            state.writes += 1;
            if state.fail_write {
                return Err(ClipboardPersistenceState::BackendError);
            }
            state.disk = entries.iter().cloned().collect();
            Ok(())
        }
    }

    fn text(value: &str) -> ClipboardEntry {
        make_entry(TEXT[0], value.as_bytes())
    }

    #[test]
    fn disabled_retention_keeps_only_current_unpinned_copy_and_never_loads_saves_or_archives() {
        let store = TestStore::default();
        store.0.borrow_mut().disk = vec![text("disk")];
        let mut service = ClipboardService::default();
        service.add_history(text("old"));
        service.add_history(text("new"));
        service.add_history(text("pinned"));
        service.set_entry_pinned(0, true);
        service.set_archive_capture_enabled(true);
        service.record_text_for_archive(&text("pending"));
        service.set_history_retention(false);
        assert_eq!(service.history.len(), 1);
        assert_eq!(&*service.history[0].data, b"new");
        service.set_persistence(Box::new(store.clone()));
        service.set_archive_capture_enabled(true);
        service.record_text_for_archive(&text("private"));
        service.add_history(text("private"));
        assert!(!service.set_entry_pinned(0, true));
        service.retry_persistence();
        service.sync_persistence();
        assert!(service.drain_archived_texts().is_empty());
        assert_eq!(service.history.len(), 1);
        assert_eq!(store.0.borrow().loads, 0);
        assert_eq!(store.0.borrow().writes, 0);
        service.set_history_retention(true);
        assert_eq!(store.0.borrow().loads, 1);
        assert_eq!(&*service.history[1].data, b"disk");
    }

    #[test]
    fn failed_save_retries_authoritative_deletion_or_empty_snapshot() {
        for clear in [false, true] {
            let store = TestStore::default();
            store.0.borrow_mut().disk = vec![text("A"), text("B")];
            let mut service = ClipboardService::default();
            service.set_persistence(Box::new(store.clone()));
            store.0.borrow_mut().fail_write = true;
            service.set_entry_pinned(0, true);
            service.sync_persistence();
            assert_eq!(
                service.persistence_state(),
                ClipboardPersistenceState::BackendError
            );
            if clear {
                service.clear_history();
            } else {
                assert!(service.remove_history_entry(0));
            }
            store.0.borrow_mut().fail_write = false;
            service.retry_persistence();
            assert_eq!(store.0.borrow().loads, 1);
            assert_eq!(store.0.borrow().disk.len(), usize::from(!clear));
            if !clear {
                assert_eq!(&*store.0.borrow().disk[0].data, b"B");
            }
            store.0.borrow_mut().generation += 1;
            store.0.borrow_mut().locked = true;
            service.add_history(text("C"));
            service.sync_persistence();
            assert_eq!(store.0.borrow().loads, 2);
            assert_eq!(store.0.borrow().writes, 2);
            assert_eq!(
                service.persistence_state(),
                ClipboardPersistenceState::DeniedOrLocked
            );
        }
    }

    #[test]
    fn delayed_restore_respects_delete_clear_and_clear_unpinned() {
        for operation in 0..3 {
            let store = TestStore::default();
            let mut pinned = text("B");
            pinned.pinned = true;
            store.0.borrow_mut().disk = vec![text("A"), pinned, text("C")];
            store.0.borrow_mut().locked = true;
            let mut service = ClipboardService::default();
            service.set_persistence(Box::new(store.clone()));
            service.add_history(text("A"));
            match operation {
                0 => assert!(service.remove_history_entry(0)),
                1 => service.clear_history(),
                _ => service.clear_unpinned_history(),
            }
            store.0.borrow_mut().locked = false;
            service.retry_persistence();
            service.sync_persistence();
            assert_eq!(store.0.borrow().disk.len(), [2, 0, 1][operation]);
            assert!(service.history.iter().all(|entry| &*entry.data != b"A"));
        }
    }

    #[test]
    fn restored_pins_survive_echo_promotion_and_unpin_in_order() {
        let store = TestStore::default();
        let pin = |s| ClipboardEntry {
            pinned: true,
            ..text(s)
        };
        store.0.borrow_mut().disk = vec![text("C"), pin("B"), text("D"), pin("A")];
        let mut service = ClipboardService::default();
        service.set_persistence(Box::new(store));
        let order = |s: &ClipboardService| {
            s.history
                .iter()
                .map(|e| e.data[0] as char)
                .collect::<String>()
        };
        assert_eq!(order(&service), "BACD");
        service.add_history(text("E"));
        service.add_history(text("A"));
        assert!(service.promote_entry(1));
        assert_eq!(order(&service), "BAECD");
        assert!(service.promote_entry(4));
        assert_eq!(order(&service), "BADEC");
        assert!(service.set_entry_pinned(4, true));
        assert_eq!(order(&service), "CBADE");
        assert!(service.set_entry_pinned(1, false));
        assert_eq!(order(&service), "CABDE");
        assert_eq!(service.pinned_count(), 2);
    }

    #[test]
    fn pins_are_exempt_from_image_total_and_count_limits() {
        const MIB: usize = 1024 * 1024;
        let mut service = ClipboardService::default();
        service.set_history_limits_split(3, 48 * MIB, 32 * MIB);
        service.add_history(make_entry("image/webp", vec![1; 24 * MIB]));
        service.set_entry_pinned(0, true);
        service.add_history(make_entry("image/webp", vec![2; 9 * MIB]));
        assert_eq!(service.history.len(), 2);
        service.clear_history();
        service.set_history_limits_split(2, 10, 8);
        service.add_history(text("pinned"));
        service.set_entry_pinned(0, true);
        service.add_history(text("1234"));
        service.add_history(make_entry("image/webp", vec![3; 6]));
        assert_eq!(service.history.len(), 3);
        service.add_history(make_entry("image/webp", vec![4; 5]));
        assert_eq!(service.history[1].data[0], 4);
        assert_eq!(&*service.history[2].data, b"1234");
        assert!(service.history[0].pinned);
        service.add_history(text("abcdef"));
        assert!(service.history.iter().all(|entry| !entry.is_image()));
        service.add_history(text("x"));
        assert_eq!(&*service.history[2].data, b"abcdef");
        assert!(service.history[0].pinned);
    }

    #[test]
    fn base64_limit_uses_actual_padded_length() {
        for size in [
            MAX_DESERIALIZE_BYTES - 1,
            MAX_DESERIALIZE_BYTES,
            MAX_DESERIALIZE_BYTES + 1,
        ] {
            let data = vec![0xaf; size];
            let encoded = encode_base64(&data);
            if size > MAX_DESERIALIZE_BYTES {
                assert!(decode_base64(&encoded).is_err());
            } else {
                assert_eq!(decode_base64(&encoded).expect("decode"), data);
            }
        }
        for invalid in [
            "", "A==", "AAA==", "A===", "AA=A", "AAAA=AAA", "AB==", "AAB=",
        ] {
            assert!(decode_base64(invalid).is_err());
        }
    }

    #[test]
    fn images_never_evict_text_and_oversized_image_never_wipes_history() {
        let mut service = ClipboardService::default();
        service.set_history_limits_split(5, 1200, 600);
        for idx in 0..5 {
            let text = format!("text-entry-{idx:02}-{}", "x".repeat(80));
            service.add_history(make_entry(TEXT[0], text.into_bytes()));
        }
        assert!(service.set_entry_pinned(0, true));
        service.add_history(make_entry(
            TEXT[0],
            format!("extra-{}", "y".repeat(40)).into_bytes(),
        ));
        assert_eq!(service.history().len(), 6);

        let make_png = |tag: u8, len: usize| -> ClipboardEntry {
            let trailer = b"\x00\x00\x00\x00IEND\xaeB\x60\x82";
            let mut png = vec![tag; len];
            png[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            let end = png.len() - trailer.len();
            png[end..].copy_from_slice(trailer);
            make_entry("image/png", png)
        };

        for tag in 1u8..=4 {
            service.add_history(make_png(tag, 250));
        }
        let surviving_texts: Vec<String> = service
            .history()
            .iter()
            .filter_map(ClipboardEntry::plain_text)
            .collect();
        assert!(
            surviving_texts.len() >= 4,
            "images must evict older images instead of wiping text entries: got {}",
            surviving_texts.len()
        );
        let before_oversized = service.history().len();
        service.add_history(make_png(99, 700));
        assert_eq!(service.history().len(), before_oversized);
        assert!(service.history().iter().all(|e| e.data.len() <= 600));
    }

    #[test]
    fn archive_capture_queues_unique_plain_text_and_skips_reload_and_images() {
        let mut service = ClipboardService::default();
        service.set_archive_capture_enabled(true);
        let text_a = make_entry(TEXT[0], b"alpha".to_vec());
        let text_b = make_entry(TEXT[0], b"beta".to_vec());
        let nul_text = make_entry(TEXT[0], b"bad\0nul".to_vec());
        let mut png = b"\x89PNG\r\n\x1a\n1234".to_vec();
        png.extend_from_slice(b"\x00\x00\x00\x00IEND\xaeB\x60\x82");
        let img = make_entry("image/png", png);

        service.record_text_for_archive(&text_a);
        service.record_text_for_archive(&text_a);
        service.record_text_for_archive(&img);
        service.record_text_for_archive(&nul_text);
        service.record_text_for_archive(&text_b);

        let drained = service.drain_archived_texts();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].2, "alpha");
        assert_eq!(drained[1].2, "beta");
        assert!(service.drain_archived_texts().is_empty());

        struct LoadOnlyStore(Vec<ClipboardEntry>);
        impl ClipboardPersistence for LoadOnlyStore {
            fn load(&mut self) -> Result<Vec<ClipboardEntry>, ClipboardPersistenceState> {
                Ok(self.0.clone())
            }
            fn save(
                &mut self,
                _entries: &VecDeque<ClipboardEntry>,
            ) -> Result<(), ClipboardPersistenceState> {
                Ok(())
            }
        }
        service.set_persistence(Box::new(LoadOnlyStore(vec![make_entry(
            TEXT[0],
            b"from-disk".to_vec(),
        )])));
        assert!(service.drain_archived_texts().is_empty());
    }
}
