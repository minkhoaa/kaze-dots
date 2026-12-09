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

#[test]
fn focus_manager_tracks_focused_widget_by_id_across_order_changes() {
    let mut focus = FocusManager::default();
    focus.set_order(vec![10, 20, 30]);
    assert!(focus.focus(20));
    assert_eq!(focus.focused(), Some(20));

    focus.set_order(vec![5, 10, 20, 30]);
    assert_eq!(focus.focused(), Some(20));

    focus.set_order(vec![30, 20, 10]);
    assert_eq!(focus.focused(), Some(20));
    assert_eq!(focus.traverse(false), Some(10));

    focus.set_order(vec![30, 20]);
    assert_eq!(focus.focused(), None);
}

#[test]
fn text_input_ctrl_w_selection_clearing_and_clamped_caret() {
    use kaze_ui::input::Modifiers;

    let mut root = UiRoot::new();
    let id = root.insert(controls::text_input("hello world"));
    root.set_rect(id, rect(0.0, 160.0));
    press(&mut root, 4.0);

    root.dispatch_input(InputEvent::TextInput(TextEvent::Caret(5)));
    root.dispatch_input(InputEvent::KeyPress {
        key: "w".to_owned(),
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    });
    assert!(matches!(
        &root.widget(id).expect("widget").kind,
        WidgetKind::TextInput(value) if value == "hell world"
    ));
    assert_eq!(root.widget(id).expect("widget").caret, 4);

    root.dispatch_input(InputEvent::TextInput(TextEvent::Caret(0)));
    root.actions.clear();
    root.dispatch_input(InputEvent::KeyPress {
        key: "w".to_owned(),
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    });
    assert!(matches!(
        &root.widget(id).expect("widget").kind,
        WidgetKind::TextInput(value) if value == "hell world"
    ));
    assert_eq!(root.widget(id).expect("widget").caret, 0);
    assert!(root.actions.is_empty());

    let select_all = |root: &mut UiRoot| {
        root.dispatch_input(InputEvent::KeyPress {
            key: "a".to_owned(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        });
        assert!(root.widget(id).expect("widget").selection.is_some());
    };

    for (k, control) in [
        ("e", true),
        ("b", true),
        ("f", true),
        ("ArrowLeft", false),
        ("ArrowRight", false),
        ("Home", false),
        ("End", false),
        ("Enter", false),
    ] {
        select_all(&mut root);
        root.dispatch_input(InputEvent::KeyPress {
            key: k.to_owned(),
            modifiers: Modifiers {
                control,
                ..Modifiers::default()
            },
        });
        assert_eq!(
            root.widget(id).expect("widget").selection,
            None,
            "selection survived {k}"
        );
    }

    select_all(&mut root);
    root.dispatch_input(InputEvent::TextInput(TextEvent::Caret(2)));
    assert_eq!(root.widget(id).expect("widget").selection, None);

    select_all(&mut root);
    root.dispatch_input(InputEvent::KeyPress {
        key: "k".to_owned(),
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    });
    assert_eq!(root.widget(id).expect("widget").selection, None);

    select_all(&mut root);
    root.dispatch_input(InputEvent::KeyPress {
        key: "u".to_owned(),
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    });
    assert_eq!(root.widget(id).expect("widget").selection, None);

    let grapheme_text = "a\u{0301}x\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}z";
    root.dispatch_input(InputEvent::TextInput(TextEvent::Commit(
        grapheme_text.to_owned(),
    )));
    root.dispatch_input(InputEvent::TextInput(TextEvent::Caret(3)));
    root.dispatch_input(InputEvent::KeyPress {
        key: "w".to_owned(),
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    });
    assert!(matches!(
        &root.widget(id).expect("widget").kind,
        WidgetKind::TextInput(value) if value == "a\u{0301}xz"
    ));
    assert_eq!(root.widget(id).expect("widget").caret, 2);

    root.dispatch_input(InputEvent::TextInput(TextEvent::Selection {
        start: 3,
        end: 1,
    }));
    root.dispatch_input(InputEvent::KeyPress {
        key: "ArrowLeft".to_owned(),
        modifiers: Modifiers::default(),
    });
    assert_eq!(root.widget(id).expect("widget").selection, None);
    assert_eq!(root.widget(id).expect("widget").caret, 1);

    root.dispatch_input(InputEvent::KeyPress {
        key: "k".to_owned(),
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    });
    assert!(matches!(
        &root.widget(id).expect("widget").kind,
        WidgetKind::TextInput(value) if value == "a\u{0301}"
    ));
    assert_eq!(root.widget(id).expect("widget").caret, 1);
}

#[test]
fn slider_nan_leave_repress_scroll_and_menu_up_navigation() {
    use kaze_ui::widget::Widget;

    let mut root = UiRoot::new();
    let slider_id = root.insert(controls::slider(5.0, 0.0, 10.0, 1.0));
    root.set_rect(slider_id, rect(0.0, 100.0));
    let other_id = root.insert(controls::button("Other"));
    root.set_rect(other_id, rect(120.0, 60.0));

    press(&mut root, 50.0);
    assert!(root.widget(slider_id).expect("slider").dragging);
    root.actions.clear();
    root.dispatch_input(InputEvent::Move(Point {
        x: f32::NAN,
        y: 5.0,
    }));
    assert!(root.actions.is_empty());
    assert!(matches!(
        root.widget(slider_id).expect("slider").kind,
        WidgetKind::Slider { value: 5.0, .. }
    ));

    root.dispatch_input(InputEvent::Leave);
    assert!(!root.widget(slider_id).expect("slider").dragging);
    assert!(!root.widget(slider_id).expect("slider").pressed);

    press(&mut root, 50.0);
    assert!(root.widget(slider_id).expect("slider").dragging);
    press(&mut root, 130.0);
    assert!(!root.widget(slider_id).expect("slider").dragging);
    assert!(!root.widget(slider_id).expect("slider").pressed);

    let inverted_id = root.insert(Widget::new(WidgetKind::Slider {
        value: 5.0,
        min: 10.0,
        max: 2.0,
        step: 1.0,
    }));
    root.set_rect(inverted_id, rect(200.0, 100.0));
    press(&mut root, 250.0);
    root.dispatch_input(InputEvent::Move(Point { x: 260.0, y: 5.0 }));
    key(&mut root, "ArrowRight");
    assert!(matches!(
        root.widget(inverted_id).expect("inverted").kind,
        WidgetKind::Slider { value: 5.0, .. }
    ));

    let list_id = root.insert(controls::list_view());
    root.set_rect(list_id, rect(320.0, 60.0));
    root.set_content_extent(list_id, 200.0);
    root.dispatch_input(InputEvent::Scroll {
        position: Point { x: 330.0, y: 5.0 },
        dx: 0.0,
        dy: 40.0,
    });
    root.dispatch_input(InputEvent::Scroll {
        position: Point { x: 330.0, y: 5.0 },
        dx: 0.0,
        dy: f32::NAN,
    });
    assert!(matches!(
        root.widget(list_id).expect("list").kind,
        WidgetKind::ListView { offset: 40.0, .. }
    ));

    let dropdown_id = root.insert(controls::dropdown_with_items(vec![
        "Alpha".into(),
        "Beta".into(),
        "Gamma".into(),
    ]));
    root.set_rect(dropdown_id, rect(400.0, 80.0));
    press(&mut root, 410.0);
    key(&mut root, "ArrowDown");
    key(&mut root, "ArrowDown");
    assert!(matches!(
        root.widget(dropdown_id).expect("dropdown").kind,
        WidgetKind::Dropdown { selected: 2, .. }
    ));
    key(&mut root, "ArrowUp");
    assert!(matches!(
        root.widget(dropdown_id).expect("dropdown").kind,
        WidgetKind::Dropdown { selected: 1, .. }
    ));
    key(&mut root, "Up");
    key(&mut root, "Up");
    assert!(matches!(
        root.widget(dropdown_id).expect("dropdown").kind,
        WidgetKind::Dropdown { selected: 0, .. }
    ));

    let extreme_slider_id = root.insert(Widget::new(WidgetKind::Slider {
        value: 0.0,
        min: -f32::MAX,
        max: f32::MAX,
        step: 0.0,
    }));
    root.set_rect(extreme_slider_id, rect(500.0, 100.0));
    press(&mut root, 550.0);
    key(&mut root, "ArrowRight");
    assert!(matches!(
        root.widget(extreme_slider_id).expect("extreme slider").kind,
        WidgetKind::Slider { value, .. } if value.is_finite() && value > 0.0
    ));
    root.dispatch_input(InputEvent::Move(Point { x: 600.0, y: 5.0 }));
    assert!(matches!(
        root.widget(extreme_slider_id).expect("extreme slider").kind,
        WidgetKind::Slider { value, .. } if value == f32::MAX
    ));

    let neg_height_scroll = root.insert(controls::scroll_view());
    root.set_rect(
        neg_height_scroll,
        Rect {
            x: 620.0,
            y: 0.0,
            width: 50.0,
            height: -f32::MAX,
        },
    );
    root.set_content_extent(neg_height_scroll, f32::MAX);
    root.dispatch_input(InputEvent::Scroll {
        position: Point { x: 630.0, y: 5.0 },
        dx: 0.0,
        dy: f32::MAX,
    });
    assert!(matches!(
        root.widget(neg_height_scroll).expect("scroll").kind,
        WidgetKind::ScrollView { offset } if offset.is_finite()
    ));

    let oob_menu_id = root.insert(Widget::new(WidgetKind::Menu {
        items: vec!["One".into(), "Two".into()],
        selected: usize::MAX,
        open: false,
    }));
    root.set_rect(oob_menu_id, rect(700.0, 60.0));
    press(&mut root, 710.0);
    key(&mut root, "ArrowDown");
    assert!(matches!(
        root.widget(oob_menu_id).expect("menu").kind,
        WidgetKind::Menu { selected: 1, .. }
    ));
    key(&mut root, "ArrowUp");
    assert!(matches!(
        root.widget(oob_menu_id).expect("menu").kind,
        WidgetKind::Menu { selected: 0, .. }
    ));
}

#[test]
fn constraints_progress_widget_paint_and_flex_layout_sanitize_non_finite_inputs() {
    use kaze_ui::geometry::{Constraints, Size};
    use kaze_ui::widget::Widget;

    let inverted = Constraints {
        min: Size {
            width: 80.0,
            height: f32::NAN,
        },
        max: Size {
            width: 20.0,
            height: f32::NEG_INFINITY,
        },
    };
    assert_eq!(
        inverted.constrain(Size {
            width: 50.0,
            height: f32::NAN
        }),
        Size {
            width: 80.0,
            height: 0.0
        }
    );

    let inf_bounds = Constraints {
        min: Size {
            width: f32::NEG_INFINITY,
            height: f32::INFINITY,
        },
        max: Size {
            width: f32::NAN,
            height: 40.0,
        },
    };
    assert_eq!(
        inf_bounds.constrain(Size {
            width: 12.0,
            height: 99.0
        }),
        Size {
            width: 12.0,
            height: 40.0
        }
    );

    assert!(matches!(
        controls::progress_bar(f32::NAN).kind,
        WidgetKind::Progress(v) if v == 0.0
    ));
    assert!(matches!(
        controls::progress_bar(f32::INFINITY).kind,
        WidgetKind::Progress(v) if v == 0.0
    ));

    let style = ThemeStyle::dark_default();
    let mut progress_widget = Widget::new(WidgetKind::Progress(f32::NAN));
    progress_widget.rect = rect(0.0, 100.0);
    let mut list = DrawList::default();
    progress_widget.paint(&style, &mut list);
    assert!(list
        .commands
        .iter()
        .all(|cmd| !matches!(cmd, DrawCommand::FillRect { rect, .. } if !rect.width.is_finite())));

    let mut slider_widget = Widget::new(WidgetKind::Slider {
        value: f32::NAN,
        min: 10.0,
        max: 5.0,
        step: 1.0,
    });
    slider_widget.rect = rect(0.0, 100.0);
    let mut slider_list = DrawList::default();
    slider_widget.paint(&style, &mut slider_list);
    assert!(slider_list.commands.iter().all(|cmd| !matches!(
        cmd,
        DrawCommand::FillRect { rect, .. } if !rect.x.is_finite() || !rect.width.is_finite()
    )));

    let mut full_range_slider = Widget::new(WidgetKind::Slider {
        value: f32::MAX,
        min: -f32::MAX,
        max: f32::MAX,
        step: 1.0,
    });
    full_range_slider.rect = rect(0.0, 100.0);
    let mut full_slider_list = DrawList::default();
    full_range_slider.paint(&style, &mut full_slider_list);
    assert!(matches!(
        full_slider_list.commands.get(1),
        Some(DrawCommand::FillRect { rect, .. }) if (rect.width - 100.0).abs() < 0.01
    ));

    let padded = LayoutNode::Padding {
        insets: kaze_ui::geometry::EdgeInsets::all(f32::NAN),
        child: Box::new(LayoutNode::Leaf {
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        }),
    };
    let padded_rects = padded.layout(Rect {
        x: 5.0,
        y: 6.0,
        width: 40.0,
        height: 20.0,
    });
    assert_eq!(padded_rects[0].x, 5.0);
    assert_eq!(padded_rects[0].y, 6.0);
    assert_eq!(padded_rects[0].width, 40.0);
    assert_eq!(padded_rects[0].height, 20.0);

    let row = LayoutNode::row(
        vec![
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Fixed(f32::NAN),
                cross: Sizing::Fixed(f32::NAN),
            },
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Flex(f32::INFINITY),
                cross: Sizing::Fixed(-10.0),
            },
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Flex(f32::MAX),
                cross: Sizing::Fill,
            },
            LayoutChild {
                node: LayoutNode::Leaf {
                    size: Default::default(),
                },
                main: Sizing::Flex(f32::MAX),
                cross: Sizing::Fill,
            },
        ],
        f32::NAN,
    );
    let rects = row.layout(Rect {
        x: 0.0,
        y: 0.0,
        width: 120.0,
        height: 40.0,
    });
    assert_eq!(rects.len(), 4);
    for r in rects {
        assert!(r.x.is_finite() && r.y.is_finite());
        assert!(r.width.is_finite() && r.width >= 0.0);
        assert!(r.height.is_finite() && r.height >= 0.0);
    }
}

