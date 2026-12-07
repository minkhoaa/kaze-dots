use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use wayland_client::{
    backend::ObjectId, protocol::wl_seat::WlSeat, Connection, Dispatch, Proxy, QueueHandle,
};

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
const PASSWORD_HINT: &str = "x-kde-passwordManagerHint";
const HISTORY_BYTES: usize = 256 * 1024 * 1024;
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

fn serialize_data<S: serde::Serializer>(data: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    data.serialize(serializer)
}

fn deserialize_data<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Arc<[u8]>, D::Error> {
    Vec::<u8>::deserialize(deserializer).map(Arc::from)
}

impl ClipboardEntry {
    pub fn is_image(&self) -> bool {
        self.mime_type.starts_with("image/")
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
}
struct Transfer {
    id: u64,
    fd: File,
    deadline: Instant,
}
struct Incoming {
    transfer: Transfer,
    _offer: Offer,
    mime: String,
    data: Vec<u8>,
    sensitive: bool,
}
struct Outgoing {
    transfer: Transfer,
    source: ObjectId,
    data: Arc<[u8]>,
    offset: usize,
}

pub struct ClipboardService {
    device: Option<Device>,
    seat: Option<WlSeat>,
    manager: Option<ObjectId>,
    offers: HashMap<ObjectId, Offered>,
    source: Option<(Source, ClipboardEntry)>,
    read: Option<Incoming>,
    writes: Vec<Outgoing>,
    history: VecDeque<ClipboardEntry>,
    revision: u64,
    next_transfer: u64,
    selection: Option<ClipboardEntry>,
    backup: Option<ClipboardEntry>,
    orphan: bool,
    retain: bool,
    paused: bool,
    keep_from_closed_apps: bool,
    history_limit: usize,
    history_bytes: usize,
    persistence: Option<Box<dyn ClipboardPersistence>>,
    persistence_state: ClipboardPersistenceState,
    unsaved: bool,
}

impl Default for ClipboardService {
    fn default() -> Self {
        Self {
            device: None,
            seat: None,
            manager: None,
            offers: HashMap::new(),
            source: None,
            read: None,
            writes: Vec::new(),
            history: VecDeque::new(),
            revision: 0,
            next_transfer: 0,
            selection: None,
            backup: None,
            orphan: false,
            retain: true,
            paused: false,
            keep_from_closed_apps: true,
            history_limit: 100,
            history_bytes: HISTORY_BYTES,
            persistence: None,
            persistence_state: ClipboardPersistenceState::Unavailable,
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
        self.selection
            .as_ref()
            .filter(|entry| !entry.is_image())
            .map(|entry| String::from_utf8_lossy(&entry.data).into_owned())
    }
    pub fn has_pending_orphan_adopt(&self) -> bool {
        self.orphan
    }
    pub fn persistence_state(&self) -> ClipboardPersistenceState {
        self.persistence_state
    }

    pub fn set_persistence(&mut self, persistence: Box<dyn ClipboardPersistence>) {
        self.persistence = Some(persistence);
        self.retry_persistence();
    }

    pub fn retry_persistence(&mut self) {
        let Some(persistence) = &mut self.persistence else {
            return;
        };
        match persistence.load() {
            Ok(entries) => {
                self.persistence_state = ClipboardPersistenceState::Ready;
                for entry in entries.into_iter().rev() {
                    self.add_history(entry);
                }
            }
            Err(error) => self.persistence_state = error,
        }
    }

    pub fn sync_persistence(&mut self) {
        if !self.unsaved || self.persistence_state != ClipboardPersistenceState::Ready {
            return;
        }
        if let Some(persistence) = &mut self.persistence {
            match persistence.save(&self.history) {
                Ok(()) => self.unsaved = false,
                Err(error) => self.persistence_state = error,
            }
        }
    }

    pub fn set_history_retention(&mut self, retain: bool) {
        self.retain = retain;
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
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
        self.history_limit = entries;
        self.history_bytes = bytes;
        self.trim_history();
        self.history_changed();
    }

    pub fn set_entry_pinned(&mut self, index: usize, pinned: bool) -> bool {
        let Some(entry) = self.history.get_mut(index) else {
            return false;
        };
        entry.pinned = pinned;
        self.trim_history();
        self.history_changed();
        true
    }

    pub fn promote_entry(&mut self, index: usize) -> bool {
        if let Some(entry) = self.history.remove(index) {
            self.history.push_front(entry);
            self.history_changed();
            true
        } else {
            false
        }
    }

    pub fn remove_history_entry(&mut self, index: usize) -> bool {
        if self.history.remove(index).is_some() {
            self.history_changed();
            true
        } else {
            false
        }
    }
    pub fn clear_unpinned_history(&mut self) {
        self.history.retain(|entry| entry.pinned);
        self.history_changed();
    }
    pub fn clear_history(&mut self) {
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
        if !valid_payload(&entry.mime_type, &entry.data) || !self.is_available() {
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
        self.source = Some((source, entry.clone()));
        self.selection = Some(entry.clone());
        if self.retain && !self.paused {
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
            .is_some_and(|entry| self.copy_entry(globals, entry, queue))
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
        if self.offers.len() < 16 {
            self.offers.insert(
                offer.id(),
                Offered {
                    offer,
                    mimes: Vec::new(),
                },
            );
        }
    }

    fn offer_mime(&mut self, offer: &ObjectId, mime: String) {
        if let Some(state) = self.offers.get_mut(offer).filter(|state| {
            state.mimes.len() < 128 && mime.len() <= 256 && !state.mimes.contains(&mime)
        }) {
            state.mimes.push(mime);
        }
    }

    fn select(&mut self, id: Option<ObjectId>) {
        self.read = None;
        if self.paused {
            if let Some(id) = id {
                self.offers.remove(&id);
            }
            self.orphan = false;
            self.backup = None;
            return;
        }
        if self.selection.take().is_some() {
            self.revision += 1;
        }
        let Some(id) = id else {
            self.orphan = true;
            return;
        };
        self.orphan = false;
        self.backup = None;
        let Some(Offered { offer, mimes }) = self.offers.remove(&id) else {
            return;
        };
        let Some(mime) = TEXT
            .iter()
            .chain(IMAGE)
            .find(|mime| mimes.iter().any(|offered| offered == **mime))
        else {
            return;
        };
        let sensitive = mimes.iter().any(|mime| mime == PASSWORD_HINT);
        let Ok((read, write)) = receive_pipe() else {
            return;
        };
        offer.receive((*mime).to_owned(), write.as_fd());
        self.read = Some(Incoming {
            transfer: self.transfer(read),
            _offer: offer,
            mime: (*mime).to_owned(),
            data: Vec::new(),
            sensitive,
        });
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
            while budget > 0 {
                match item.transfer.fd.read(&mut buffer) {
                    Ok(0) => {
                        if valid_payload(&item.mime, &item.data) {
                            let entry = make_entry(&item.mime, item.data);
                            if self.keep_from_closed_apps && !item.sensitive {
                                self.backup = Some(entry.clone());
                            }
                            if self.retain && !item.sensitive {
                                self.add_history(entry.clone());
                            }
                            self.selection = Some(entry);
                            self.revision += 1;
                        }
                        return;
                    }
                    Ok(count) => {
                        if item.data.len() + count > limit(&item.mime) {
                            return;
                        }
                        item.data.extend_from_slice(&buffer[..count]);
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

    fn add_history(&mut self, mut entry: ClipboardEntry) {
        if !valid_payload(&entry.mime_type, &entry.data) {
            return;
        }
        let existing = self
            .history
            .iter()
            .position(|item| item.mime_type == entry.mime_type && item.data == entry.data)
            .and_then(|index| self.history.remove(index));
        if let Some(existing) = existing {
            entry.pinned |= existing.pinned;
        }
        self.history.push_front(entry);
        self.trim_history();
        self.history_changed();
    }

    fn trim_history(&mut self) {
        let mut bytes = self
            .history
            .iter()
            .map(|entry| entry.data.len())
            .sum::<usize>();
        while self.history.len() > self.history_limit || bytes > self.history_bytes {
            let Some(index) = self.history.iter().rposition(|entry| !entry.pinned) else {
                break;
            };
            if let Some(entry) = self.history.remove(index) {
                bytes -= entry.data.len();
            }
        }
    }

    fn history_changed(&mut self) {
        self.revision += 1;
        self.unsaved = true;
    }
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
        32 * 1024 * 1024
    } else {
        4 * 1024 * 1024
    }
}

fn valid_payload(mime: &str, data: &[u8]) -> bool {
    data.len() <= limit(mime)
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
                    $device_mod::Event::Selection { id } if current => state.select(id.map(|id| id.id())),
                    $device_mod::Event::PrimarySelection { id: Some(id) } => { state.offers.remove(&id.id()); }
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
    fn history_deduplicates_and_preserves_pins_when_trimming() {
        let mut service = ClipboardService::default();
        service.set_history_limits(2, 2);
        service.add_history(make_entry(TEXT[0], b"a".to_vec()));
        assert!(service.set_entry_pinned(0, true));
        service.add_history(make_entry(TEXT[0], b"b".to_vec()));
        service.add_history(make_entry(TEXT[0], b"c".to_vec()));
        assert_eq!(service.history()[1].data.as_ref(), b"a");
        service.add_history(make_entry(TEXT[0], b"a".to_vec()));
        assert!(service.history()[0].pinned);
        assert_eq!(service.history().len(), 2);
    }

    #[test]
    fn truncated_image_is_discarded() {
        assert!(!valid_payload("image/png", b"IEND"));
        assert!(valid_payload("image/jpeg", b"\xff\xd8\xff\xd9"));
    }
}
