use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VmHubTab {
    #[default]
    Instances,
    Create,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VmSizePreset {
    Tiny,
    #[default]
    Balanced,
    Dev,
    Heavy,
}

impl VmSizePreset {
    pub const ALL: [Self; 4] = [Self::Tiny, Self::Balanced, Self::Dev, Self::Heavy];

    pub fn id(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Balanced => "balanced",
            Self::Dev => "dev",
            Self::Heavy => "heavy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tiny => "1c / 512M / 8G",
            Self::Balanced => "2c / 1G / 12G",
            Self::Dev => "2c / 2G / 20G",
            Self::Heavy => "4c / 4G / 32G",
        }
    }

    pub fn cpus(self) -> u32 {
        match self {
            Self::Tiny => 1,
            Self::Balanced | Self::Dev => 2,
            Self::Heavy => 4,
        }
    }

    pub fn mem_mb(self) -> u32 {
        match self {
            Self::Tiny => 512,
            Self::Balanced => 1024,
            Self::Dev => 2048,
            Self::Heavy => 4096,
        }
    }

    pub fn disk(self) -> &'static str {
        match self {
            Self::Tiny => "8G",
            Self::Balanced => "12G",
            Self::Dev => "20G",
            Self::Heavy => "32G",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "tiny" => Some(Self::Tiny),
            "balanced" => Some(Self::Balanced),
            "dev" => Some(Self::Dev),
            "heavy" => Some(Self::Heavy),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct VmHubItem<'a> {
    pub name: &'a str,
    pub distro: &'a str,
    pub state: &'a str,
    pub ssh_port: Option<u16>,
    pub cpus: u32,
    pub mem_mb: u32,
    pub disk: &'a str,
    pub firmware: &'a str,
    pub port_forwards: &'a [&'a str],
    pub share_dir: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct VmHubSnapshotItem<'a> {
    pub tag: &'a str,
    pub date: &'a str,
    pub vm_size: &'a str,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct VmHubDistro<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub summary: &'a str,
    pub badge: &'a str,
}

pub const DEFAULT_VM_DISTROS: &[VmHubDistro<'static>] = &[
    VmHubDistro {
        id: "alpine",
        title: "Alpine Linux",
        summary: "Minimal ~180 MB image, fastest cold boot",
        badge: "Fastest",
    },
    VmHubDistro {
        id: "debian",
        title: "Debian 12",
        summary: "Bookworm cloud image, balanced & stable",
        badge: "Cloud",
    },
    VmHubDistro {
        id: "arch",
        title: "Arch Linux",
        summary: "Rolling cloud-init image with pacman",
        badge: "Rolling",
    },
    VmHubDistro {
        id: "ubuntu",
        title: "Ubuntu 24.04",
        summary: "Noble LTS cloud image, broad tooling",
        badge: "LTS",
    },
    VmHubDistro {
        id: "fedora",
        title: "Fedora Cloud",
        summary: "Modern systemd & kernel cloud base",
        badge: "Cloud",
    },
];

#[derive(Clone, Debug, Default)]
pub struct VmHubState<'a> {
    pub tab: VmHubTab,
    pub kvm_ready: bool,
    pub cli_available: bool,
    pub status_message: &'a str,
    pub items: &'a [VmHubItem<'a>],
    pub distros: &'a [VmHubDistro<'a>],
    pub armed_delete: Option<&'a str>,
    pub expanded_snapshots_vm: Option<&'a str>,
    pub snapshots_loading: bool,
    pub snapshots: &'a [VmHubSnapshotItem<'a>],
    pub armed_snapshot_delete: Option<&'a str>,
    pub selected_preset: VmSizePreset,
    pub name_query: &'a str,
    pub name_input: Option<&'a TextInput>,
    pub name_cursor: Option<usize>,
    pub now_ms: u64,
    pub scroll_offset: f32,
    pub tab_offset_x: f32,
    pub tab_fade: f32,
    pub interaction: Interaction<'a>,
}

pub fn vm_hub_drawer_height(loading: bool, snap_count: usize, scale: f32) -> f32 {
    let px = |n: f32| n * scale.max(1.0);
    let pad = px(10.0);
    let header_h = px(32.0);
    let inner_gap = px(6.0);
    let body_h = if loading || snap_count == 0 {
        px(28.0)
    } else {
        let row_h = px(34.0);
        let row_gap = px(4.0);
        snap_count as f32 * row_h + snap_count.saturating_sub(1) as f32 * row_gap
    };
    pad * 2.0 + header_h + inner_gap + body_h
}

pub fn vm_hub_instances_extent(
    item_count: usize,
    expanded_drawer: Option<(bool, usize)>,
    scale: f32,
) -> f32 {
    let px = |n: f32| n * scale.max(1.0);
    let card_h = px(78.0);
    let row_gap = px(10.0);
    let base = item_count as f32 * card_h + item_count.saturating_sub(1) as f32 * row_gap;
    if let Some((loading, count)) = expanded_drawer {
        base + px(6.0) + vm_hub_drawer_height(loading, count, scale)
    } else {
        base
    }
}

