use kaze_theme::color::RgbaColor;
use kaze_theme::palette::UiPalette;
use kaze_ui::controls;
use kaze_ui::focus::FocusManager;
use kaze_ui::geometry::{Point, Rect};
use kaze_ui::input::{InputEvent, TextEvent};
use kaze_ui::layout::{LayoutChild, LayoutNode, Sizing};
use kaze_ui::paint::DrawList;
use kaze_ui::palette::{ColorRole, Palette};
use kaze_ui::tree::UiRoot;
use kaze_ui::{DrawCommand, ThemeStyle, WidgetKind};

fn rect(x: f32, width: f32) -> Rect {
    Rect {
        x,
        y: 0.0,
        width,
        height: 30.0,
    }
}
fn press(root: &mut UiRoot, x: f32) {
    root.dispatch_input(InputEvent::Press {
        position: Point { x, y: 5.0 },
        button: 1,
    });
}
fn release(root: &mut UiRoot, x: f32) {
    root.dispatch_input(InputEvent::Release {
        position: Point { x, y: 5.0 },
        button: 1,
    });
}
fn key(root: &mut UiRoot, key: &str) {
    root.dispatch_input(InputEvent::KeyPress {
        key: key.to_owned(),
        modifiers: Default::default(),
    });
}

#[test]
fn row_distributes_flex_space() {
    let row = LayoutNode::row(
        vec![
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Fixed(20.0),
                cross: Sizing::Fill,
            },
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Flex(1.0),
                cross: Sizing::Fill,
            },
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Flex(2.0),
                cross: Sizing::Fill,
            },
        ],
        0.0,
    );
    let rects = row.layout(Rect {
        x: 0.5,
        y: 1.25,
        width: 120.0,
        height: 40.0,
    });
    assert_eq!(rects[0].width, 20.0);
    assert_eq!(rects[1].width, 100.0 / 3.0);
    assert_eq!(rects[2].width, 200.0 / 3.0);
    assert_eq!(rects[1].x, 20.5);
}

#[test]
fn pointer_activates_button_and_tab_traverses_focus() {
    let mut root = UiRoot::new();
    let first = root.insert(controls::button("OK"));
    let second = root.insert(controls::checkbox(false));
    root.set_rect(first, rect(0.0, 40.0));
    root.set_rect(second, rect(50.0, 30.0));
    press(&mut root, 5.0);
    assert!(root.actions.is_empty());
    release(&mut root, 5.0);
    assert_eq!(root.actions[0].target, first.0);
    let mut focus = FocusManager::default();
    focus.set_order(vec![first.0, second.0]);
    assert_eq!(focus.traverse(false), Some(first.0));
    assert_eq!(focus.traverse(false), Some(second.0));
    assert_eq!(focus.traverse(true), Some(first.0));
}

#[test]
fn text_input_graphemes_selection_password_and_commit() {
    let mut root = UiRoot::new();
    let id = root.insert(controls::search_box("e"));
    root.set_rect(id, rect(0.0, 100.0));
    press(&mut root, 2.0);
    root.dispatch_input(InputEvent::TextInput(TextEvent::Commit(
        "\u{301}x".to_owned(),
    )));
    assert!(
        matches!(&root.widget(id).expect("widget").kind, WidgetKind::TextInput(value) if value == "e\u{301}x")
    );
    key(&mut root, "ArrowLeft");
    key(&mut root, "Backspace");
    assert!(
        matches!(&root.widget(id).expect("widget").kind, WidgetKind::TextInput(value) if value == "x")
    );
    root.set_password(id, true);
    let drawn = root.paint(&ThemeStyle::from(&UiPalette::default()));
    assert!(drawn
        .commands
        .iter()
        .any(|cmd| matches!(cmd, DrawCommand::Text { text, .. } if text == "*")));
    key(&mut root, "Enter");
    assert_eq!(root.actions.last().map(|a| a.name.as_str()), Some("commit"));
}

#[test]
fn slider_pointer_drag_and_keyboard_clamp_snap() {
    let mut root = UiRoot::new();
    let id = root.insert(controls::slider(0.0, 0.0, 10.0, 2.0));
    root.set_rect(id, rect(0.0, 100.0));
    press(&mut root, 47.0);
    root.dispatch_input(InputEvent::Move(Point { x: 47.0, y: 5.0 }));
    root.dispatch_input(InputEvent::Release {
        position: Point { x: 47.0, y: 5.0 },
        button: 1,
    });
    assert!(matches!(
        root.widget(id).expect("widget").kind,
        WidgetKind::Slider { value: 4.0, .. }
    ));
    key(&mut root, "ArrowRight");
    assert!(matches!(
        root.widget(id).expect("widget").kind,
        WidgetKind::Slider { value: 6.0, .. }
    ));
    assert!(root.actions.iter().any(|a| a.target == id.0));
}

