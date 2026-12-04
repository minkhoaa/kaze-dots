use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ContentHint, ContentPurpose, ZwpTextInputV3,
};

use super::*;
use crate::core_wl::text_input_service::{TextInputProtocolRequest, TextInputService};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TextInputEvent {
    Enter(SurfaceId),
    Leave(SurfaceId),
    Preedit(Option<String>, i32, i32),
    Commit(Option<String>),
    Delete(u32, u32),
    Action(u32, u32),
    Language(String),
    Done(u32),
}

#[derive(Default)]
pub(super) struct TextInputWire {
    proxy: Option<ZwpTextInputV3>,
    seat: Option<WlSeat>,
    events: VecDeque<TextInputEvent>,
}

impl TextInputWire {
    pub(super) fn release(&mut self) {
        if let Some(input) = self.proxy.take().filter(Proxy::is_alive) {
            input.destroy();
        }
        self.seat = None;
        self.events.clear();
    }
}

impl WaylandConnection {
    pub fn bind_text_input(&mut self, service: &mut TextInputService) -> bool {
        let (Some(manager), Some(seat), Some(queue), Some(seat_id)) = (
            &self.wire.globals.text_input_manager,
            &self.wire.globals.seat,
            self.queue_handle(),
            self.seat_id(),
        ) else {
            return false;
        };
        if self.wire.text_input.seat.as_ref() != Some(seat)
            || self
                .wire
                .text_input
                .proxy
                .as_ref()
                .is_none_or(|input| !input.is_alive())
        {
            self.wire.text_input.release();
            self.wire.text_input.proxy = Some(manager.get_text_input(seat, &queue, ()));
            self.wire.text_input.seat = Some(seat.clone());
        }
        self.wire
            .text_input
            .proxy
            .as_ref()
            .is_some_and(|input| service.bind(seat_id, input.version()))
    }

    pub fn take_text_input_events(&mut self) -> impl Iterator<Item = TextInputEvent> + '_ {
        self.wire.text_input.events.drain(..)
    }

    pub fn wire_text_input_requests(
        &self,
        requests: impl IntoIterator<Item = TextInputProtocolRequest>,
    ) -> bool {
        let Some(proxy) = self
            .wire
            .text_input
            .proxy
            .as_ref()
            .filter(|proxy| proxy.is_alive())
        else {
            return false;
        };
        for request in requests {
            use TextInputProtocolRequest::*;
            match request {
                Enable => proxy.enable(),
                Disable => proxy.disable(),
                SetSurroundingText {
                    text,
                    cursor,
                    anchor,
                } if !text.contains('\0') => proxy.set_surrounding_text(text, cursor, anchor),
                SetSurroundingText { .. } => {}
                SetContentType { hint, purpose } => proxy.set_content_type(
                    ContentHint::from_bits_truncate(hint),
                    ContentPurpose::try_from(purpose).unwrap_or(ContentPurpose::Normal),
                ),
                SetTextChangeCause(cause) => proxy.set_text_change_cause(cause.to_wire()),
                SetCursorRectangle {
                    x,
                    y,
                    width,
                    height,
                } => proxy.set_cursor_rectangle(x, y, width, height),
                Commit { .. } => proxy.commit(),
                SurfaceCommit(surface) => {
                    if let Some(surface) = self.live_surface(surface) {
                        surface.commit();
                    }
                }
            }
        }
        true
    }
}

impl Dispatch<ZwpTextInputV3, ()> for WaylandConnection {
    fn event(
        state: &mut Self,
        proxy: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.wire.text_input.proxy.as_ref() != Some(proxy) {
            return;
        }
        use zwp_text_input_v3::Event::*;
        let event = match event {
            Enter { surface } => state
                .wire
                .surface_ids
                .get(&surface.id())
                .copied()
                .map(TextInputEvent::Enter),
            Leave { surface } => state
                .wire
                .surface_ids
                .get(&surface.id())
                .copied()
                .map(TextInputEvent::Leave),
            PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => Some(TextInputEvent::Preedit(text, cursor_begin, cursor_end)),
            CommitString { text } => Some(TextInputEvent::Commit(text)),
            DeleteSurroundingText {
                before_length,
                after_length,
            } => Some(TextInputEvent::Delete(before_length, after_length)),
            Done { serial } => Some(TextInputEvent::Done(serial)),
            Action { action, serial } => Some(TextInputEvent::Action(action.into(), serial)),
            Language { language } => Some(TextInputEvent::Language(language)),
            _ => None,
        };
        if let Some(event) = event {
            state.wire.text_input.events.push_back(event);
        }
    }
}
