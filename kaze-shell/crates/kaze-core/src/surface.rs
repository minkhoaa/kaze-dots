use bitflags::bitflags;
use std::sync::Arc;

pub const SETTINGS_SURFACE: &str = "kaze-settings";
pub const GREETER_SURFACE: &str = "kaze-greeter";
pub const CANVAS_EDIT_PREFIX: &str = "canvas:edit:";
pub const PICKER_CURSOR_GUARD_PREFIX: &str = "picker:cursor-guard:";

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Anchor: u8 {
        const TOP    = 0b0001;
        const BOTTOM = 0b0010;
        const LEFT   = 0b0100;
        const RIGHT  = 0b1000;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layer {
    Background,
    Bottom,
    #[default]
    Top,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyboardMode {
    #[default]
    None,
    OnDemand,
    Exclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EdgeInsets {
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub left: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        if !s.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        match s.len() {
            6 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                Some(Self { r, g, b, a: 255 })
            }
            8 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                let a = u8::from_str_radix(&s[6..8], 16).ok()?;
                Some(Self { r, g, b, a })
            }
            _ => None,
        }
    }

    pub fn from_hex_or(hex: &str, fallback: Self) -> Self {
        Self::from_hex(hex).unwrap_or(fallback)
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        let clamped = opacity.clamp(0.0, 1.0);
        Self {
            a: (f32::from(self.a) * clamped).round() as u8,
            ..self
        }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Self::rgba(
            mix(self.r, other.r),
            mix(self.g, other.g),
            mix(self.b, other.b),
            mix(self.a, other.a),
        )
    }

    /// Source-over state layer, including the coverage of a translucent base.
    pub fn blend_over(self, overlay: Self, alpha: f32) -> Self {
        let over = f32::from(overlay.a) / 255.0 * alpha.clamp(0.0, 1.0);
        let out = over + f32::from(self.a) / 255.0 * (1.0 - over);
        if out == 0.0 {
            return Self::TRANSPARENT;
        }
        Self {
            a: (out * 255.0).round() as u8,
            ..self.lerp(overlay, over / out)
        }
    }

    pub fn to_hex_rgb(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn to_hex_bare(self) -> String {
        format!("{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn to_hypr_rgba(self) -> String {
        format!(
            "rgba({:02x}{:02x}{:02x}{:02x})",
            self.r, self.g, self.b, self.a
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CornerRadii {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl CornerRadii {
    pub const fn uniform(radius: f32) -> Self {
        Self {
            tl: radius,
            tr: radius,
            br: radius,
            bl: radius,
        }
    }

    pub fn map(self, f: impl Fn(f32) -> f32) -> Self {
        Self {
            tl: f(self.tl),
            tr: f(self.tr),
            br: f(self.br),
            bl: f(self.bl),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontWeight {
    #[default]
    Regular,
    Medium,
    Bold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Display,
    Wifi,
    Ethernet,
    WifiOff,
    Volume,
    VolumeMuted,
    MicMuted,
    Battery,
    BatteryCharging,
    Brightness,
    Bell,
    BellOff,
    Play,
    Pause,
    Prev,
    Next,
    Record,
    Cast,
    Close,
    Check,
    Bluetooth,
    NightLight,
    Caffeine,
    ThemeMode,
    Sliders,
    Lock,
    Suspend,
    Hibernate,
    Logout,
    Reboot,
    Uefi,
    PowerOff,
    FileText,
    Photo,
    Settings,
    Layout,
    Calendar,
    Weather,
    Cpu,
    Clock,
    Keyboard,
    LockKey,
    Camera,
    Clipboard,
    ColorPicker,
    Search,
    Windows,
    Shield,
    PowerProfile,
    Music,
    Plus,
    Undo,
    Redo,
    Trash,
    Pin,
    Vpn,
    Refresh,
    FlipH,
    FlipV,
    Rotate,
    Grid,
    SelectTool,
    ArrowOutward,
    Rectangle,
    Circle,
    HorizontalRule,
    Pen,
    Highlighter,
    TextStyle,
    Blur,
    Pixelate,
    NumberedList,
    Crop,
    FitScreen,
    PaintBucket,
    ContentCopy,
    Save,
    ChevronLeft,
    ChevronRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerPos {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesignInputPaint {
    pub rect: Rect,
    pub text: String,
    pub preedit: String,
    pub cursor_byte: usize,
    pub selection: Option<(usize, usize)>,
    pub placeholder: String,
    pub password: bool,
    pub focused: bool,
    pub color: Color,
    pub preedit_color: Color,
    pub selection_color: Color,
    pub placeholder_color: Color,
    pub style: crate::design::TypeStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DesignPaint {
    Frame {
        rect: Rect,
        radii: CornerRadii,
        fill: Color,
        border: Color,
        border_pixels: u8,
        specular: Color,
    },
    Hairline {
        rect: Rect,
        vertical: bool,
        color: Color,
    },
    Text {
        rect: Rect,
        text: String,
        color: Color,
        style: crate::design::TypeStyle,
        align: TextAlign,
        max_lines: u8,
    },
    Icon {
        rect: Rect,
        kind: IconKind,
        color: Color,
        filled: bool,
        level: Option<u8>,
    },
    Input(Box<DesignInputPaint>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PaintCmd {
    Design(DesignPaint),
    RoundedRect {
        rect: Rect,
        radius: f32,
        fill: Option<Color>,
        stroke: Option<Color>,
        stroke_width: f32,
    },
    RoundedRectEx {
        rect: Rect,
        radii: CornerRadii,
        fill: Option<Color>,
        stroke: Option<Color>,
        stroke_width: f32,
    },
    /// Gradient endpoints use logical surface coordinates.
    GradientRect {
        rect: Rect,
        radii: CornerRadii,
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<(f32, Color)>,
        stroke: Option<Color>,
        stroke_width: f32,
    },
    Shadow {
        rect: Rect,
        radii: CornerRadii,
        blur_radius: f32,
        offset_y: f32,
        color: Color,
    },
    ClipPush {
        rect: Rect,
        radii: CornerRadii,
    },
    ClipPop,
    /// Hardware-notch pill flushed to the top edge with concave upper ear flares.
    NotchPill {
        rect: Rect,
        bottom_radius: f32,
        flare_radius: f32,
        fill: Color,
        stroke: Option<Color>,
        stroke_width: f32,
        specular: Color,
    },
    Circle {
        cx: f32,
        cy: f32,
        radius: f32,
        fill: Color,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Color,
        width: f32,
    },
    /// Fast ASCII/numeric text rendered via `ab_glyph` + `memmap2` (zero cosmic-text overhead at T0).
    Text {
        rect: Rect,
        text: String,
        color: Color,
        size: f32,
        bold: bool,
        align: TextAlign,
    },
    /// Monospace-aligned digits (`tnum`) so changing clocks/meters never shift adjacent widgets.
    TabularText {
        rect: Rect,
        text: String,
        color: Color,
        size: f32,
        bold: bool,
        align: TextAlign,
    },
    /// Shaped Unicode text (Vietnamese diacritics + Color Emoji + font fallback) via lazy `cosmic-text`.
    RichText {
        rect: Rect,
        text: String,
        color: Color,
        size: f32,
        bold: bool,
        align: TextAlign,
        max_lines: u8,
    },
    UiText {
        rect: Rect,
        text: String,
        color: Color,
        size: f32,
        weight: FontWeight,
        align: TextAlign,
        max_lines: u8,
        ellipsize: bool,
        mono: bool,
    },
    MonitorIcon {
        rect: Rect,
        color: Color,
        stroke_width: f32,
    },
    Icon {
        rect: Rect,
        kind: IconKind,
        color: Color,
        stroke_width: f32,
        level: Option<u8>,
    },
    FilledIcon {
        rect: Rect,
        kind: IconKind,
        color: Color,
        level: Option<u8>,
    },
    /// Raster or SVG desktop/theme icon resolved and decoded lazily by `kaze-ui`.
    /// Cached only while visible; evicted in `trim_render_memory()` for zero T0 overhead.
    ThemeIcon {
        rect: Rect,
        name: String,
        fallback_color: Color,
        fallback_kind: Option<IconKind>,
        saturation: f32,
        colorize: Option<Color>,
        shadow: bool,
    },
    /// Premultiplied RGBA raster image (SNI tray icons, thumbnails).
    Image {
        rect: Rect,
        width: u32,
        height: u32,
        rgba_premul: Arc<[u8]>,
    },
    /// Styled raster image with saturation, theme colorization, shadow, opacity, and 2D transform.
    StyledImage {
        rect: Rect,
        width: u32,
        height: u32,
        rgba_premul: Arc<[u8]>,
        saturation: f32,
        colorize: Option<Color>,
        shadow: bool,
        opacity: f32,
        rotation_deg: f32,
        flip_x: bool,
        flip_y: bool,
    },
    /// Offscreen child paint list in local coordinates, transformed about its center.
    TransformedGroup {
        rect: Rect,
        scale: f32,
        rotation_deg: f32,
        flip_x: bool,
        flip_y: bool,
        opacity: f32,
        commands: Vec<PaintCmd>,
    },
    /// Concave bezel corner cut-out for Screen Corners.
    ConcaveCorner {
        corner: CornerPos,
        radius: f32,
        color: Color,
    },
    /// Polyline / polygon stroke or fill for audio waves, sparklines, and SVG paths.
    Polyline {
        points: Vec<(f32, f32)>,
        color: Color,
        width: f32,
        closed: bool,
        fill: Option<Color>,
    },
    /// Circular arc stroke for gauges, rings, and dials.
    Arc {
        cx: f32,
        cy: f32,
        radius: f32,
        start_deg: f32,
        sweep_deg: f32,
        color: Color,
        width: f32,
    },
    /// Full BiDi/RTL + grapheme-aware text input widget with selection, preedit underline, and caret.
    TextInputField {
        rect: Rect,
        text: String,
        preedit: String,
        cursor_byte: usize,
        selection: Option<(usize, usize)>,
        placeholder: String,
        password_mode: bool,
        color: Color,
        preedit_color: Color,
        selection_color: Color,
        placeholder_color: Color,
        size: f32,
    },
}

impl PaintCmd {
    pub fn theme_icon(
        rect: Rect,
        name: impl Into<String>,
        fallback_color: Color,
        fallback_kind: Option<IconKind>,
    ) -> Self {
        Self::ThemeIcon {
            rect,
            name: name.into(),
            fallback_color,
            fallback_kind,
            saturation: 1.0,
            colorize: None,
            shadow: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HitTarget {
    pub rect: Rect,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceSpec {
    pub id: String,
    pub namespace: String,
    pub output: Option<String>,
    pub layer: Layer,
    pub keyboard_interactivity: KeyboardMode,
    pub anchor: Anchor,
    pub exclusive_zone: i32,
    pub width: u32,
    pub height: u32,
    pub margin: EdgeInsets,
    pub corner_radius: f32,
    pub background: Color,
    pub border_color: Color,
    pub border_width: f32,
    pub commands: Vec<PaintCmd>,
    pub hit_targets: Vec<HitTarget>,
    /// When `true`, `kaze-ui` drives `SystemEvent::FrameTick` via `wl_surface.frame()`
    /// until all springs settle and flip this back to `false` (returning idle CPU to 0.00%).
    pub animating: bool,
    /// Optional explicit pointer input regions (click-through outside these rects).
    pub input_regions: Option<Vec<Rect>>,
    /// Logical cursor rectangle reported to `zwp_text_input_v3.set_cursor_rectangle` for IME popups.
    pub ime_cursor_rect: Option<Rect>,
    /// When `true`, `kaze-ui` forwards hover `PointerMotion` events for this surface.
    pub track_pointer_motion: bool,
}

impl SurfaceSpec {
    pub fn geometry_eq(&self, other: &Self) -> bool {
        self.namespace == other.namespace
            && self.output == other.output
            && self.layer == other.layer
            && self.keyboard_interactivity == other.keyboard_interactivity
            && self.anchor == other.anchor
            && self.exclusive_zone == other.exclusive_zone
            && self.width == other.width
            && self.height == other.height
            && self.margin == other.margin
            && self.input_regions == other.input_regions
    }
}
