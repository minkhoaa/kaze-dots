use kaze_ui::input::InputEvent;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PanelId {
    Launcher,
    ControlCenter,
    Calendar,
    Notifications,
    Clipboard,
    Switcher,
    Overview,
    Custom(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelContext {
    pub output: Option<String>,
    pub transient: bool,
    pub page: Option<String>,
    pub anchor_x: Option<f32>,
    pub anchor_y: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct PanelManager {
    active: Option<PanelId>,
    context: PanelContext,
}

impl PanelManager {
    pub fn active(&self) -> Option<&PanelId> {
        self.active.as_ref()
    }
    pub fn context(&self) -> &PanelContext {
        &self.context
    }
    pub fn set_page(&mut self, page: Option<String>) {
        self.context.page = page;
    }
    pub fn open(&mut self, id: PanelId) -> Option<PanelId> {
        self.context = PanelContext::default();
        self.active.replace(id)
    }
    pub fn open_with_context(&mut self, id: PanelId, context: PanelContext) -> Option<PanelId> {
        self.context = context;
        self.active.replace(id)
    }
    pub fn close(&mut self) -> Option<PanelId> {
        self.context = PanelContext::default();
        self.active.take()
    }
    pub fn toggle(&mut self, id: PanelId) -> bool {
        if self.active.as_ref() == Some(&id) {
            self.close();
            false
        } else {
            self.open(id);
            true
        }
    }
    pub fn toggle_with_context(&mut self, id: PanelId, context: PanelContext) -> bool {
        if self.active.as_ref() == Some(&id) && self.context.page == context.page {
            self.close();
            false
        } else {
            self.open_with_context(id, context);
            true
        }
    }
    pub fn compute_anchored_margins(
        anchor_x: Option<f32>,
        panel_w: u32,
        monitor_w: u32,
        top_offset: i32,
    ) -> (i32, i32, i32, i32) {
        let max_left = (monitor_w as i64 - panel_w as i64 - 12).max(12) as f32;
        let desired = anchor_x.unwrap_or(12.0 + panel_w as f32 * 0.5) - panel_w as f32 * 0.5;
        let left = if desired.is_finite() {
            desired.clamp(12.0, max_left).round() as i32
        } else {
            12
        };
        (top_offset, 0, 0, left)
    }
    pub fn dispatch(&mut self, event: &InputEvent) -> bool {
        if matches!(event, InputEvent::KeyPress { key, .. } if key == "Escape")
            && self.active.is_some()
        {
            self.close();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PanelContext, PanelId, PanelManager};

    #[test]
    fn page_toggle_closes_same_page_and_switches_other_pages() {
        let mut manager = PanelManager::default();
        let audio = PanelContext {
            page: Some("audio".into()),
            ..PanelContext::default()
        };
        assert!(manager.toggle_with_context(PanelId::ControlCenter, audio.clone()));
        assert!(!manager.toggle_with_context(PanelId::ControlCenter, audio));
        let network = PanelContext {
            page: Some("network".into()),
            ..PanelContext::default()
        };
        assert!(manager.toggle_with_context(PanelId::ControlCenter, network.clone()));
        assert_eq!(manager.context().page, network.page);
        assert_eq!(manager.active(), Some(&PanelId::ControlCenter));
    }

    #[test]
    fn anchored_margin_clamps_to_monitor_edges() {
        assert_eq!(
            PanelManager::compute_anchored_margins(Some(0.0), 200, 500, 7),
            (7, 0, 0, 12)
        );
        assert_eq!(
            PanelManager::compute_anchored_margins(Some(500.0), 200, 500, 7),
            (7, 0, 0, 288)
        );
        assert_eq!(
            PanelManager::compute_anchored_margins(None, 600, 500, 0),
            (0, 0, 0, 12)
        );
    }
}
