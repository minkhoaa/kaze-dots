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

pub fn render_vm_hub_parity(
    palette: &Palette,
    style: &ExtraStyle,
    state: &VmHubState<'_>,
) -> ParitySurface {
    let draw = Draw {
        style,
        input: state.interaction,
    };
    let px = |n| draw.px(n);
    let panel_w = px(820.0).min(1040.0);
    let panel_h = px(580.0).min(640.0);
    render_popup(
        palette,
        style,
        panel_w,
        panel_h,
        panel_frame(style),
        |canvas, bounds| {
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
            icon_btn(canvas, &mut right_edge, "close", "x", ButtonVariant::Tonal);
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

            let tab_w = px(134.0);
            let create_x = right_edge - tab_w;
            let inst_x = create_x - gap - tab_w;
            let inst_lbl = format!("Instances ({})", state.items.len());
            let create_lbl = format!("Quick Create ({})", state.distros.len());
            draw.button(
                canvas,
                Button {
                    leading: Some("cpu"),
                    glyph_size: Some(px(14.0)),
                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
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
                rect(inst_x, inner.y, tab_w, toolbar),
            );
            draw.button(
                canvas,
                Button {
                    leading: Some("plus"),
                    glyph_size: Some(px(14.0)),
                    font_size: Some(px(Style::FONT_SIZE_CAPTION)),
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
                rect(create_x, inner.y, tab_w, toolbar),
            );

            let title_w = (inst_x - inner.x - gap).max(1.0);
            draw.label(
                canvas,
                "Virtual Machines",
                Style::FONT_SIZE_TITLE,
                700,
                ColorRole::Primary,
            )
            .draw(canvas, rect(inner.x, inner.y, title_w, toolbar));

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
                        let card_h = px(78.0);
                        let row_gap = px(10.0);
                        let list_w = (body.width - gutter).max(1.0);
                        let extent = state.items.len() as f32 * card_h
                            + state.items.len().saturating_sub(1) as f32 * row_gap;
                        draw.scroll(
                            canvas,
                            "vm-hub-scrollbar",
                            body,
                            extent,
                            state.scroll_offset,
                            |canvas, offset| {
                                for (idx, item) in state.items.iter().enumerate() {
                                    let cy = body.y + idx as f32 * (card_h + row_gap) - offset;
                                    if cy + card_h < body.y || cy > bottom(body) {
                                        continue;
                                    }
                                    let card = rect(body.x, cy, list_w, card_h);
                                    let running = item.state == "running";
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
                                        Style::RADIUS_LG,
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
                                                padding_x: Some(px(Style::SPACE_XS)),
                                                ..Button::new(
                                                    &format!("vm-stop:{}", item.name),
                                                    "Stop",
                                                    ButtonVariant::Danger,
                                                )
                                            },
                                            rect(
                                                act_x,
                                                ci.y + (ci.height - btn_h) * 0.5,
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
                                                padding_x: Some(px(Style::SPACE_XS)),
                                                ..Button::new(
                                                    &format!("vm-ssh:{}", item.name),
                                                    "SSH",
                                                    ButtonVariant::Primary,
                                                )
                                            },
                                            rect(
                                                act_x,
                                                ci.y + (ci.height - btn_h) * 0.5,
                                                ssh_w,
                                                btn_h,
                                            ),
                                        );
                                    } else {
                                        let armed = state.armed_delete == Some(item.name);
                                        let rm_w = px(92.0);
                                        let ssh_w = px(78.0);
                                        let start_w = px(82.0);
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
                                                ci.y + (ci.height - btn_h) * 0.5,
                                                rm_w,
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
                                                ci.y + (ci.height - btn_h) * 0.5,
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
                                                ci.y + (ci.height - btn_h) * 0.5,
                                                start_w,
                                                btn_h,
                                            ),
                                        );
                                    }

                                    let text_w = (act_x - ci.x - gap).max(1.0);
                                    let head_h = px(24.0);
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
                                        ci.y + px(2.0),
                                        pill_w,
                                        head_h - px(4.0),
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
                                    let spec = format!(
                                        "{}  |  {} vCPU  |  {} MiB  |  {}  |  {}{}",
                                        item.distro,
                                        item.cpus,
                                        item.mem_mb,
                                        item.disk,
                                        item.firmware,
                                        ssh_part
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
                    let lbl_w = px(44.0);
                    draw.label(
                        canvas,
                        "Size",
                        Style::FONT_SIZE_CAPTION,
                        700,
                        ColorRole::OnSurfaceVariant,
                    )
                    .draw(canvas, rect(inner.x, preset_y, lbl_w, preset_h));
                    let p_gap = px(6.0);
                    let p_area_w = (inner.width - lbl_w - gap).max(1.0);
                    let p_btn_w = ((p_area_w - p_gap * (VmSizePreset::ALL.len() - 1) as f32)
                        / VmSizePreset::ALL.len() as f32)
                        .max(1.0);
                    for (idx, preset) in VmSizePreset::ALL.into_iter().enumerate() {
                        draw.button(
                            canvas,
                            Button {
                                font_size: Some(px(Style::FONT_SIZE_MINI)),
                                padding_x: Some(px(Style::SPACE_XS)),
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
                                inner.x + lbl_w + gap + idx as f32 * (p_btn_w + p_gap),
                                preset_y,
                                p_btn_w,
                                preset_h,
                            ),
                        );
                    }

                    let grid_y = preset_y + preset_h + gap;
                    let body = rect(
                        inner.x,
                        grid_y,
                        inner.width,
                        (body_bottom - grid_y).max(1.0),
                    );
                    let col_gap = px(Style::SPACE_MD);
                    let grid_w = (body.width - gutter).max(1.0);
                    let col_w = ((grid_w - col_gap) * 0.5).floor().max(1.0);
                    let card_h = px(124.0);
                    let rows = state.distros.len().div_ceil(2);
                    let extent = rows as f32 * card_h + rows.saturating_sub(1) as f32 * col_gap;
                    draw.scroll(
                        canvas,
                        "vm-hub-scrollbar",
                        body,
                        extent,
                        state.scroll_offset,
                        |canvas, offset| {
                            for (idx, distro) in state.distros.iter().enumerate() {
                                let row = idx / 2;
                                let col = idx % 2;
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
                                    Style::RADIUS_LG,
                                    ColorRole::SurfaceContainer,
                                    style.card_opacity,
                                    border,
                                );
                                let ci = inset(card, px(12.0), px(10.0));
                                let head_h = px(22.0);
                                let badge_w = if distro.badge.is_empty() {
                                    0.0
                                } else {
                                    px(68.0)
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
                                    let b_rect = rect(
                                        right(ci) - badge_w,
                                        ci.y + px(1.0),
                                        badge_w,
                                        head_h - px(2.0),
                                    );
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
                                let btn_gap = px(8.0);
                                let bw = ((ci.width - btn_gap) * 0.5).max(1.0);
                                draw.button(
                                    canvas,
                                    Button {
                                        leading: Some("terminal"),
                                        glyph_size: Some(px(14.0)),
                                        font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                        padding_x: Some(px(Style::SPACE_XS)),
                                        ..Button::new(
                                            &format!("vm-launch:{}", distro.id),
                                            "Launch + SSH",
                                            ButtonVariant::Primary,
                                        )
                                    },
                                    rect(ci.x, btn_y, bw, btn_h),
                                );
                                draw.button(
                                    canvas,
                                    Button {
                                        leading: Some("play"),
                                        glyph_size: Some(px(14.0)),
                                        font_size: Some(px(Style::FONT_SIZE_CAPTION)),
                                        padding_x: Some(px(Style::SPACE_XS)),
                                        ..Button::new(
                                            &format!("vm-bg:{}", distro.id),
                                            "Background",
                                            ButtonVariant::Tonal,
                                        )
                                    },
                                    rect(ci.x + bw + btn_gap, btn_y, bw, btn_h),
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
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
            },
        ];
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
        assert!(pop_hits.iter().any(|h| h.id == "vm-rm:deb"));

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