#[test]
fn toggle_switch_checkbox_click_and_keyboard_paint() {
    let mut root = UiRoot::new();
    let id = root.insert(controls::switch(false));
    root.set_rect(id, rect(0.0, 40.0));
    press(&mut root, 2.0);
    release(&mut root, 2.0);
    key(&mut root, "Space");
    assert!(matches!(
        root.widget(id).expect("widget").kind,
        WidgetKind::Toggle(false)
    ));
    let list = root.paint(&ThemeStyle::from(&UiPalette::default()));
    assert!(list
        .commands
        .iter()
        .any(|c| matches!(c, DrawCommand::FillRect { .. })));
}

#[test]
fn scroll_list_clamp_clip_and_keyboard_selection() {
    let mut root = UiRoot::new();
    let id = root.insert(controls::list_view());
    root.set_rect(id, rect(0.0, 30.0));
    root.set_content_extent(id, 100.0);
    press(&mut root, 2.0);
    root.dispatch_input(InputEvent::Scroll {
        position: Point { x: 2.0, y: 5.0 },
        dx: 0.0,
        dy: 200.0,
    });
    key(&mut root, "ArrowDown");
    assert!(matches!(
        root.widget(id).expect("widget").kind,
        WidgetKind::ListView {
            offset: 70.0,
            selected: 1
        }
    ));
    let list = root.paint(&ThemeStyle::from(&UiPalette::default()));
    assert!(list.is_well_formed());
    assert!(list
        .commands
        .iter()
        .any(|c| matches!(c, DrawCommand::ClipPush(_))));
}

#[test]
fn tabs_dropdown_and_menu_select_and_activate() {
    let mut root = UiRoot::new();
    let tabs = root.insert(controls::tabs_with_items(vec!["A".into(), "B".into()]));
    root.set_rect(tabs, rect(0.0, 100.0));
    press(&mut root, 75.0);
    assert!(matches!(
        &root.widget(tabs).expect("widget").kind,
        WidgetKind::Tabs { active: 1, .. }
    ));
    let menu = root.insert(controls::menu_with_items(vec!["One".into(), "Two".into()]));
    root.set_rect(menu, rect(110.0, 80.0));
    press(&mut root, 115.0);
    key(&mut root, "ArrowDown");
    key(&mut root, "Enter");
    assert!(matches!(
        &root.widget(menu).expect("widget").kind,
        WidgetKind::Menu {
            selected: 1,
            open: false,
            ..
        }
    ));
    assert!(root
        .actions
        .iter()
        .any(|a| a.target == menu.0 && a.name == "activate"));
}

#[test]
fn paint_emits_a_balanced_theme_draw_list() {
    let mut root = UiRoot::new();
    let label = root.insert(controls::label("Ready"));
    root.set_rect(label, rect(0.0, 80.0));
    let list = root.paint(&ThemeStyle::from(&UiPalette::default()));
    assert!(list.is_well_formed());
    assert_eq!(list.commands.len(), 1);
    assert!(root
        .paint(&ThemeStyle::from(&UiPalette::default()))
        .commands
        .is_empty());
}

#[test]
fn release_outside_cancels_button_and_semantic_controls_are_distinct() {
    let mut root = UiRoot::new();
    let button = root.insert(controls::button("Run"));
    root.set_rect(button, rect(0.0, 30.0));
    press(&mut root, 5.0);
    release(&mut root, 45.0);
    assert!(root.actions.is_empty());
    assert!(matches!(
        controls::tooltip("tip").kind,
        WidgetKind::Tooltip(_)
    ));
    assert!(matches!(controls::avatar().kind, WidgetKind::Avatar(_)));
    assert!(matches!(
        controls::color_swatch().kind,
        WidgetKind::ColorSwatch(_)
    ));
    assert!(matches!(
        controls::dialog_frame().kind,
        WidgetKind::DialogFrame
    ));
    assert!(matches!(
        controls::context_menu().kind,
        WidgetKind::ContextMenu { .. }
    ));
}

#[test]
fn context_menu_skips_noninteractive_rows_and_toggles_checks() {
    use kaze_ui::widget::{MenuItem, MenuItemKind};
    let mut root = UiRoot::new();
    let id = root.insert(controls::context_menu_with_items(vec![
        MenuItem {
            label: "Heading".into(),
            kind: MenuItemKind::Header,
        },
        MenuItem {
            label: "Disabled".into(),
            kind: MenuItemKind::Disabled,
        },
        MenuItem {
            label: "Mark".into(),
            kind: MenuItemKind::Check { checked: false },
        },
        MenuItem {
            label: "Line".into(),
            kind: MenuItemKind::Separator,
        },
        MenuItem {
            label: "Other".into(),
            kind: MenuItemKind::Action,
        },
    ]));
    root.set_rect(id, rect(0.0, 100.0));
    press(&mut root, 5.0);
    key(&mut root, "ArrowDown");
    assert!(matches!(
        &root.widget(id).expect("widget").kind,
        WidgetKind::ContextMenu { selected: 2, .. }
    ));
    key(&mut root, "Enter");
    assert!(
        matches!(&root.widget(id).expect("widget").kind, WidgetKind::ContextMenu { items, .. } if matches!(items[2].kind, MenuItemKind::Check { checked: true }))
    );
}

