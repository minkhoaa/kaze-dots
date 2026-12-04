use std::collections::{BTreeMap, BTreeSet};

use super::hyprland_window_id::{format_window_address, parse_window_address};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToplevelHandle {
    Wlr(u64),
    Ext(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingRequest {
    pub token: u64,
    pub handle: ToplevelHandle,
}

impl MappingRequest {
    pub fn manager_opcode(self) -> u16 {
        match self.handle {
            ToplevelHandle::Ext(_) => 0,
            ToplevelHandle::Wlr(_) => 1,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MappingUpdate {
    pub request: Vec<MappingRequest>,
    pub destroy: Vec<u64>,
    pub changed: bool,
}

pub trait MappingProtocol {
    fn get_window_for_toplevel(&mut self, handle: u64, token: u64) -> bool;
    fn get_window_for_toplevel_wlr(&mut self, handle: u64, token: u64) -> bool;
    fn destroy_handle(&mut self, token: u64);
    fn destroy_manager(&mut self);
}

pub const MANAGER_INTERFACE: &str = "hyprland_toplevel_mapping_manager_v1";
pub const HANDLE_INTERFACE: &str = "hyprland_toplevel_window_mapping_handle_v1";

pub trait MappingWire {
    fn map(
        &mut self,
        manager: u32,
        opcode: u16,
        interface: &'static str,
        foreign: u32,
    ) -> Option<u32>;
    fn destroy(&mut self, object: u32, opcode: u16);
}

pub struct MappingManager<W> {
    manager: Option<u32>,
    objects: BTreeMap<u32, u64>,
    pub wire: W,
}

impl<W: MappingWire> MappingManager<W> {
    pub fn new(manager: u32, wire: W) -> Self {
        Self {
            manager: (manager != 0).then_some(manager),
            objects: BTreeMap::new(),
            wire,
        }
    }

    fn request(&mut self, foreign: u64, token: u64, opcode: u16) -> Option<()> {
        let foreign = u32::try_from(foreign).ok().filter(|id| *id != 0)?;
        let object = self
            .wire
            .map(self.manager?, opcode, HANDLE_INTERFACE, foreign)
            .filter(|id| *id != 0)?;
        self.objects.insert(object, token);
        Some(())
    }

    pub fn event(
        &mut self,
        state: &mut ToplevelMapping,
        object: u32,
        opcode: u16,
        words: &[u32],
    ) -> bool {
        let Some(token) = self.objects.get(&object).copied() else {
            return false;
        };
        match (opcode, words) {
            (0, [high, low]) => state.protocol_event(self, token, Some((*high, *low))),
            (1, []) => state.protocol_event(self, token, None),
            _ => false,
        }
    }
}

impl<W: MappingWire> MappingProtocol for MappingManager<W> {
    fn get_window_for_toplevel(&mut self, handle: u64, token: u64) -> bool {
        self.request(handle, token, 0).is_some()
    }
    fn get_window_for_toplevel_wlr(&mut self, handle: u64, token: u64) -> bool {
        self.request(handle, token, 1).is_some()
    }
    fn destroy_handle(&mut self, token: u64) {
        if let Some(object) = self
            .objects
            .iter()
            .find_map(|(object, candidate)| (*candidate == token).then_some(*object))
        {
            self.objects.remove(&object);
            self.wire.destroy(object, 0);
        }
    }
    fn destroy_manager(&mut self) {
        if let Some(manager) = self.manager.take() {
            self.wire.destroy(manager, 2);
        }
    }
}

#[derive(Debug, Default)]
pub struct ToplevelMapping {
    next: u64,
    pending: BTreeMap<u64, ToplevelHandle>,
    mapped: BTreeMap<ToplevelHandle, u64>,
}

impl ToplevelMapping {
    pub fn sync(&mut self, handles: impl IntoIterator<Item = ToplevelHandle>) -> MappingUpdate {
        let live: BTreeSet<_> = handles
            .into_iter()
            .filter(|handle| !matches!(handle, ToplevelHandle::Ext(0) | ToplevelHandle::Wlr(0)))
            .collect();
        let previous = self.mapped.len();
        self.mapped.retain(|handle, _| live.contains(handle));
        let mut update = MappingUpdate {
            changed: previous != self.mapped.len(),
            ..Default::default()
        };
        self.pending.retain(|token, handle| {
            let keep = live.contains(handle);
            if !keep {
                update.destroy.push(*token);
            }
            keep
        });
        let pending: BTreeSet<_> = self.pending.values().copied().collect();
        for handle in live {
            if !self.mapped.contains_key(&handle) && !pending.contains(&handle) {
                let token = self.next;
                self.next += 1;
                self.pending.insert(token, handle);
                update.request.push(MappingRequest { token, handle });
            }
        }
        update
    }

    pub fn sync_protocol(
        &mut self,
        protocol: &mut impl MappingProtocol,
        handles: impl IntoIterator<Item = ToplevelHandle>,
    ) -> bool {
        let update = self.sync(handles);
        for token in update.destroy {
            protocol.destroy_handle(token);
        }
        for request in update.request {
            let sent = match request.handle {
                ToplevelHandle::Ext(handle) => {
                    protocol.get_window_for_toplevel(handle, request.token)
                }
                ToplevelHandle::Wlr(handle) => {
                    protocol.get_window_for_toplevel_wlr(handle, request.token)
                }
            };
            if !sent {
                self.pending.remove(&request.token);
            }
        }
        update.changed
    }

    pub fn protocol_event(
        &mut self,
        protocol: &mut impl MappingProtocol,
        token: u64,
        address: Option<(u32, u32)>,
    ) -> bool {
        let update = match address {
            Some((hi, lo)) => self.window_address(token, hi, lo),
            None => self.failed(token),
        };
        if let Some(update) = update {
            for token in update.destroy {
                protocol.destroy_handle(token);
            }
            update.changed
        } else {
            false
        }
    }

    pub fn cleanup_protocol(&mut self, protocol: &mut impl MappingProtocol) {
        for token in self.clear().destroy {
            protocol.destroy_handle(token);
        }
        protocol.destroy_manager();
    }

    pub fn window_address(&mut self, token: u64, hi: u32, lo: u32) -> Option<MappingUpdate> {
        let handle = self.pending.remove(&token)?;
        let address = (u64::from(hi) << 32) | u64::from(lo);
        Some(MappingUpdate {
            destroy: vec![token],
            changed: self.mapped.insert(handle, address) != Some(address),
            request: Vec::new(),
        })
    }

    pub fn failed(&mut self, token: u64) -> Option<MappingUpdate> {
        self.pending.remove(&token)?;
        Some(MappingUpdate {
            destroy: vec![token],
            ..Default::default()
        })
    }

    pub fn clear(&mut self) -> MappingUpdate {
        self.sync([])
    }

    pub fn window_id(&self, handle: ToplevelHandle) -> Option<String> {
        self.mapped.get(&handle).copied().map(format_window_address)
    }

    pub fn wlr_handle(&self, id: &str) -> Option<u64> {
        self.lookup(id, false)
    }

    pub fn ext_handle(&self, id: &str) -> Option<u64> {
        self.lookup(id, true)
    }

    fn lookup(&self, id: &str, ext: bool) -> Option<u64> {
        let address = parse_window_address(id)?;
        self.mapped.iter().find_map(|(handle, mapped)| {
            if *mapped != address {
                return None;
            }
            match (ext, handle) {
                (true, ToplevelHandle::Ext(id)) | (false, ToplevelHandle::Wlr(id)) => Some(*id),
                _ => None,
            }
        })
    }
}
