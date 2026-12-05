use bitflags::bitflags;

bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Anchor: u32 {
        const TOP = 1;
        const BOTTOM = 2;
        const LEFT = 4;
        const RIGHT = 8;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerRole {
    Background,
    Bottom,
    Top,
    Overlay,
    OverlayPassthrough,
    Toplevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardMode {
    None,
    Exclusive,
    OnDemand,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceSpec {
    pub id: String,
    pub namespace: String,
    pub role: LayerRole,
    pub anchor: Anchor,
    pub width: u32,
    pub height: u32,
    pub exclusive_zone: i32,
    pub margins: (i32, i32, i32, i32),
    pub keyboard_mode: KeyboardMode,
    pub input_rect: Option<(i32, i32, i32, i32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceSpecError {
    EmptyId,
    InvalidNamespace,
    InvalidAnchors,
    InvalidSize,
    InvalidExclusiveZone,
}

impl Default for SurfaceSpec {
    fn default() -> Self {
        Self {
            id: String::new(),
            namespace: String::new(),
            role: LayerRole::Top,
            anchor: Anchor::empty(),
            width: 1,
            height: 1,
            exclusive_zone: 0,
            margins: (0, 0, 0, 0),
            keyboard_mode: KeyboardMode::None,
            input_rect: None,
        }
    }
}

impl SurfaceSpec {
    pub fn validate(&self) -> Result<(), SurfaceSpecError> {
        if self.id.trim().is_empty() {
            return Err(SurfaceSpecError::EmptyId);
        }
        if self.namespace.is_empty() || self.namespace.contains('\0') {
            return Err(SurfaceSpecError::InvalidNamespace);
        }
        if self.role == LayerRole::Toplevel {
            if self.width == 0 || self.height == 0 {
                return Err(SurfaceSpecError::InvalidSize);
            }
            return Ok(());
        }
        if self.anchor.contains(Anchor::TOP | Anchor::BOTTOM)
            && self.anchor.contains(Anchor::LEFT | Anchor::RIGHT)
        {
            return Err(SurfaceSpecError::InvalidAnchors);
        }
        if (self.width == 0 && !self.anchor.contains(Anchor::LEFT | Anchor::RIGHT))
            || (self.height == 0 && !self.anchor.contains(Anchor::TOP | Anchor::BOTTOM))
        {
            return Err(SurfaceSpecError::InvalidSize);
        }
        if self.exclusive_zone < -1 {
            return Err(SurfaceSpecError::InvalidExclusiveZone);
        }
        Ok(())
    }

    pub fn clamped_geometry(&self, width: u32, height: u32) -> (u32, u32) {
        let clamp = |requested: u32, actual: u32| {
            let value = if requested == 0 { actual } else { requested };
            value.clamp(1, 16384)
        };
        (clamp(self.width, width), clamp(self.height, height))
    }
}
