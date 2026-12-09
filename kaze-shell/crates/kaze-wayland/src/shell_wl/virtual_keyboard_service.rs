use std::{
    io::{self, Seek, SeekFrom, Write},
    os::fd::{AsFd, FromRawFd, OwnedFd},
    time::Instant,
};

use wayland_client::{protocol::wl_seat::WlSeat, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1 as Keyboard;
use xkbcommon::xkb;

pub use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 as Manager;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VirtualPasteShortcut {
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
}

impl VirtualPasteShortcut {
    fn chord(self) -> (u32, bool, bool) {
        const KEY_V: u32 = 47;
        const KEY_INSERT: u32 = 110;
        match self {
            Self::CtrlV => (KEY_V, true, false),
            Self::CtrlShiftV => (KEY_V, true, true),
            Self::ShiftInsert => (KEY_INSERT, false, true),
        }
    }
}

#[derive(Default)]
pub struct VirtualKeyboardService {
    binding: Option<(Manager, WlSeat)>,
    keyboard: Option<Keyboard>,
    modifiers: (u32, u32),
    clock: Option<Instant>,
}

impl VirtualKeyboardService {
    pub fn bind(&mut self, manager: Option<&Manager>, seat: &WlSeat) {
        let binding = manager
            .filter(|manager| manager.is_alive() && seat.is_alive())
            .map(|manager| (manager.clone(), seat.clone()));
        if self.binding != binding {
            self.cleanup();
            self.binding = binding;
        }
    }

    pub fn is_available(&self) -> bool {
        self.binding
            .as_ref()
            .is_some_and(|(manager, seat)| manager.is_alive() && seat.is_alive())
    }

    pub fn send_paste_shortcut<S: Dispatch<Keyboard, ()> + 'static>(
        &mut self,
        shortcut: VirtualPasteShortcut,
        connection: &Connection,
        queue: &QueueHandle<S>,
    ) -> io::Result<()> {
        if !self.is_available() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        if !self.keyboard.as_ref().is_some_and(Proxy::is_alive) {
            let (manager, seat) = self.binding.as_ref().ok_or(io::ErrorKind::NotConnected)?;
            let (file, size, ctrl, shift) = paste_keymap()?;
            let keyboard = manager.create_virtual_keyboard(seat, queue, ());
            if !keyboard.is_alive() {
                return Err(io::ErrorKind::NotConnected.into());
            }
            keyboard.keymap(xkb::KEYMAP_FORMAT_TEXT_V1, file.as_fd(), size);
            self.modifiers = (ctrl, shift);
            self.keyboard = Some(keyboard);
        }
        let keyboard = self.keyboard.as_ref().ok_or(io::ErrorKind::NotConnected)?;
        const KEY_LEFTCTRL: u32 = 29;
        const KEY_LEFTSHIFT: u32 = 42;
        let (key, ctrl, shift) = shortcut.chord();
        let mods =
            (if ctrl { self.modifiers.0 } else { 0 }) | (if shift { self.modifiers.1 } else { 0 });
        let time = self
            .clock
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_millis() as u32;
        if ctrl {
            keyboard.key(time, KEY_LEFTCTRL, 1);
        }
        if shift {
            keyboard.key(time, KEY_LEFTSHIFT, 1);
        }
        keyboard.modifiers(mods, 0, 0, 0);
        keyboard.key(time, key, 1);
        keyboard.key(time, key, 0);
        if shift {
            keyboard.key(time, KEY_LEFTSHIFT, 0);
        }
        if ctrl {
            keyboard.key(time, KEY_LEFTCTRL, 0);
        }
        keyboard.modifiers(0, 0, 0, 0);
        match connection.flush() {
            Ok(()) => Ok(()),
            Err(wayland_client::backend::WaylandError::Io(error))
                if error.kind() == io::ErrorKind::WouldBlock =>
            {
                Ok(())
            }
            Err(error) => Err(io::Error::other(error)),
        }
    }

    pub fn cleanup(&mut self) {
        if let Some(keyboard) = self.keyboard.take().filter(Proxy::is_alive) {
            keyboard.destroy();
        }
        self.binding = None;
    }
}

impl Drop for VirtualKeyboardService {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn paste_keymap() -> io::Result<(std::fs::File, u32, u32, u32)> {
    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &ctx,
        "evdev",
        "pc105",
        "us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .ok_or(io::ErrorKind::InvalidData)?;
    let mask = |name| {
        1_u32
            .checked_shl(keymap.mod_get_index(name))
            .ok_or(io::ErrorKind::InvalidData)
    };
    let ctrl = mask(xkb::MOD_NAME_CTRL)?;
    let shift = mask(xkb::MOD_NAME_SHIFT)?;
    let text = keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
    let size = u32::try_from(text.len() + 1).map_err(io::Error::other)?;
    let fd = unsafe { libc::memfd_create(c"kaze-virtual-keymap".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    file.write_all(text.as_bytes())?;
    file.write_all(&[0])?;
    file.seek(SeekFrom::Start(0))?;
    Ok((file, size, ctrl, shift))
}

#[cfg(test)]
mod tests {
    use super::paste_keymap;
    use std::io::{Read, Seek, SeekFrom};

    #[test]
    fn paste_keymap_rewinds_memfd_to_start_with_nul_terminated_xkb() {
        let (mut file, size, ctrl, shift) = paste_keymap().expect("paste keymap");
        assert_ne!(ctrl, 0);
        assert_ne!(shift, 0);
        assert_eq!(file.stream_position().expect("pos"), 0);
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).expect("read keymap");
        assert_eq!(buf.len(), size as usize);
        assert_eq!(buf.last().copied(), Some(0));
        assert!(std::str::from_utf8(&buf[..buf.len() - 1])
            .expect("utf8 keymap")
            .contains("xkb_keymap"));
        assert_eq!(file.seek(SeekFrom::Start(0)).expect("rewind"), 0);
    }
}