pub fn place_vm_name_caret(
    input: &mut TextInput,
    field: Rect,
    pointer: Point,
    style: &ExtraStyle,
    embedded_theme: Option<ControlTheme>,
    palette: &Palette,
    now_ms: u64,
) -> bool {
    if !field.contains(pointer) {
        return false;
    }
    let draw = Draw {
        style,
        input: Interaction::default(),
    };
    let embedded = embedded_theme.is_some();
    let theme = embedded_theme.unwrap_or_else(|| style.control_theme());
    with_exact_text(|text| {
        let mut ops = Vec::new();
        let mut hits = Vec::new();
        let mut canvas = ControlCanvas::new(&mut ops, &mut hits, palette, theme, text);
        canvas.font_family.clone_from(&style.font_family);
        if !embedded {
            canvas.text_scale = positive(style.buffer_scale);
            canvas.rtl = style.runtime.rtl;
        }
        let (bounds, _) = draw.search_field_layout(field, canvas.rtl);
        let text_style = draw.search_field_text_style(true, false);
        let mut laid_out = input.clone();
        laid_out.set_preedit("");
        laid_out.draw(
            &mut canvas,
            "",
            bounds,
            text_style,
            ControlState {
                focused: true,
                ..Default::default()
            },
            now_ms,
        );
        let pointer = Point {
            x: pointer
                .x
                .clamp(bounds.x, (right(bounds) - 0.02).max(bounds.x)),
            y: pointer.y,
        };
        if laid_out.pointer_select(&mut canvas, bounds, text_style, pointer, false, 1, now_ms) {
            input.set_preedit("");
            let cursor = laid_out.cursor();
            input.set_selection(cursor, cursor);
            true
        } else {
            false
        }
    })
}

pub fn render_vm_hub_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &VmHubState<'_>,
) -> ParitySurface {
    let panel_w = (820.0 * positive(style.ui_scale)).min(1040.0);
    let panel_h = (580.0 * positive(style.ui_scale)).min(640.0);
    render_popup(
        palette,
        style,
        panel_w,
        panel_h,
        panel_frame(style),
        |canvas, bounds| state.draw(canvas, style, bounds, false),
    )
}

#[derive(Clone, Copy)]
pub struct VmHubLayout {
    compact: bool,
    columns: usize,
}

struct PresetGrid {
    columns: usize,
    label_width: f32,
    label_above: bool,
}

impl PresetGrid {
    const GAP: f32 = 6.0;

    fn height(&self) -> f32 {
        let rows = VmSizePreset::ALL.len().div_ceil(self.columns) + usize::from(self.label_above);
        rows as f32 * Style::CONTROL_HEIGHT_SM + rows.saturating_sub(1) as f32 * Self::GAP
    }
}

impl VmHubLayout {
    fn preset_padding(self) -> f32 {
        if self.compact {
            2.0
        } else {
            Style::SPACE_SM
        }
    }

    fn preset_grid(
        self,
        panel_w: f32,
        font_scale: f32,
        family: &str,
        engine: &mut kaze_render::text::exact::ExactTextEngine,
    ) -> PresetGrid {
        let mut grid = PresetGrid {
            columns: VmSizePreset::ALL.len(),
            label_width: 44.0,
            label_above: false,
        };
        if font_scale <= 1.0 {
            return grid;
        }
        let mut measure = |text, size, weight| {
            let label = Label {
                family,
                size: size * font_scale,
                weight,
                ..Label::new(text)
            };
            engine.measure_text(&label.spec(1.0, None)).width.ceil()
        };
        grid.label_width = grid
            .label_width
            .max(measure("Size", Style::FONT_SIZE_CAPTION, 800));
        let min_w = VmSizePreset::ALL
            .into_iter()
            .map(|p| measure(p.label(), Style::FONT_SIZE_MINI, 700))
            .fold(0.0, f32::max)
            + 2.0 * self.preset_padding();
        let room = panel_w - 2.0 * Style::PANEL_PADDING;
        let inline = room - grid.label_width - Style::SPACE_SM;
        let fits = |n: usize, w: f32| n as f32 * min_w + (n - 1) as f32 * PresetGrid::GAP <= w;
        if !fits(grid.columns, inline) {
            grid.columns = if fits(2, room) { 2 } else { 1 };
            grid.label_above = !fits(grid.columns, inline);
        }
        grid
    }

    pub fn settings_preset_height(self, panel_w: f32, font_scale: f32, family: &str) -> f32 {
        if font_scale <= 1.0 {
            return Style::CONTROL_HEIGHT_SM;
        }
        with_exact_text(|engine| {
            self.preset_grid(panel_w, font_scale, family, engine)
                .height()
        })
    }

    pub fn new(width: f32, scale: f32) -> Self {
        let width = width / positive(scale);
        Self {
            compact: width < 560.0,
            columns: if width < 640.0 { 1 } else { 2 },
        }
    }

    pub fn instances_extent(self, count: usize, drawer: Option<(bool, usize)>, scale: f32) -> f32 {
        vm_hub_instances_extent(count, drawer, scale)
            + (self.card_height() - 78.0) * count as f32 * scale
    }

    fn card_height(self) -> f32 {
        if self.compact {
            114.0
        } else {
            78.0
        }
    }

    pub fn create_extent(self, count: usize, scale: f32) -> f32 {
        let rows = count.div_ceil(self.columns);
        (rows as f32 * 124.0 + rows.saturating_sub(1) as f32 * Style::SPACE_MD) * scale
    }
}

fn draw_vm_tab<'a>(
    draw: Draw<'_>,
    canvas: &mut ControlCanvas<'_>,
    bounds: Rect,
    mut button: Button<'a>,
    alternatives: &[&'a str],
) {
    let expressive = draw.expressive();
    let px = |n| {
        if expressive {
            draw.px(n)
        } else {
            canvas.theme.px(n)
        }
    };
    let regular_pad = px(Style::SPACE_MD).min(bounds.width * 0.35);
    let gap = px(Style::SPACE_XS);
    let compact_pad = px(Style::SPACE_XS).min(bounds.width * 0.35);
    let size = draw.px(Style::FONT_SIZE_CAPTION);
    let glyph = draw.px(14.0);
    let label_width = |canvas: &mut ControlCanvas<'_>, text| {
        Label {
            family: &draw.style.font_family,
            size,
            weight: 700,
            ..Label::new(text)
        }
        .measure(canvas, None)
        .width
    };

    button.glyph_size = Some(glyph);
    button.font_size = Some(size);
    let full_width = label_width(canvas, button.label);
    if full_width > bounds.width - 2.0 * regular_pad - glyph.round() - gap {
        button.leading = None;
        button.padding_x = Some(compact_pad);
        let compact_width = bounds.width - 2.0 * compact_pad;
        if full_width > compact_width {
            button.label = alternatives
                .iter()
                .copied()
                .find(|label| label_width(canvas, label) <= compact_width)
                .unwrap_or_else(|| alternatives.last().copied().unwrap_or(button.label));
        }
    }
    draw.button(canvas, button, bounds);
}

