use crate::geometry::Rect;
use crate::palette::Palette;
use kaze_theme::color::RgbaColor;

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    FillRect {
        rect: Rect,
        color: RgbaColor,
        radius: f32,
    },
    StrokeRect {
        rect: Rect,
        color: RgbaColor,
        width: f32,
        radius: f32,
    },
    Shadow {
        rect: Rect,
        color: RgbaColor,
        blur: f32,
        offset_x: f32,
        offset_y: f32,
    },
    Text {
        origin: crate::geometry::Point,
        text: String,
        color: RgbaColor,
        size: f32,
    },
    Icon {
        rect: Rect,
        name: String,
        color: RgbaColor,
    },
    Image {
        rect: Rect,
        source: String,
    },
    TintedImage {
        rect: Rect,
        source: String,
        tint: RgbaColor,
    },
    ClipPush(Rect),
    ClipPop,
    OpacityPush(f32),
    OpacityPop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitRegion {
    pub id: String,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub commands: Vec<DrawCommand>,
    pub hit_regions: Vec<HitRegion>,
}

impl DrawList {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push_hit(&mut self, id: impl Into<String>, rect: Rect) {
        self.hit_regions.push(HitRegion {
            id: id.into(),
            rect,
        });
    }
    pub fn hit_test(&self, x: f32, y: f32) -> Option<&str> {
        self.hit_regions
            .iter()
            .rev()
            .find(|region| {
                x >= region.rect.x
                    && y >= region.rect.y
                    && x < region.rect.x + region.rect.width
                    && y < region.rect.y + region.rect.height
            })
            .map(|region| region.id.as_str())
    }
    pub fn push_pill(
        &mut self,
        rect: Rect,
        radius: f32,
        fill: RgbaColor,
        border: Option<RgbaColor>,
    ) {
        self.push(DrawCommand::FillRect {
            rect,
            color: fill,
            radius,
        });
        if let Some(color) = border {
            self.push(DrawCommand::StrokeRect {
                rect,
                color,
                width: 1.0,
                radius,
            });
        }
    }
    pub fn push_kds_panel(&mut self, rect: Rect, radius: f32, palette: &Palette, glass_alpha: f32) {
        self.push(DrawCommand::Shadow {
            rect,
            color: Palette::with_alpha(palette.shadow, 0.45),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        self.push(DrawCommand::FillRect {
            rect,
            color: Palette::with_alpha(palette.surface, glass_alpha),
            radius,
        });
        self.push(DrawCommand::StrokeRect {
            rect,
            color: palette.outline_variant,
            width: 1.0,
            radius,
        });
    }
    pub fn push_kds_card(&mut self, rect: Rect, radius: f32, fill: RgbaColor, border: RgbaColor) {
        self.push(DrawCommand::FillRect {
            rect,
            color: fill,
            radius,
        });
        self.push(DrawCommand::StrokeRect {
            rect,
            color: border,
            width: 1.0,
            radius,
        });
    }
    pub fn push_kds_slider(
        &mut self,
        rect: Rect,
        fraction: f32,
        track_color: RgbaColor,
        fill_color: RgbaColor,
        thumb_color: RgbaColor,
    ) {
        let center_y = rect.y + rect.height * 0.5;
        let track = Rect {
            y: center_y - 2.0,
            height: 4.0,
            ..rect
        };
        self.push(DrawCommand::FillRect {
            rect: track,
            color: track_color,
            radius: 2.0,
        });
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.push(DrawCommand::FillRect {
            rect: Rect {
                width: rect.width * fraction,
                ..track
            },
            color: fill_color,
            radius: 2.0,
        });
        let diameter = 12.0;
        let center_x = rect.x + rect.width * fraction;
        self.push(DrawCommand::FillRect {
            rect: Rect {
                x: center_x - diameter * 0.5,
                y: center_y - diameter * 0.5,
                width: diameter,
                height: diameter,
            },
            color: thumb_color,
            radius: 6.0,
        });
    }
    pub fn push_kds_toggle(&mut self, rect: Rect, active: bool, palette: &Palette) {
        let height = rect.height.max(0.0);
        let radius = height * 0.5;
        let fill = if active {
            palette.primary
        } else {
            palette.surface_container_highest
        };
        self.push(DrawCommand::FillRect {
            rect,
            color: fill,
            radius,
        });
        if !active {
            self.push(DrawCommand::StrokeRect {
                rect,
                color: palette.outline_variant,
                width: 1.0,
                radius,
            });
        }
        let diameter = (height - 6.0).max(0.0);
        let thumb_x = if active {
            rect.x + rect.width - diameter - 3.0
        } else {
            rect.x + 3.0
        };
        self.push(DrawCommand::FillRect {
            rect: Rect {
                x: thumb_x,
                y: rect.y + (height - diameter) * 0.5,
                width: diameter,
                height: diameter,
            },
            color: palette.on_primary,
            radius: diameter * 0.5,
        });
    }
    pub fn push_hairline(&mut self, rect: Rect, color: RgbaColor) {
        self.push(DrawCommand::FillRect {
            rect: Rect {
                height: 1.0,
                ..rect
            },
            color,
            radius: 0.0,
        });
    }
    pub fn push(&mut self, command: DrawCommand) {
        self.commands.push(command);
    }
    pub fn is_well_formed(&self) -> bool {
        let mut clips = 0_i32;
        let mut opacity = 0_i32;
        for command in &self.commands {
            match command {
                DrawCommand::ClipPush(_) => clips += 1,
                DrawCommand::ClipPop => {
                    clips -= 1;
                    if clips < 0 {
                        return false;
                    }
                }
                DrawCommand::OpacityPush(_) => opacity += 1,
                DrawCommand::OpacityPop => {
                    opacity -= 1;
                    if opacity < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
        clips == 0 && opacity == 0
    }
}