#[test]
fn flex_main_alignment_and_invalid_slider_bounds_are_safe() {
    let flex = LayoutNode::Flex {
        axis: kaze_ui::Axis::Horizontal,
        children: vec![LayoutChild {
            node: LayoutNode::Leaf {
                size: Default::default(),
            },
            main: Sizing::Fixed(20.0),
            cross: Sizing::Fill,
        }],
        gap: 0.0,
        cross: kaze_ui::Alignment::Start,
        main: kaze_ui::Alignment::End,
    };
    assert_eq!(
        flex.layout(Rect {
            x: 10.0,
            y: 0.0,
            width: 100.0,
            height: 20.0
        })[0]
            .x,
        90.0
    );
    let slider = controls::slider(f32::NAN, 5.0, 1.0, f32::NAN);
    assert!(matches!(
        slider.kind,
        WidgetKind::Slider {
            value: 0.0,
            min: 0.0,
            max: 1.0,
            ..
        }
    ));
}

#[test]
fn palette_roles_defaults_and_theme_style_round_trip() {
    let roles = [
        ColorRole::Primary,
        ColorRole::OnPrimary,
        ColorRole::PrimaryContainer,
        ColorRole::OnPrimaryContainer,
        ColorRole::Secondary,
        ColorRole::OnSecondary,
        ColorRole::SecondaryContainer,
        ColorRole::OnSecondaryContainer,
        ColorRole::Tertiary,
        ColorRole::OnTertiary,
        ColorRole::TertiaryContainer,
        ColorRole::OnTertiaryContainer,
        ColorRole::Error,
        ColorRole::OnError,
        ColorRole::ErrorContainer,
        ColorRole::OnErrorContainer,
        ColorRole::Surface,
        ColorRole::OnSurface,
        ColorRole::OnSurfaceVariant,
        ColorRole::SurfaceContainerLow,
        ColorRole::SurfaceContainer,
        ColorRole::SurfaceContainerHigh,
        ColorRole::SurfaceContainerHighest,
        ColorRole::OutlineVariant,
        ColorRole::Shadow,
        ColorRole::Scrim,
        ColorRole::Hover,
        ColorRole::OnHover,
    ];
    let dark = Palette::dark_default();
    let light = Palette::light_default();
    assert_eq!(roles.len(), 28);
    for role in roles {
        assert_ne!(dark.color(role), RgbaColor::clear());
        assert_ne!(light.color(role), RgbaColor::clear());
    }
    for palette in [&dark, &light] {
        let style = ThemeStyle::from_palette(palette);
        let restored = Palette::from_theme_style(&style);
        assert_eq!(restored.primary, palette.primary);
        assert_eq!(restored.on_primary, palette.on_primary);
        assert_eq!(restored.surface, palette.surface);
        assert_eq!(restored.on_surface, palette.on_surface);
        assert_eq!(restored.outline_variant, palette.outline_variant);
        assert_eq!(restored.error, palette.error);
    }
    assert_eq!(ThemeStyle::dark_default().surface, dark.surface);
    assert_eq!(ThemeStyle::light_default().surface, light.surface);
}