#[test]
fn spinner_and_rotated_glyph_guard_non_finite_angles() {
    use kaze_render::core::styles::{ColorF, SpinnerStyle};
    use kaze_render::scene::graph::PaintOp;
    use kaze_render::text::exact::ExactTextEngine;
    use kaze_ui::kit_controls::{ControlCanvas, ControlTheme, Spinner};

    let palette = Palette::dark_default();
    let mut ops = Vec::new();
    let mut hits = Vec::new();
    let mut engine = ExactTextEngine::new();
    let mut canvas = ControlCanvas::new(
        &mut ops,
        &mut hits,
        &palette,
        ControlTheme::default(),
        &mut engine,
    );
    let bounds = Rect {
        x: 10.0,
        y: 20.0,
        width: 24.0,
        height: 24.0,
    };

    let mut spinner = Spinner {
        elapsed_ms: f32::MAX,
        spinning: true,
        ..Spinner::default()
    };
    spinner.advance(f32::MAX);
    assert!(spinner.elapsed_ms.is_finite());
    assert!((0.0..Spinner::REVOLUTION_MS).contains(&spinner.elapsed_ms));
    spinner.elapsed_ms = f32::NAN;
    spinner.draw(&mut canvas, bounds);
    canvas.ring(
        bounds,
        kaze_render::core::styles::RingStyle {
            progress: 0.5,
            thickness: f32::INFINITY,
            track_color: ColorF::rgba(1.0, 1.0, 1.0, 0.2),
            fill_color: ColorF::rgba(1.0, 1.0, 1.0, 1.0),
            opacity: 1.0,
        },
    );
    canvas.rotated_glyph(
        bounds,
        "refresh",
        16.0,
        ColorF::rgba(1.0, 1.0, 1.0, 1.0),
        f32::INFINITY,
    );
    canvas.spinner(
        bounds,
        SpinnerStyle {
            fill_color: ColorF::rgba(1.0, 1.0, 1.0, 1.0),
            track_color: ColorF::rgba(1.0, 1.0, 1.0, 0.2),
            thickness: 2.0,
            opacity: 1.0,
        },
        f32::NAN,
    );

    assert_eq!(ops.len(), 3);
    for op in &ops {
        let m = match op {
            PaintOp::Spinner { transform, .. } | PaintOp::Glyph { transform, .. } => transform.m,
            _ => panic!("expected spinner or glyph op"),
        };
        assert!(m.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn incremental_paint_repaints_only_dirty_widgets_tracks_damage_and_invalidates_on_style_change() {
    let mut root = UiRoot::new();
    let label = root.insert(controls::label("Status"));
    let button = root.insert(controls::button("Apply"));
    let toggle = root.insert(controls::switch(false));
    let label_rect = rect(0.0, 80.0);
    let button_rect = rect(100.0, 80.0);
    let toggle_rect = rect(200.0, 40.0);
    root.set_rect(label, label_rect);
    root.set_rect(button, button_rect);
    root.set_rect(toggle, toggle_rect);

    let dark = ThemeStyle::dark_default();
    let initial = root.paint(&dark);
    assert_eq!(root.last_repainted_widgets(), 3);
    assert_eq!(
        root.last_dirty_rects(),
        &[label_rect, button_rect, toggle_rect]
    );
    assert!(!initial.commands.is_empty());

    let clean = root.paint(&dark);
    assert!(clean.commands.is_empty());
    assert_eq!(root.last_repainted_widgets(), 0);
    assert!(root.last_dirty_rects().is_empty());

    root.dispatch_input(InputEvent::Move(Point { x: 110.0, y: 10.0 }));
    let hovered = root.paint(&dark);
    assert_eq!(root.last_repainted_widgets(), 1);
    assert_eq!(root.last_dirty_rects(), &[button_rect]);
    assert!(hovered.commands.iter().any(
        |c| matches!(c, DrawCommand::FillRect { rect: r, color, .. } if *r == button_rect && *color == dark.surface_variant)
    ));
    root.mark_all_dirty();
    let full = root.paint(&dark);
    assert_eq!(root.last_repainted_widgets(), 3);
    assert_eq!(hovered, full);

    root.dispatch_input(InputEvent::Leave);
    let after_leave = root.paint(&dark);
    assert_eq!(root.last_repainted_widgets(), 1);
    assert_eq!(root.last_dirty_rects(), &[button_rect]);
    assert!(after_leave.commands.iter().any(
        |c| matches!(c, DrawCommand::FillRect { rect: r, color, .. } if *r == button_rect && *color == dark.primary)
    ));
    root.dispatch_input(InputEvent::Leave);
    assert!(!root.is_dirty());

    let moved_label = rect(10.0, 90.0);
    root.set_rect(label, moved_label);
    let moved = root.paint(&dark);
    assert_eq!(root.last_repainted_widgets(), 1);
    assert_eq!(root.last_dirty_rects(), &[label_rect, moved_label]);
    assert_eq!(moved.commands.len(), initial.commands.len());

    let light = ThemeStyle::light_default();
    assert!(!root.is_dirty());
    let restyled = root.paint(&light);
    assert_eq!(root.last_repainted_widgets(), 3);
    assert_eq!(
        root.last_dirty_rects(),
        &[moved_label, button_rect, toggle_rect]
    );
    assert!(restyled.commands.iter().any(
        |c| matches!(c, DrawCommand::FillRect { rect: r, color, .. } if *r == button_rect && *color == light.primary)
    ));
    assert!(root.paint(&light).commands.is_empty());
}

#[test]
fn incremental_paint_never_caches_secret_widget_plaintext() {
    let mut root = UiRoot::new();
    let secret = root.insert(controls::text_input(""));
    let label = root.insert(controls::label("Hint"));
    root.set_rect(secret, rect(0.0, 120.0));
    root.set_rect(label, rect(140.0, 60.0));
    root.set_password(secret, true);
    press(&mut root, 10.0);
    root.dispatch_input(InputEvent::TextInput(TextEvent::Commit(
        "SuperSecret123".to_owned(),
    )));
    root.set_password(secret, false);
    let style = ThemeStyle::dark_default();
    let drawn = root.paint(&style);
    assert!(drawn
        .commands
        .iter()
        .any(|c| matches!(c, DrawCommand::Text { text, .. } if text == "SuperSecret123")));
    let debug = format!("{root:?}");
    assert!(!debug.contains("SuperSecret123"));
}
