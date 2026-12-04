use crate::{
    annotation_document::{AnnotationPoint as Point, AnnotationRect as Rect},
    screenshot_geometry::LogicalRect,
    screenshot_region_gesture::{
        region_press_gesture, DragMode, RegionDrag, RegionPress, REGION_HANDLE_MARGIN,
    },
};
use kaze_wayland::core_wl::wayland_connection::OutputId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConfirmAction {
    #[default]
    Default,
    ForceClipboard,
    ForceSave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionOutcome {
    Selected(LogicalRect, ConfirmAction),
    Fullscreen(OutputId),
    Cancelled(Option<LogicalRect>),
}

pub trait RegionPresentation {
    fn update(&mut self, selection: Option<Rect>, confirming: bool, gesture: DragMode);
}

pub struct ScreenshotRegionOverlay {
    desktop: Rect,
    selection: Option<Rect>,
    drag: Option<RegionDrag>,
    require_confirmation: bool,
    fullscreen: bool,
    active: bool,
}

impl ScreenshotRegionOverlay {
    pub fn new(
        desktop: LogicalRect,
        remembered: Option<LogicalRect>,
        require_confirmation: bool,
        fullscreen: bool,
    ) -> Self {
        Self {
            desktop: desktop.as_rect(),
            selection: remembered
                .and_then(|r| r.intersection(desktop))
                .map(LogicalRect::as_rect),
            drag: None,
            require_confirmation,
            fullscreen,
            active: desktop.width > 0 && desktop.height > 0,
        }
    }
    pub fn present(&self, presentation: &mut impl RegionPresentation) {
        presentation.update(
            self.selection,
            self.confirming(),
            self.drag.map_or(DragMode::None, |d| d.mode),
        );
    }
    pub fn confirming(&self) -> bool {
        self.active && self.drag.is_none() && self.valid_selection().is_some() && !self.fullscreen
    }
    pub fn valid_selection(&self) -> Option<LogicalRect> {
        let r = self.selection?;
        let x = r.x.floor() as i32;
        let y = r.y.floor() as i32;
        (r.width >= 2.0 && r.height >= 2.0).then_some(LogicalRect {
            x,
            y,
            width: (r.right().ceil() as i32).saturating_sub(x),
            height: (r.bottom().ceil() as i32).saturating_sub(y),
        })
    }
    pub fn press(
        &mut self,
        p: Point,
        output: OutputId,
        right_button: bool,
        modifier_mode: bool,
        modifier_held: bool,
    ) -> Option<RegionOutcome> {
        if !self.active || !p.finite() || self.drag.is_some() {
            return None;
        }
        if self.fullscreen {
            if right_button {
                return self.cancel();
            }
            self.active = false;
            return Some(RegionOutcome::Fullscreen(output));
        }
        let p = Point::new(
            p.x.clamp(self.desktop.x, self.desktop.right()),
            p.y.clamp(self.desktop.y, self.desktop.bottom()),
        );
        let mode = region_press_gesture(RegionPress {
            selection: self.confirming().then_some(self.selection).flatten(),
            modifier_mode,
            modifier_held,
            right_button,
            point: p,
            margin: REGION_HANDLE_MARGIN,
        });
        if mode != DragMode::None {
            self.drag = Some(RegionDrag {
                mode,
                start: p,
                original: self.selection.unwrap_or_default(),
            });
            self.motion(p);
        }
        None
    }
    pub fn motion(&mut self, p: Point) {
        if let Some(drag) = self.drag.filter(|_| p.finite()) {
            self.selection = Some(drag.update(p, self.desktop));
        }
    }
    pub fn release(&mut self) -> Option<RegionOutcome> {
        self.drag.take()?;
        if self.require_confirmation {
            None
        } else {
            self.confirm(ConfirmAction::Default)
        }
    }
    pub fn select_all(&mut self) -> Option<RegionOutcome> {
        if !self.active || self.fullscreen {
            return None;
        }
        self.drag = None;
        self.selection = Some(self.desktop);
        if self.require_confirmation {
            None
        } else {
            self.confirm(ConfirmAction::Default)
        }
    }
    pub fn confirm(&mut self, action: ConfirmAction) -> Option<RegionOutcome> {
        if !self.confirming() {
            return None;
        }
        let r = self.valid_selection()?;
        self.active = false;
        Some(RegionOutcome::Selected(r, action))
    }
    pub fn cancel(&mut self) -> Option<RegionOutcome> {
        if !self.active {
            return None;
        }
        self.drag = None;
        self.active = false;
        Some(RegionOutcome::Cancelled(self.valid_selection()))
    }
}