#[test]
fn style_geometry_tokens_are_stable() {
    assert_eq!(kaze_ui::BAR_THICKNESS_DEFAULT, 40.0);
    assert_eq!(kaze_ui::BAR_CAPSULE_PADDING, 4.0);
    assert_eq!(kaze_ui::BASE_GLYPH_SIZE, 16.0);
    assert_eq!(
        (
            kaze_ui::RADIUS_SM,
            kaze_ui::RADIUS_MD,
            kaze_ui::RADIUS_LG,
            kaze_ui::RADIUS_XL
        ),
        (4.0, 8.0, 12.0, 16.0)
    );
    assert_eq!(
        (
            kaze_ui::SPACE_XS,
            kaze_ui::SPACE_SM,
            kaze_ui::SPACE_MD,
            kaze_ui::SPACE_LG
        ),
        (4.0, 8.0, 12.0, 16.0)
    );
    assert_eq!(
        (
            kaze_ui::CARD_PADDING,
            kaze_ui::PANEL_PADDING,
            kaze_ui::BORDER_WIDTH,
            kaze_ui::FOCUS_RING_WIDTH
        ),
        (16.0, 20.0, 1.0, 2.0)
    );
    assert_eq!(
        (
            kaze_ui::FONT_SIZE_MINI,
            kaze_ui::FONT_SIZE_CAPTION,
            kaze_ui::FONT_SIZE_BODY,
            kaze_ui::FONT_SIZE_TITLE,
            kaze_ui::FONT_SIZE_HEADER
        ),
        (10.0, 12.0, 14.0, 20.0, 24.0)
    );
    assert_eq!(
        (
            kaze_ui::CONTROL_HEIGHT_SM,
            kaze_ui::CONTROL_HEIGHT,
            kaze_ui::CONTROL_HEIGHT_LG
        ),
        (32.0, 40.0, 48.0)
    );
    assert_eq!(
        (
            kaze_ui::TOGGLE_WIDTH,
            kaze_ui::TOGGLE_HEIGHT,
            kaze_ui::TOGGLE_THUMB_SIZE,
            kaze_ui::TOGGLE_THUMB_PADDING
        ),
        (40.0, 24.0, 16.0, 4.0)
    );
    assert_eq!(
        (
            kaze_ui::SLIDER_TRACK_HEIGHT,
            kaze_ui::SLIDER_THUMB_RADIUS,
            kaze_ui::SLIDER_MIN_THUMB_RADIUS
        ),
        (4.0, 8.0, 6.0)
    );
    assert_eq!(kaze_ui::SCROLL_WHEEL_STEP, 40.0);
}

#[test]
fn draw_list_hit_test_prefers_topmost_region() {
    let mut list = DrawList::new();
    let lower = rect(0.0, 40.0);
    let upper = Rect {
        x: 10.0,
        y: 5.0,
        width: 20.0,
        height: 10.0,
    };
    list.push_hit("lower", lower);
    list.push_hit("upper", upper);
    assert_eq!(list.hit_test(12.0, 6.0), Some("upper"));
    assert_eq!(list.hit_test(2.0, 6.0), Some("lower"));
    assert_eq!(list.hit_test(30.0, 6.0), Some("lower"));
    assert_eq!(list.hit_test(40.0, 6.0), None);
}

#[test]
fn overlay_scrollbar_zero_overflow_clamped_drag_and_reduced_motion() {
    use kaze_ui::kit_layout::{Axis, OverlayScrollbar, ScrollState, Style};

    let viewport = Rect {
        x: 10.0,
        y: 20.0,
        width: 200.0,
        height: 120.0,
    };
    let mut no_overflow = ScrollState::default();
    no_overflow.set_extents(120.0, 120.0);
    assert!(!no_overflow.begin_drag(50.0));
    let mut bar = OverlayScrollbar::default();
    assert!(bar
        .track_and_thumb_rects(viewport, 120.0, 0.0, Axis::Vertical, false, 1.0)
        .is_none());
    assert!(bar
        .track_and_thumb_rects(viewport, 120.0 + 0.05, 0.0, Axis::Vertical, false, 1.0)
        .is_none());

    let geom = bar
        .track_and_thumb_rects(viewport, 600.0, 100.0, Axis::Vertical, false, 1.0)
        .expect("overflowing scrollbar");
    let max_offset = 480.0;
    bar.press_thumb_at(geom.thumb.y + 4.0, 100.0, geom, true);
    assert_eq!(bar.drag_thumb_to(-10_000.0, max_offset, geom), Some(0.0));
    assert_eq!(
        bar.drag_thumb_to(10_000.0, max_offset, geom),
        Some(max_offset)
    );
    bar.release_thumb(true);

    let mut animated = OverlayScrollbar::default();
    animated.set_hovered(true, false);
    assert!(animated.animating());
    assert_eq!(animated.expansion(), 0.0);
    let rest_geom = animated
        .track_and_thumb_rects(viewport, 600.0, 0.0, Axis::Vertical, false, 1.0)
        .expect("rest geom");
    assert_eq!(rest_geom.track.width, Style::SCROLLBAR_WIDTH);
    assert!(animated.tick(Style::ANIM_NORMAL as f32));
    assert!(!animated.animating());
    assert_eq!(animated.expansion(), 1.0);
    let hover_geom = animated
        .track_and_thumb_rects(viewport, 600.0, 0.0, Axis::Vertical, false, 1.0)
        .expect("hover geom");
    assert_eq!(hover_geom.track.width, Style::SCROLLBAR_HOVER_WIDTH);

    let mut reduced = OverlayScrollbar::default();
    reduced.set_hovered(true, true);
    assert!(!reduced.animating());
    assert_eq!(reduced.expansion(), 1.0);
    let reduced_geom = reduced
        .track_and_thumb_rects(viewport, 600.0, 0.0, Axis::Vertical, false, 1.0)
        .expect("reduced geom");
    assert_eq!(reduced_geom.track.width, Style::SCROLLBAR_HOVER_WIDTH);
}