impl VmHubState<'_> {
    pub fn draw(
        &self,
        canvas: &mut ControlCanvas<'_>,
        style: &ExtraStyle,
        bounds: Rect,
        embedded: bool,
    ) {
        let state = self;
        let draw = Draw {
            style,
            input: self.interaction,
        };
        let px = |n| draw.px(n);
        let layout = VmHubLayout::new(bounds.width, style.ui_scale);
        canvas.clipped(bounds, 0.0, |canvas| {
            let pad = px(Style::PANEL_PADDING);
            let gap = px(Style::SPACE_SM);
            let inner = inset(bounds, pad, pad);
            let toolbar = px(Style::CONTROL_HEIGHT_SM);

            let mut right_edge = right(inner);
            let icon_btn = |canvas: &mut ControlCanvas<'_>,
                            edge: &mut f32,
                            id: &str,
                            glyph: &str,
                            variant: ButtonVariant| {
                let x = *edge - toolbar;
                draw.icon(
                    canvas,
                    id,
                    glyph,
                    rect(x, inner.y, toolbar, toolbar),
                    variant,
                    Style::FONT_SIZE_BODY,
                );
                *edge = x - gap;
            };
            if !embedded {
                icon_btn(canvas, &mut right_edge, "close", "x", ButtonVariant::Tonal);
            }
            icon_btn(
                canvas,
                &mut right_edge,
                "vm-doctor",
                "activity-heartbeat",
                ButtonVariant::Tonal,
            );
            icon_btn(
                canvas,
                &mut right_edge,
                "vm-refresh",
                "refresh",
                ButtonVariant::Tonal,
            );

            let tab_w = px(152.0).min((right_edge - inner.x - gap) * 0.5);
            let create_x = right_edge - tab_w;
            let inst_x = create_x - gap - tab_w;
            let inst_lbl = format!("Instances ({})", state.items.len());
            let compact_create = format!("Create ({})", state.distros.len());
            let create_lbl = format!("Quick {compact_create}");
            draw_vm_tab(
                draw,
                canvas,
                rect(inst_x, inner.y, tab_w, toolbar),
                Button {
                    leading: Some("cpu"),
                    ..Button::new(
                        "vm-tab:instances",
                        &inst_lbl,
                        if state.tab == VmHubTab::Instances {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
                &["Instances", "VMs"],
            );
            draw_vm_tab(
                draw,
                canvas,
                rect(create_x, inner.y, tab_w, toolbar),
                Button {
                    leading: Some("plus"),
                    ..Button::new(
                        "vm-tab:create",
                        &create_lbl,
                        if state.tab == VmHubTab::Create {
                            ButtonVariant::TabActive
                        } else {
                            ButtonVariant::Tonal
                        },
                    )
                },
                &[&compact_create, "Quick Create", "Create"],
            );

            let title_w = (inst_x - inner.x - gap).max(1.0);
            if title_w > px(44.0) {
                draw.label(
                    canvas,
                    if title_w < px(180.0) { "VM" } else { "Virtual Machines" },
                    Style::FONT_SIZE_TITLE,
                    700,
                    ColorRole::Primary,
                )
                .draw(canvas, rect(inner.x, inner.y, title_w, toolbar));
            }

            let sub_h = px(20.0);
            let sub_y = inner.y + toolbar + px(4.0);
            let running_count = state.items.iter().filter(|i| i.state == "running").count();
            let base_sub = if !state.cli_available {
                format!(
                    "kaze-vm CLI not found  |  {} running, {} total",
                    running_count,
                    state.items.len()
                )
            } else if state.kvm_ready {
                format!(
                    "KVM: ready  |  {} running, {} total",
                    running_count,
                    state.items.len()
                )
            } else {
                format!(
                    "KVM: unavailable (TCG)  |  {} running, {} total",
                    running_count,
                    state.items.len()
                )
            };
            let subtitle = if state.status_message.is_empty() {
                base_sub
            } else {
                format!("{base_sub}  |  {}", state.status_message)
            };
            draw.label(
                canvas,
                &subtitle,
                Style::FONT_SIZE_CAPTION,
                500,
                ColorRole::OnSurfaceVariant,
            )
            .draw(canvas, rect(inner.x, sub_y, inner.width, sub_h));

            let footer_h = px(20.0);
            let body_top = sub_y + sub_h + gap;
            let body_bottom = bottom(inner) - footer_h - px(6.0);
            let gutter = OverlayScrollbar::gutter(px(1.0));
            let view_clip = rect(
                inner.x,
                body_top,
                inner.width,
                (body_bottom - body_top).max(1.0),
            );
            let tab_opacity = (1.0 - state.tab_fade.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let draw_vm_tab = |canvas: &mut ControlCanvas<'_>| match state.tab {
                VmHubTab::Instances => {
                    let body = rect(
                        inner.x,
                        body_top,
                        inner.width,
                        (body_bottom - body_top).max(1.0),
                    );
                    if state.items.is_empty() {
                        let msg_h = px(26.0);
                        let btn_w = px(160.0);
                        let btn_h = px(Style::CONTROL_HEIGHT_SM);
                        let cy = body.y + (body.height - msg_h - gap - btn_h) * 0.45;
                        centered(draw.label(
                            canvas,
                            "No virtual machines yet",
                            Style::FONT_SIZE_BODY,
                            600,
                            ColorRole::OnSurfaceVariant,
                        ))
                        .draw(canvas, rect(body.x, cy, body.width, msg_h));
                        draw.button(
                            canvas,
                            Button {
                                leading: Some("plus"),
                                glyph_size: Some(px(14.0)),
                                font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                ..Button::new(
                                    "vm-tab:create",
                                    "Create a VM",
                                    ButtonVariant::Primary,
                                )
                            },
                            rect(
                                body.x + (body.width - btn_w) * 0.5,
                                cy + msg_h + gap,
                                btn_w,
                                btn_h,
                            ),
                        );
                    } else {
                        let card_h = px(layout.card_height());
                        let row_gap = px(10.0);
                        let drawer_gap = px(6.0);
                        let list_w = (body.width - gutter).max(1.0);
                        let has_expanded = state.items.iter().any(|it| {
                            it.state != "running" && state.expanded_snapshots_vm == Some(it.name)
                        });
                        let drawer_h = if has_expanded {
                            vm_hub_drawer_height(
                                state.snapshots_loading,
                                state.snapshots.len(),
                                style.ui_scale,
                            )
                        } else {
                            0.0
                        };
                        let extent = layout.instances_extent(
                            state.items.len(),
                            has_expanded
                                .then_some((state.snapshots_loading, state.snapshots.len())),
                            style.ui_scale,
                        );
                        draw.scroll(
                            canvas,
                            "vm-hub-scrollbar",
                            body,
                            extent,
                            state.scroll_offset,
                            |canvas, offset| {
                                let mut cursor_y = body.y - offset;
                                for item in state.items {
                                    let cy = cursor_y;
                                    let running = item.state == "running";
                                    let expanded = !running
                                        && state.expanded_snapshots_vm == Some(item.name);
                                    cursor_y += card_h + row_gap;
                                    if expanded {
                                        cursor_y += drawer_gap + drawer_h;
                                    }
                                    if cy + card_h >= body.y && cy <= bottom(body) {
                                        let card = rect(body.x, cy, list_w, card_h);
                                        let border = if running {
                                            Some((canvas.color(ColorRole::Primary), px(1.5)))
                                        } else if style.runtime.card_borders {
                                            Some((canvas.color(ColorRole::OutlineVariant), px(1.0)))
                                        } else {
                                            None
                                        };
                                        color_frame(
                                            canvas,
                                            card,
                                            if draw.expressive() {
                                                Style::RADIUS_XL
                                            } else {
                                                Style::RADIUS_LG
                                            },
                                            if running {
                                                ColorRole::SurfaceContainerHigh
                                            } else {
                                                ColorRole::SurfaceContainer
                                            },
                                            style.card_opacity,
                                            border,
                                        );
                                        let ci = inset(card, px(12.0), px(10.0));
                                        let btn_h = px(Style::CONTROL_HEIGHT_SM);
                                        let btn_gap = px(6.0);
                                        let mut act_x = right(ci);
                                        let act_y = if layout.compact {
                                            bottom(ci) - btn_h
                                        } else {
                                            ci.y + (ci.height - btn_h) * 0.5
                                        };
                                        if running {
                                            let stop_w = px(82.0);
                                            let ssh_w = px(82.0);
                                            act_x -= stop_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("player-stop"),
                                                    glyph_size: Some(px(14.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                                    padding_x: Some(px(Style::SPACE_SM)),
                                                    ..Button::new(
                                                        &format!("vm-stop:{}", item.name),
                                                        "Stop",
                                                        ButtonVariant::Danger,
                                                    )
                                                },
                                                rect(
                                                    act_x,
                                                    act_y,
                                                    stop_w,
                                                    btn_h,
                                                ),
                                            );
                                            act_x -= btn_gap + ssh_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("terminal"),
                                                    glyph_size: Some(px(14.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                                    padding_x: Some(px(Style::SPACE_SM)),
                                                    ..Button::new(
                                                        &format!("vm-ssh:{}", item.name),
                                                        "SSH",
                                                        ButtonVariant::Primary,
                                                    )
                                                },
                                                rect(
                                                    act_x,
                                                    act_y,
                                                    ssh_w,
                                                    btn_h,
                                                ),
                                            );
                                        } else {
                                            let armed = state.armed_delete == Some(item.name);
                                            let rm_w = px(86.0);
                                            let snaps_w = px(74.0);
                                            let ssh_w = px(70.0);
                                            let start_w = px(76.0);
                                            act_x -= rm_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("trash"),
                                                    glyph_size: Some(px(14.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                                    padding_x: Some(px(Style::SPACE_XS)),
                                                    ..Button::new(
                                                        &format!("vm-rm:{}", item.name),
                                                        if armed { "Confirm?" } else { "Delete" },
                                                        if armed {
                                                            ButtonVariant::Danger
                                                        } else {
                                                            ButtonVariant::Ghost
                                                        },
                                                    )
                                                },
                                                rect(
                                                    act_x,
                                                    act_y,
                                                    rm_w,
                                                    btn_h,
                                                ),
                                            );
                                            act_x -= btn_gap + snaps_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("history"),
                                                    glyph_size: Some(px(14.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                                    padding_x: Some(px(Style::SPACE_XS)),
                                                    ..Button::new(
                                                        &format!("vm-snaps:{}", item.name),
                                                        "Snaps",
                                                        if expanded {
                                                            ButtonVariant::TabActive
                                                        } else {
                                                            ButtonVariant::Tonal
                                                        },
                                                    )
                                                },
                                                rect(
                                                    act_x,
                                                    act_y,
                                                    snaps_w,
                                                    btn_h,
                                                ),
                                            );
                                            act_x -= btn_gap + ssh_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("terminal"),
                                                    glyph_size: Some(px(14.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                                    padding_x: Some(px(Style::SPACE_XS)),
                                                    ..Button::new(
                                                        &format!("vm-ssh:{}", item.name),
                                                        "SSH",
                                                        ButtonVariant::Primary,
                                                    )
                                                },
                                                rect(
                                                    act_x,
                                                    act_y,
                                                    ssh_w,
                                                    btn_h,
                                                ),
                                            );
                                            act_x -= btn_gap + start_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("play"),
                                                    glyph_size: Some(px(14.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                                    padding_x: Some(px(Style::SPACE_XS)),
                                                    ..Button::new(
                                                        &format!("vm-start:{}", item.name),
                                                        "Start",
                                                        ButtonVariant::Tonal,
                                                    )
                                                },
                                                rect(
                                                    act_x,
                                                    act_y,
                                                    start_w,
                                                    btn_h,
                                                ),
                                            );
                                        }

                                        let text_w = if layout.compact { ci.width } else { (act_x - ci.x - gap).max(1.0) };
                                        let head_h = px(26.0);
                                        let pill_w = px(68.0);
                                        let name_w = (text_w - pill_w - gap).max(1.0);
                                        draw.label(
                                            canvas,
                                            item.name,
                                            Style::FONT_SIZE_BODY,
                                            700,
                                            if running {
                                                ColorRole::Primary
                                            } else {
                                                ColorRole::OnSurface
                                            },
                                        )
                                        .draw(canvas, rect(ci.x, ci.y, name_w, head_h));
                                        let pill = rect(
                                            ci.x + text_w - pill_w,
                                            ci.y + px(1.0),
                                            pill_w,
                                            head_h - px(2.0),
                                        );
                                        canvas.rect(
                                            pill,
                                            canvas.theme.radius(Style::RADIUS_MD),
                                            canvas.color(if running {
                                                ColorRole::Primary
                                            } else {
                                                ColorRole::SurfaceContainerHigh
                                            }),
                                        );
                                        centered(draw.label(
                                            canvas,
                                            if running { "Running" } else { "Stopped" },
                                            Style::FONT_SIZE_MINI,
                                            700,
                                            if running {
                                                ColorRole::OnPrimary
                                            } else {
                                                ColorRole::OnSurfaceVariant
                                            },
                                        ))
                                        .draw(canvas, pill);

                                        let ssh_part = item
                                            .ssh_port
                                            .map_or_else(String::new, |p| format!("  |  ssh :{p}"));
                                        let fwd_part = if item.port_forwards.is_empty() {
                                            String::new()
                                        } else {
                                            let shown: Vec<&str> = item
                                                .port_forwards
                                                .iter()
                                                .take(2)
                                                .copied()
                                                .collect();
                                            let extra = item.port_forwards.len().saturating_sub(2);
                                            if extra > 0 {
                                                format!(
                                                    "  |  fwd {} +{extra}",
                                                    shown.join(", ")
                                                )
                                            } else {
                                                format!("  |  fwd {}", shown.join(", "))
                                            }
                                        };
                                        let share_part = if item.share_dir.is_some() {
                                            "  |  9p"
                                        } else {
                                            ""
                                        };
                                        let spec = format!(
                                            "{}  |  {} vCPU  |  {} MiB  |  {}  |  {}{}{}{}",
                                            item.distro,
                                            item.cpus,
                                            item.mem_mb,
                                            item.disk,
                                            item.firmware,
                                            ssh_part,
                                            fwd_part,
                                            share_part
                                        );
                                        draw.label(
                                            canvas,
                                            &spec,
                                            Style::FONT_SIZE_MINI,
                                            500,
                                            ColorRole::OnSurfaceVariant,
                                        )
                                        .draw(
                                            canvas,
                                            rect(ci.x, ci.y + head_h + px(6.0), text_w, px(20.0)),
                                        );
                                    }

                                    if expanded {
                                        let dy = cy + card_h + drawer_gap;
                                        if dy + drawer_h >= body.y && dy <= bottom(body) {
                                            let drect = rect(body.x, dy, list_w, drawer_h);
                                            color_frame(
                                                canvas,
                                                drect,
                                                if draw.expressive() {
                                                    Style::RADIUS_LG
                                                } else {
                                                    Style::RADIUS_MD
                                                },
                                                ColorRole::SurfaceContainerHigh,
                                                style.card_opacity,
                                                tonal_card_border(
                                                    canvas,
                                                    ColorRole::OutlineVariant,
                                                    px(1.0),
                                                ),
                                            );
                                            let di = inset(drect, px(12.0), px(10.0));
                                            let hdr_h = px(32.0);
                                            let hide_w = px(62.0);
                                            let save_w = px(82.0);
                                            let btn_gap = px(6.0);
                                            let hide_x = right(di) - hide_w;
                                            let save_x = hide_x - btn_gap - save_w;
                                            draw.button(
                                                canvas,
                                                Button {
                                                    font_size: Some(px(Style::FONT_SIZE_MINI)),
                                                    ..Button::new(
                                                        "vm-snaps-close",
                                                        "Hide",
                                                        ButtonVariant::Ghost,
                                                    )
                                                },
                                                rect(hide_x, di.y, hide_w, hdr_h),
                                            );
                                            draw.button(
                                                canvas,
                                                Button {
                                                    leading: Some("plus"),
                                                    glyph_size: Some(px(13.0)),
                                                    font_size: Some(px(Style::FONT_SIZE_MINI)),
                                                    ..Button::new(
                                                        &format!("vm-snap-save:{}", item.name),
                                                        "Save",
                                                        ButtonVariant::Primary,
                                                    )
                                                },
                                                rect(save_x, di.y, save_w, hdr_h),
                                            );
                                            draw.label(
                                                canvas,
                                                "Offline Snapshots",
                                                Style::FONT_SIZE_CAPTION,
                                                700,
                                                ColorRole::Primary,
                                            )
                                            .draw(
                                                canvas,
                                                rect(
                                                    di.x,
                                                    di.y,
                                                    (save_x - di.x - gap).max(1.0),
                                                    hdr_h,
                                                ),
                                            );
                                            let mut ry = di.y + hdr_h + px(6.0);
                                            if state.snapshots_loading {
                                                draw.label(
                                                    canvas,
                                                    "Loading snapshots...",
                                                    Style::FONT_SIZE_MINI,
                                                    500,
                                                    ColorRole::OnSurfaceVariant,
                                                )
                                                .draw(canvas, rect(di.x, ry, di.width, px(28.0)));
                                            } else if state.snapshots.is_empty() {
                                                draw.label(
                                                    canvas,
                                                    "No snapshots yet - click + Save to checkpoint disk",
                                                    Style::FONT_SIZE_MINI,
                                                    500,
                                                    ColorRole::OnSurfaceVariant,
                                                )
                                                .draw(canvas, rect(di.x, ry, di.width, px(28.0)));
                                            } else {
                                                let srow_h = px(34.0);
                                                let srow_gap = px(4.0);
                                                let sbtn_h = px(26.0);
                                                let srm_w = px(80.0);
                                                let sres_w = px(76.0);
                                                for snap in state.snapshots {
                                                    let srm_x = right(di) - srm_w;
                                                    let sres_x = srm_x - btn_gap - sres_w;
                                                    let snap_armed =
                                                        state.armed_snapshot_delete == Some(snap.tag);
                                                    draw.button(
                                                        canvas,
                                                        Button {
                                                            font_size: Some(px(Style::FONT_SIZE_MINI)),
                                                            ..Button::new(
                                                                &format!(
                                                                    "vm-snap-rm:{}:{}",
                                                                    item.name, snap.tag
                                                                ),
                                                                if snap_armed {
                                                                    "Confirm?"
                                                                } else {
                                                                    "Delete"
                                                                },
                                                                if snap_armed {
                                                                    ButtonVariant::Danger
                                                                } else {
                                                                    ButtonVariant::Ghost
                                                                },
                                                            )
                                                        },
                                                        rect(
                                                            srm_x,
                                                            ry + (srow_h - sbtn_h) * 0.5,
                                                            srm_w,
                                                            sbtn_h,
                                                        ),
                                                    );
                                                    draw.button(
                                                        canvas,
                                                        Button {
                                                            font_size: Some(px(Style::FONT_SIZE_MINI)),
                                                            ..Button::new(
                                                                &format!(
                                                                    "vm-snap-restore:{}:{}",
                                                                    item.name, snap.tag
                                                                ),
                                                                "Restore",
                                                                ButtonVariant::Tonal,
                                                            )
                                                        },
                                                        rect(
                                                            sres_x,
                                                            ry + (srow_h - sbtn_h) * 0.5,
                                                            sres_w,
                                                            sbtn_h,
                                                        ),
                                                    );
                                                    let info_w = (sres_x - di.x - gap).max(1.0);
                                                    let tag_w = (info_w * 0.48).max(1.0);
                                                    draw.label(
                                                        canvas,
                                                        snap.tag,
                                                        Style::FONT_SIZE_CAPTION,
                                                        700,
                                                        ColorRole::OnSurface,
                                                    )
                                                    .draw(canvas, rect(di.x, ry, tag_w, srow_h));
                                                    draw.label(
                                                        canvas,
                                                        snap.date,
                                                        Style::FONT_SIZE_MINI,
                                                        500,
                                                        ColorRole::OnSurfaceVariant,
                                                    )
                                                    .draw(
                                                        canvas,
                                                        rect(
                                                            di.x + tag_w + px(6.0),
                                                            ry,
                                                            (info_w - tag_w - px(6.0)).max(1.0),
                                                            srow_h,
                                                        ),
                                                    );
                                                    ry += srow_h + srow_gap;
                                                }
                                            }
                                        }
                                    }
                                }
                            },
                        );
                    }
                }
                VmHubTab::Create => {
                    let search_h = px(Style::CONTROL_HEIGHT);
                    let search = rect(inner.x, body_top, inner.width, search_h);
                    draw.search_with_state(
                        canvas,
                        search,
                        state.name_input,
                        state.name_query,
                        state.name_cursor,
                        "VM name (optional, auto-generated if empty)...",
                        true,
                        true,
                        state.now_ms,
                    );

                    let preset_y = bottom(search) + gap;
                    let preset_h = px(Style::CONTROL_HEIGHT_SM);
                    let presets = layout.preset_grid(
                        bounds.width,
                        if embedded { canvas.theme.font_scale } else { 1.0 },
                        &style.font_family,
                        canvas.text_engine,
                    );
                    let lbl_w = px(presets.label_width);
                    let p_gap = px(PresetGrid::GAP);
                    let preset_area_h = px(presets.height());
                    draw.label(
                        canvas,
                        "Size",
                        Style::FONT_SIZE_CAPTION,
                        700,
                        ColorRole::OnSurfaceVariant,
                    )
                    .draw(
                        canvas,
                        rect(
                            inner.x,
                            preset_y,
                            lbl_w,
                            if presets.label_above { preset_h } else { preset_area_h },
                        ),
                    );
                    let (offset_x, offset_y) = if presets.label_above {
                        (0.0, preset_h + p_gap)
                    } else {
                        (lbl_w + gap, 0.0)
                    };
                    let p_area_w = (inner.width - offset_x).max(1.0);
                    let p_btn_w = ((p_area_w - p_gap * (presets.columns - 1) as f32)
                        / presets.columns as f32)
                        .max(1.0);
                    for (idx, preset) in VmSizePreset::ALL.into_iter().enumerate() {
                        draw.button(
                            canvas,
                            Button {
                                font_size: Some(px(Style::FONT_SIZE_MINI)),
                                padding_x: Some(px(layout.preset_padding())),
                                ..Button::new(
                                    &format!("vm-preset:{}", preset.id()),
                                    preset.label(),
                                    if state.selected_preset == preset {
                                        ButtonVariant::TabActive
                                    } else {
                                        ButtonVariant::Tonal
                                    },
                                )
                            },
                            rect(
                                inner.x + offset_x + (idx % presets.columns) as f32 * (p_btn_w + p_gap),
                                preset_y + offset_y + (idx / presets.columns) as f32 * (preset_h + p_gap),
                                p_btn_w,
                                preset_h,
                            ),
                        );
                    }

                    let grid_y = preset_y + preset_area_h + gap;
                    let body = rect(
                        inner.x,
                        grid_y,
                        inner.width,
                        (body_bottom - grid_y).max(1.0),
                    );
                    let col_gap = px(Style::SPACE_MD);
                    let grid_w = (body.width - gutter).max(1.0);
                    let col_w = if layout.columns == 1 { grid_w } else { ((grid_w - col_gap) * 0.5).floor().max(1.0) };
                    let card_h = px(124.0);
                    let extent = layout.create_extent(state.distros.len(), style.ui_scale);
                    draw.scroll(
                        canvas,
                        "vm-hub-scrollbar",
                        body,
                        extent,
                        state.scroll_offset,
                        |canvas, offset| {
                            for (idx, distro) in state.distros.iter().enumerate() {
                                let row = idx / layout.columns;
                                let col = idx % layout.columns;
                                let cy = body.y + row as f32 * (card_h + col_gap) - offset;
                                if cy + card_h < body.y || cy > bottom(body) {
                                    continue;
                                }
                                let card = rect(
                                    body.x + col as f32 * (col_w + col_gap),
                                    cy,
                                    col_w,
                                    card_h,
                                );
                                let border = style
                                    .runtime
                                    .card_borders
                                    .then_some((canvas.color(ColorRole::OutlineVariant), px(1.0)));
                                color_frame(
                                    canvas,
                                    card,
                                    if draw.expressive() {
                                        Style::RADIUS_XL
                                    } else {
                                        Style::RADIUS_LG
                                    },
                                    ColorRole::SurfaceContainer,
                                    style.card_opacity,
                                    border,
                                );
                                let ci = inset(card, px(12.0), px(10.0));
                                let head_h = px(24.0);
                                let badge_w = if distro.badge.is_empty() {
                                    0.0
                                } else {
                                    px(72.0)
                                };
                                draw.label(
                                    canvas,
                                    distro.title,
                                    Style::FONT_SIZE_BODY,
                                    700,
                                    ColorRole::OnSurface,
                                )
                                .draw(
                                    canvas,
                                    rect(
                                        ci.x,
                                        ci.y,
                                        (ci.width
                                            - badge_w
                                            - if badge_w > 0.0 { gap } else { 0.0 })
                                        .max(1.0),
                                        head_h,
                                    ),
                                );
                                if !distro.badge.is_empty() {
                                    let b_rect = rect(right(ci) - badge_w, ci.y, badge_w, head_h);
                                    canvas.rect(
                                        b_rect,
                                        canvas.theme.radius(Style::RADIUS_MD),
                                        canvas.color(ColorRole::SurfaceContainerHigh),
                                    );
                                    centered(draw.label(
                                        canvas,
                                        distro.badge,
                                        Style::FONT_SIZE_MINI,
                                        700,
                                        ColorRole::OnSurfaceVariant,
                                    ))
                                    .draw(canvas, b_rect);
                                }
                                draw.label(
                                    canvas,
                                    distro.summary,
                                    Style::FONT_SIZE_MINI,
                                    500,
                                    ColorRole::OnSurfaceVariant,
                                )
                                .draw(
                                    canvas,
                                    rect(ci.x, ci.y + head_h + px(6.0), ci.width, px(22.0)),
                                );

                                let btn_h = px(Style::CONTROL_HEIGHT_SM);
                                let btn_y = bottom(ci) - btn_h;
                                let btn_gap = px(6.0);
                                let bw = ((ci.width - 2.0 * btn_gap) / 3.0).max(1.0);
                                draw.button(
                                    canvas,
                                    Button {
                                        leading: Some("terminal"),
                                        glyph_size: Some(px(13.0)),
                                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                                        padding_x: Some(px(Style::SPACE_XS)),
                                        ..Button::new(
                                            &format!("vm-launch:{}", distro.id),
                                            "Launch",
                                            ButtonVariant::Primary,
                                        )
                                    },
                                    rect(ci.x, btn_y, bw, btn_h),
                                );
                                draw.button(
                                    canvas,
                                    Button {
                                        leading: Some("bolt"),
                                        glyph_size: Some(px(13.0)),
                                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                                        padding_x: Some(px(Style::SPACE_XS)),
                                        ..Button::new(
                                            &format!("vm-sandbox:{}", distro.id),
                                            "Sandbox",
                                            ButtonVariant::Tonal,
                                        )
                                    },
                                    rect(ci.x + bw + btn_gap, btn_y, bw, btn_h),
                                );
                                draw.button(
                                    canvas,
                                    Button {
                                        leading: Some("play"),
                                        glyph_size: Some(px(13.0)),
                                        font_size: Some(px(Style::FONT_SIZE_MINI)),
                                        padding_x: Some(px(Style::SPACE_XS)),
                                        ..Button::new(
                                            &format!("vm-bg:{}", distro.id),
                                            "Bg",
                                            ButtonVariant::Ghost,
                                        )
                                    },
                                    rect(ci.x + 2.0 * (bw + btn_gap), btn_y, bw, btn_h),
                                );
                            }
                        },
                    );
                }
            };
            if tab_opacity < 0.999 || state.tab_offset_x.abs() > 0.01 {
                canvas.clipped(view_clip, 0.0, |canvas| {
                    canvas.opacity(tab_opacity, |canvas| {
                        canvas.translated(state.tab_offset_x, 0.0, draw_vm_tab);
                    });
                });
            } else {
                draw_vm_tab(canvas);
            }

            draw.label(
                canvas,
                "Tab: switch view   |   Click: launch or manage   |   Esc: close",
                Style::FONT_SIZE_MINI,
                500,
                ColorRole::OnSurfaceVariant,
            )
            .draw(
                canvas,
                rect(inner.x, bottom(inner) - footer_h, inner.width, footer_h),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_vm_quick_create_keeps_size_presets_identifiable() {
        for font_scale in [2.0, 2.5, 1.5, 1.0] {
            let style = ExtraStyle {
                font_scale,
                ..Default::default()
            };
            let size = Size {
                width: 414.0,
                height: 418.0,
            };
            let vm = VmHubState {
                tab: VmHubTab::Create,
                distros: DEFAULT_VM_DISTROS,
                selected_preset: VmSizePreset::Tiny,
                ..Default::default()
            };
            let (scene, hits) = render_surface(&Palette::dark_default(), &style, size, |canvas| {
                vm.draw(
                    canvas,
                    &style,
                    rect(0.0, 0.0, size.width, size.height),
                    true,
                )
            });
            let paint = scene.paint_scene.expect("quick create");
            let label = |title: &str| {
                paint
                    .ops
                    .iter()
                    .find_map(|op| match op {
                        kaze_render::PaintOp::Text { rect, payload, .. }
                            if payload.text == title =>
                        {
                            Some(Point {
                                x: rect.x + rect.width * 0.5,
                                y: rect.y + rect.height * 0.5,
                            })
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {title} at {font_scale}x"))
            };
            for (i, preset) in VmSizePreset::ALL.into_iter().enumerate() {
                let id = format!("vm-preset:{}", preset.id());
                if font_scale == 1.0 {
                    let hit = hits
                        .iter()
                        .find(|h| h.id == id)
                        .expect("baseline preset hit");
                    assert_eq!(hit.rect, rect(66.0 + 85.0 * i as f32, 124.0, 79.0, 32.0));
                    continue;
                }
                let pos = label(preset.label());
                let hit = hits
                    .iter()
                    .rev()
                    .find(|h| h.rect.contains(pos))
                    .expect("preset hit");
                assert_eq!(hit.id, id);
            }
            let _ = label("Size");
        }
    }

    #[test]
    fn vm_hub_renders_empty_populated_and_create_views_within_bounds() {
        let palette = Palette::dark_default();
        let style = ExtraStyle::default();

        let (empty_scene, empty_hits) = render_vm_hub_parity(
            &palette,
            &style,
            &VmHubState {
                tab: VmHubTab::Instances,
                kvm_ready: true,
                cli_available: true,
                distros: DEFAULT_VM_DISTROS,
                ..VmHubState::default()
            },
        );
        assert_eq!(empty_scene.width, 848);
        assert_eq!(empty_scene.height, 610);
        assert!(empty_hits.iter().any(|h| h.id == "close"));
        assert!(empty_hits.iter().any(|h| h.id == "vm-doctor"));
        assert!(empty_hits.iter().any(|h| h.id == "vm-refresh"));
        assert!(empty_hits.iter().any(|h| h.id == "vm-tab:create"));

        let fwds = ["8080:80", "3000:3000"];
        let items = [
            VmHubItem {
                name: "alp",
                distro: "alpine",
                state: "running",
                ssh_port: Some(22300),
                cpus: 2,
                mem_mb: 1024,
                disk: "12G",
                firmware: "bios-fast",
                port_forwards: &fwds,
                share_dir: Some("/tmp/work"),
            },
            VmHubItem {
                name: "deb",
                distro: "debian",
                state: "stopped",
                ssh_port: Some(22301),
                cpus: 2,
                mem_mb: 2048,
                disk: "20G",
                firmware: "bios-fast",
                port_forwards: &[],
                share_dir: None,
            },
        ];
        let snaps = [VmHubSnapshotItem {
            tag: "clean1",
            date: "2026-01-01 00:00:00",
            vm_size: "0 B",
        }];
        let (pop_scene, pop_hits) = render_vm_hub_parity(
            &palette,
            &style,
            &VmHubState {
                tab: VmHubTab::Instances,
                kvm_ready: true,
                cli_available: true,
                items: &items,
                distros: DEFAULT_VM_DISTROS,
                armed_delete: Some("deb"),
                expanded_snapshots_vm: Some("deb"),
                snapshots_loading: false,
                snapshots: &snaps,
                armed_snapshot_delete: Some("clean1"),
                ..VmHubState::default()
            },
        );
        assert!(pop_scene.paint_scene.is_some());
        assert!(kaze_render::SoftwareRenderer::new(1.0)
            .render(&pop_scene, None)
            .is_ok());
        assert!(pop_hits.iter().any(|h| h.id == "vm-ssh:alp"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-stop:alp"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-start:deb"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-ssh:deb"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-snaps:deb"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-rm:deb"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-snap-save:deb"));
        assert!(pop_hits
            .iter()
            .any(|h| h.id == "vm-snap-restore:deb:clean1"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-snap-rm:deb:clean1"));
        assert!(pop_hits.iter().any(|h| h.id == "vm-snaps-close"));

        let (_, create_hits) = render_vm_hub_parity(
            &palette,
            &style,
            &VmHubState {
                tab: VmHubTab::Create,
                kvm_ready: true,
                cli_available: true,
                distros: DEFAULT_VM_DISTROS,
                selected_preset: VmSizePreset::Dev,
                ..VmHubState::default()
            },
        );
        assert!(create_hits.iter().any(|h| h.id == "filter"));
        assert!(create_hits.iter().any(|h| h.id == "vm-preset:dev"));
        assert!(create_hits.iter().any(|h| h.id == "vm-launch:alpine"));
        assert!(create_hits.iter().any(|h| h.id == "vm-sandbox:alpine"));
        assert!(create_hits.iter().any(|h| h.id == "vm-bg:debian"));

        for ui_scale in [1.25_f32, 1.5_f32, 2.0_f32] {
            let scaled = ExtraStyle {
                ui_scale,
                ..ExtraStyle::default()
            };
            let (scene, _) = render_vm_hub_parity(&palette, &scaled, &VmHubState::default());
            assert!(scene.width <= 1366);
            assert!(scene.height <= 768);
        }
    }
}
