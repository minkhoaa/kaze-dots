use bitflags::bitflags;
use wayland_client::Proxy;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ChangeCause as WireChangeCause, ContentHint as WireContentHint,
    ContentPurpose as WireContentPurpose,
};

use crate::core_wl::wayland_connection::{SeatId, SurfaceId};

pub const MAX_SURROUNDING_TEXT_BYTES: usize = 4000;
pub const CONTENT_HINT_PREEDIT_SHOWN: u32 = WireContentHint::PreeditShown.bits();
pub const TEXT_INPUT_ACTION_SUBMIT: u32 = 1;

pub fn text_input_manager_interface_name() -> &'static str {
    ZwpTextInputManagerV3::interface().name
}

bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct ContentHint: u32 {
        const NONE = 0;
        const COMPLETION = 0x1;
        const SPELLCHECK = 0x2;
        const AUTO_CAPITALIZATION = 0x4;
        const LOWERCASE = 0x8;
        const UPPERCASE = 0x10;
        const TITLECASE = 0x20;
        const HIDDEN_TEXT = 0x40;
        const SENSITIVE_DATA = 0x80;
        const LATIN = 0x100;
        const MULTILINE = 0x200;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputChangeCause {
    InputMethod,
    #[default]
    Other,
}

impl TextInputChangeCause {
    pub fn to_wire(self) -> WireChangeCause {
        match self {
            Self::InputMethod => WireChangeCause::InputMethod,
            Self::Other => WireChangeCause::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputPurpose {
    #[default]
    Normal,
    Password,
}

impl TextInputPurpose {
    pub fn to_wire(self) -> WireContentPurpose {
        match self {
            Self::Normal => WireContentPurpose::Normal,
            Self::Password => WireContentPurpose::Password,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInputState {
    pub surrounding_text: String,
    pub cursor: i32,
    pub anchor: i32,
    pub cursor_rect_x: i32,
    pub cursor_rect_y: i32,
    pub cursor_rect_width: i32,
    pub cursor_rect_height: i32,
    pub purpose: TextInputPurpose,
    pub send_surrounding_text: bool,
    pub sensitive_data: bool,
    pub hidden_text: bool,
    pub preedit_visible: bool,
}

impl Default for TextInputState {
    fn default() -> Self {
        Self {
            surrounding_text: String::new(),
            cursor: 0,
            anchor: 0,
            cursor_rect_x: 0,
            cursor_rect_y: 0,
            cursor_rect_width: 1,
            cursor_rect_height: 1,
            purpose: TextInputPurpose::Normal,
            send_surrounding_text: true,
            sensitive_data: false,
            hidden_text: false,
            preedit_visible: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInputEdit {
    pub commit_text: String,
    pub preedit_text: String,
    pub delete_before_length: u32,
    pub delete_after_length: u32,
    pub preedit_cursor_begin: i32,
    pub preedit_cursor_end: i32,
    pub has_commit_text: bool,
    pub has_preedit: bool,
    pub has_delete: bool,
    pub submit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextInputClientId(pub u64);

pub trait TextInputClient {
    fn text_input_state(&self) -> TextInputState;
    fn text_input_apply_edit(&mut self, edit: &TextInputEdit);
    fn text_input_reset_preedit(&mut self);
    fn text_input_activated(&mut self);
    fn text_input_deactivated(&mut self);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextInputProtocolRequest {
    Enable,
    Disable,
    SetSurroundingText {
        text: String,
        cursor: i32,
        anchor: i32,
    },
    SetContentType {
        hint: u32,
        purpose: u32,
    },
    SetTextChangeCause(TextInputChangeCause),
    SetCursorRectangle {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    Commit {
        serial: u32,
    },
    SurfaceCommit(SurfaceId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StateSignature {
    send_surrounding: bool,
    surrounding_text: String,
    cursor: i32,
    anchor: i32,
    content_hint: u32,
    content_purpose: u32,
    rect_x: i32,
    rect_y: i32,
    rect_width: i32,
    rect_height: i32,
}

pub fn content_hint_for(state: &TextInputState, version: u32) -> u32 {
    let mut hint = WireContentHint::None.bits();
    if state.hidden_text {
        hint |= WireContentHint::HiddenText.bits();
    }
    if state.sensitive_data {
        hint |= WireContentHint::SensitiveData.bits();
    }
    if state.preedit_visible && version >= 2 {
        hint |= CONTENT_HINT_PREEDIT_SHOWN;
    }
    hint
}

pub fn content_purpose_for(purpose: TextInputPurpose) -> u32 {
    purpose.to_wire() as u32
}

pub fn state_can_send_surrounding_text(state: &TextInputState) -> bool {
    state.send_surrounding_text && state.surrounding_text.len() <= MAX_SURROUNDING_TEXT_BYTES
}

pub struct TextInputService {
    manager_bound: bool,
    seat: Option<SeatId>,
    text_input_bound: bool,
    text_input_version: u32,
    entered_surface: Option<SurfaceId>,
    keyboard_focus_surface: Option<SurfaceId>,
    keyboard_focus_parent_surface: Option<SurfaceId>,
    active_surface: Option<SurfaceId>,
    active_client: Option<TextInputClientId>,
    active_accepts_keyboard_focus_activation: bool,
    pending_edit: TextInputEdit,
    commit_serial: u32,
    last_committed_state: Option<StateSignature>,
    enabled: bool,
    applying_edit: bool,
    outbox: Vec<TextInputProtocolRequest>,
}

impl Default for TextInputService {
    fn default() -> Self {
        Self::new()
    }
}

impl TextInputService {
    pub fn new() -> Self {
        Self {
            manager_bound: false,
            seat: None,
            text_input_bound: false,
            text_input_version: 0,
            entered_surface: None,
            keyboard_focus_surface: None,
            keyboard_focus_parent_surface: None,
            active_surface: None,
            active_client: None,
            active_accepts_keyboard_focus_activation: false,
            pending_edit: TextInputEdit::default(),
            commit_serial: 0,
            last_committed_state: None,
            enabled: false,
            applying_edit: false,
            outbox: Vec::new(),
        }
    }

    pub fn bind(&mut self, seat: SeatId, version: u32) -> bool {
        if self.manager_bound && self.seat == Some(seat) && self.text_input_bound {
            return true;
        }
        self.cleanup_internal();
        self.manager_bound = true;
        self.seat = Some(seat);
        self.text_input_bound = true;
        self.text_input_version = version.max(1);
        true
    }

    pub fn cleanup(&mut self, active_client: Option<&mut dyn TextInputClient>) {
        if let Some(client) = active_client {
            if self.active_client.is_some() {
                client.text_input_reset_preedit();
                client.text_input_deactivated();
            }
        }
        self.cleanup_internal();
    }

    fn cleanup_internal(&mut self) {
        self.manager_bound = false;
        self.seat = None;
        self.text_input_bound = false;
        self.text_input_version = 0;
        self.entered_surface = None;
        self.keyboard_focus_surface = None;
        self.keyboard_focus_parent_surface = None;
        self.active_surface = None;
        self.active_client = None;
        self.active_accepts_keyboard_focus_activation = false;
        self.pending_edit = TextInputEdit::default();
        self.commit_serial = 0;
        self.last_committed_state = None;
        self.enabled = false;
        self.applying_edit = false;
        self.outbox.clear();
    }

    pub fn is_available(&self) -> bool {
        self.text_input_bound
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn commit_serial(&self) -> u32 {
        self.commit_serial
    }

    pub fn active_client_id(&self) -> Option<TextInputClientId> {
        self.active_client
    }

    pub fn active_surface(&self) -> Option<SurfaceId> {
        self.active_surface
    }

    pub fn entered_surface(&self) -> Option<SurfaceId> {
        self.entered_surface
    }

    pub fn take_requests(&mut self) -> Vec<TextInputProtocolRequest> {
        std::mem::take(&mut self.outbox)
    }

    pub fn set_focused_client(
        &mut self,
        surface: SurfaceId,
        client_id: TextInputClientId,
        client: &mut dyn TextInputClient,
        previous_client: Option<&mut dyn TextInputClient>,
        accept_keyboard_focus_activation: bool,
        keyboard_focus_parent_surface: Option<SurfaceId>,
    ) {
        if !self.text_input_bound {
            return;
        }
        self.active_accepts_keyboard_focus_activation = accept_keyboard_focus_activation;
        self.keyboard_focus_parent_surface = keyboard_focus_parent_surface;

        if self.active_client == Some(client_id) && self.active_surface == Some(surface) {
            if !self.enabled {
                self.enable_active(client, TextInputChangeCause::Other);
            } else {
                self.commit_active_state(client, TextInputChangeCause::Other);
            }
            return;
        }

        self.disable_active();
        if self.active_client.is_some() {
            if let Some(prev) = previous_client {
                prev.text_input_reset_preedit();
                prev.text_input_deactivated();
            }
        }

        self.active_surface = Some(surface);
        self.active_client = Some(client_id);
        client.text_input_activated();
        self.enable_active(client, TextInputChangeCause::Other);
    }

    pub fn clear_focused_client(
        &mut self,
        client_id: TextInputClientId,
        client: &mut dyn TextInputClient,
    ) {
        if self.active_client != Some(client_id) {
            return;
        }
        self.disable_active();
        client.text_input_reset_preedit();
        client.text_input_deactivated();
        self.active_client = None;
        self.active_surface = None;
        self.active_accepts_keyboard_focus_activation = false;
        self.keyboard_focus_parent_surface = None;
        self.pending_edit = TextInputEdit::default();
    }

    pub fn transfer_focused_client(
        &mut self,
        surface: SurfaceId,
        from_id: TextInputClientId,
        to_id: TextInputClientId,
        from: &mut dyn TextInputClient,
        to: &mut dyn TextInputClient,
    ) -> bool {
        if !self.applying_edit
            || !self.enabled
            || from_id == to_id
            || self.active_client != Some(from_id)
            || self.active_surface != Some(surface)
        {
            return false;
        }
        self.active_client = Some(to_id);
        from.text_input_deactivated();
        to.text_input_activated();
        true
    }

    pub fn notify_client_state_changed(
        &mut self,
        client_id: TextInputClientId,
        client: &dyn TextInputClient,
        cause: TextInputChangeCause,
    ) {
        if self.active_client != Some(client_id) {
            return;
        }
        self.commit_active_state(client, cause);
    }

    pub fn on_keyboard_focus_surface(
        &mut self,
        surface: SurfaceId,
        entered: bool,
        active_client: Option<&dyn TextInputClient>,
    ) {
        if entered {
            self.keyboard_focus_surface = Some(surface);
        } else if self.keyboard_focus_surface == Some(surface) {
            self.keyboard_focus_surface = None;
        }

        if let Some(client) = active_client {
            if self.active_client.is_some() && entered && self.active_surface_accepts_text_input() {
                self.enable_active(client, TextInputChangeCause::Other);
            }
        }
    }

    pub fn active_surface_accepts_text_input(&self) -> bool {
        let Some(active) = self.active_surface else {
            return false;
        };
        if self.entered_surface == Some(active) {
            return true;
        }
        if !self.active_accepts_keyboard_focus_activation {
            return false;
        }
        let Some(kbd) = self.keyboard_focus_surface else {
            return false;
        };
        if kbd == active {
            return true;
        }
        self.keyboard_focus_parent_surface == Some(kbd)
    }

    pub fn handle_enter(
        &mut self,
        surface: SurfaceId,
        active_client: Option<&dyn TextInputClient>,
    ) {
        self.entered_surface = Some(surface);
        self.pending_edit = TextInputEdit::default();
        self.last_committed_state = None;
        if let Some(client) = active_client {
            if self.active_client.is_some() && self.active_surface == Some(surface) {
                self.enable_active(client, TextInputChangeCause::Other);
            }
        }
    }

    pub fn handle_leave(
        &mut self,
        surface: SurfaceId,
        active_client: Option<&mut dyn TextInputClient>,
    ) {
        if self.entered_surface != Some(surface) {
            return;
        }
        self.entered_surface = None;
        self.enabled = false;
        self.pending_edit = TextInputEdit::default();
        if let Some(client) = active_client {
            if self.active_client.is_some() && self.active_surface == Some(surface) {
                client.text_input_reset_preedit();
            }
        }
    }

    pub fn handle_preedit_string(
        &mut self,
        text: Option<&str>,
        cursor_begin: i32,
        cursor_end: i32,
    ) {
        self.pending_edit.has_preedit = true;
        self.pending_edit.preedit_text = text.unwrap_or("").to_owned();
        self.pending_edit.preedit_cursor_begin = cursor_begin;
        self.pending_edit.preedit_cursor_end = cursor_end;
    }

    pub fn handle_commit_string(&mut self, text: Option<&str>) {
        self.pending_edit.has_commit_text = true;
        self.pending_edit.commit_text = text.unwrap_or("").to_owned();
    }

    pub fn handle_delete_surrounding_text(&mut self, before_length: u32, after_length: u32) {
        self.pending_edit.has_delete = true;
        self.pending_edit.delete_before_length = before_length;
        self.pending_edit.delete_after_length = after_length;
    }

    pub fn handle_action(&mut self, action: u32) {
        if action == TEXT_INPUT_ACTION_SUBMIT {
            self.pending_edit.submit = true;
        }
    }

    pub fn handle_done(&mut self, serial: u32, active_client: Option<&mut dyn TextInputClient>) {
        let edit = std::mem::take(&mut self.pending_edit);
        if let Some(client) = active_client {
            if self.active_client.is_some() {
                let was_applying = std::mem::replace(&mut self.applying_edit, true);
                client.text_input_apply_edit(&edit);
                self.applying_edit = was_applying;
                if serial == self.commit_serial {
                    self.commit_active_state(client, TextInputChangeCause::InputMethod);
                }
            }
        }
    }

    pub fn handle_done_with<F>(&mut self, serial: u32, apply_and_state: F)
    where
        F: FnOnce(&mut Self, &TextInputEdit) -> Option<TextInputState>,
    {
        let edit = std::mem::take(&mut self.pending_edit);
        if self.active_client.is_none() {
            return;
        }
        let was_applying = std::mem::replace(&mut self.applying_edit, true);
        let next_state = apply_and_state(self, &edit);
        self.applying_edit = was_applying;
        if serial == self.commit_serial {
            if let Some(state) = next_state {
                self.commit_state_snapshot(&state, TextInputChangeCause::InputMethod);
            }
        }
    }

    fn enable_active(&mut self, client: &dyn TextInputClient, cause: TextInputChangeCause) {
        if !self.text_input_bound || self.active_client.is_none() || self.active_surface.is_none() {
            return;
        }
        if !self.active_surface_accepts_text_input() {
            return;
        }
        if !self.enabled {
            self.last_committed_state = None;
            self.outbox.push(TextInputProtocolRequest::Enable);
            self.enabled = true;
        }
        self.commit_active_state(client, cause);
    }

    fn disable_active(&mut self) {
        if !self.text_input_bound || !self.enabled {
            self.enabled = false;
            return;
        }
        if let Some(surface) = self.active_surface {
            if self.active_surface_accepts_text_input() {
                self.outbox.push(TextInputProtocolRequest::Disable);
                self.commit_protocol_state();
                self.outbox
                    .push(TextInputProtocolRequest::SurfaceCommit(surface));
            }
        }
        self.enabled = false;
    }

    fn commit_active_state(&mut self, client: &dyn TextInputClient, cause: TextInputChangeCause) {
        let state = client.text_input_state();
        self.commit_state_snapshot(&state, cause);
    }

    fn commit_state_snapshot(&mut self, state: &TextInputState, cause: TextInputChangeCause) {
        let Some(surface) = self.active_surface else {
            return;
        };
        if !self.text_input_bound || self.active_client.is_none() || !self.enabled {
            return;
        }
        if !self.active_surface_accepts_text_input() {
            return;
        }

        let send_surrounding = state_can_send_surrounding_text(state);
        let signature = StateSignature {
            send_surrounding,
            surrounding_text: if send_surrounding {
                state.surrounding_text.clone()
            } else {
                String::new()
            },
            cursor: if send_surrounding { state.cursor } else { 0 },
            anchor: if send_surrounding { state.anchor } else { 0 },
            content_hint: content_hint_for(state, self.text_input_version),
            content_purpose: content_purpose_for(state.purpose),
            rect_x: state.cursor_rect_x,
            rect_y: state.cursor_rect_y,
            rect_width: state.cursor_rect_width.max(1),
            rect_height: state.cursor_rect_height.max(1),
        };

        if self.last_committed_state.as_ref() == Some(&signature) {
            return;
        }

        if signature.send_surrounding {
            self.outbox
                .push(TextInputProtocolRequest::SetSurroundingText {
                    text: signature.surrounding_text.clone(),
                    cursor: signature.cursor,
                    anchor: signature.anchor,
                });
        }
        self.outbox.push(TextInputProtocolRequest::SetContentType {
            hint: signature.content_hint,
            purpose: signature.content_purpose,
        });
        self.outbox
            .push(TextInputProtocolRequest::SetTextChangeCause(cause));
        self.outbox
            .push(TextInputProtocolRequest::SetCursorRectangle {
                x: signature.rect_x,
                y: signature.rect_y,
                width: signature.rect_width,
                height: signature.rect_height,
            });
        self.last_committed_state = Some(signature);
        self.commit_protocol_state();
        self.outbox
            .push(TextInputProtocolRequest::SurfaceCommit(surface));
    }

    fn commit_protocol_state(&mut self) {
        self.commit_serial = self.commit_serial.wrapping_add(1);
        self.outbox.push(TextInputProtocolRequest::Commit {
            serial: self.commit_serial,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockClient {
        state: TextInputState,
        edits: Vec<TextInputEdit>,
        resets: usize,
        activations: usize,
        deactivations: usize,
    }

    impl MockClient {
        fn new(text: &str) -> Self {
            Self {
                state: TextInputState {
                    surrounding_text: text.to_owned(),
                    cursor: text.len() as i32,
                    anchor: text.len() as i32,
                    ..TextInputState::default()
                },
                edits: Vec::new(),
                resets: 0,
                activations: 0,
                deactivations: 0,
            }
        }
    }

    impl TextInputClient for MockClient {
        fn text_input_state(&self) -> TextInputState {
            self.state.clone()
        }

        fn text_input_apply_edit(&mut self, edit: &TextInputEdit) {
            if edit.has_commit_text {
                self.state.surrounding_text.push_str(&edit.commit_text);
                self.state.cursor = self.state.surrounding_text.len() as i32;
                self.state.anchor = self.state.cursor;
            }
            self.edits.push(edit.clone());
        }

        fn text_input_reset_preedit(&mut self) {
            self.resets += 1;
        }

        fn text_input_activated(&mut self) {
            self.activations += 1;
        }

        fn text_input_deactivated(&mut self) {
            self.deactivations += 1;
        }
    }

    #[test]
    fn enables_deduplicates_commits_and_handles_done_lifecycle() {
        let mut service = TextInputService::new();
        assert!(!service.is_available());
        assert!(service.bind(SeatId(1), 2));
        assert!(service.is_available());

        let surface = SurfaceId(10);
        let client_id = TextInputClientId(1);
        let mut client = MockClient::new("hi");

        service.set_focused_client(surface, client_id, &mut client, None, false, None);
        assert_eq!(client.activations, 1);
        assert!(!service.is_enabled());
        assert!(service.take_requests().is_empty());

        service.handle_enter(surface, Some(&client));
        assert!(service.is_enabled());
        assert_eq!(service.commit_serial(), 1);
        let reqs = service.take_requests();
        assert!(matches!(
            reqs.first(),
            Some(TextInputProtocolRequest::Enable)
        ));
        assert!(
            reqs.contains(&TextInputProtocolRequest::SetSurroundingText {
                text: "hi".to_owned(),
                cursor: 2,
                anchor: 2,
            })
        );

        service.notify_client_state_changed(client_id, &client, TextInputChangeCause::Other);
        assert!(service.take_requests().is_empty());

        service.handle_preedit_string(Some("ko"), 0, 2);
        service.handle_commit_string(Some("!"));
        service.handle_delete_surrounding_text(1, 0);
        service.handle_action(TEXT_INPUT_ACTION_SUBMIT);
        service.handle_done(1, Some(&mut client));

        assert_eq!(client.edits.len(), 1);
        assert!(client.edits[0].has_preedit);
        assert_eq!(client.edits[0].preedit_text, "ko");
        assert!(client.edits[0].has_commit_text);
        assert_eq!(client.edits[0].commit_text, "!");
        assert!(client.edits[0].has_delete);
        assert_eq!(client.edits[0].delete_before_length, 1);
        assert!(client.edits[0].submit);
        assert_eq!(service.commit_serial(), 2);
        let after_done = service.take_requests();
        assert!(
            after_done.contains(&TextInputProtocolRequest::SetTextChangeCause(
                TextInputChangeCause::InputMethod
            ))
        );

        service.handle_leave(surface, Some(&mut client));
        assert!(!service.is_enabled());
        assert_eq!(client.resets, 1);
    }

    #[test]
    fn keyboard_focus_parent_activation_and_transfer_work() {
        let mut service = TextInputService::new();
        service.bind(SeatId(1), 1);

        let popup = SurfaceId(20);
        let parent = SurfaceId(10);
        let id1 = TextInputClientId(1);
        let id2 = TextInputClientId(2);
        let mut c1 = MockClient::new("a");
        let mut c2 = MockClient::new("b");

        service.set_focused_client(popup, id1, &mut c1, None, true, Some(parent));
        assert!(!service.is_enabled());

        service.on_keyboard_focus_surface(parent, true, Some(&c1));
        assert!(service.is_enabled());
        assert!(!service.transfer_focused_client(popup, id1, id2, &mut c1, &mut c2));

        let serial = service.commit_serial();
        service.handle_commit_string(Some("x"));
        service.handle_done_with(serial, |svc, edit| {
            assert_eq!(edit.commit_text, "x");
            assert!(svc.transfer_focused_client(popup, id1, id2, &mut c1, &mut c2));
            c2.text_input_apply_edit(edit);
            Some(c2.text_input_state())
        });
        assert_eq!(service.active_client_id(), Some(id2));
        assert_eq!(c1.deactivations, 1);
        assert_eq!(c2.activations, 1);
        assert_eq!(c2.state.surrounding_text, "bx");
    }

    #[test]
    fn omits_surrounding_text_above_protocol_limit_and_sets_password_hints() {
        let mut state = TextInputState {
            surrounding_text: "a".repeat(MAX_SURROUNDING_TEXT_BYTES + 1),
            purpose: TextInputPurpose::Password,
            sensitive_data: true,
            hidden_text: true,
            preedit_visible: true,
            ..TextInputState::default()
        };
        assert!(!state_can_send_surrounding_text(&state));
        let hint_v1 = content_hint_for(&state, 1);
        let hint_v2 = content_hint_for(&state, 2);
        assert_eq!(
            hint_v2 & CONTENT_HINT_PREEDIT_SHOWN,
            CONTENT_HINT_PREEDIT_SHOWN
        );
        assert_eq!(hint_v1 & CONTENT_HINT_PREEDIT_SHOWN, 0);
        assert_eq!(
            content_purpose_for(state.purpose),
            WireContentPurpose::Password as u32
        );

        state.surrounding_text.truncate(MAX_SURROUNDING_TEXT_BYTES);
        assert!(state_can_send_surrounding_text(&state));
    }
}
