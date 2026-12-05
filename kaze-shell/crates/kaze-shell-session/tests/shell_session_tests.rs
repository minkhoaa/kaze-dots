use kaze_config::config_types::Config;
use kaze_scripting::ui::ui_tree::{UiTreeNode, UiTreeValue};
use kaze_shell_session::lockscreen::{AuthState, LockAction, LockScreenView};
use kaze_shell_session::plugin_layer::PluginLayer;
use kaze_shell_session::polkit_dialog::{PolkitAction, PolkitDialog};
use kaze_shell_session::session_menu::{resolve_session_actions, SessionAction, SessionMenu};
use kaze_shell_session::settings_window::{SettingsTab, SettingsWindow};
use kaze_theme::palette::UiPalette;
use kaze_ui::input::{InputEvent, Modifiers};
use kaze_ui::{Point, Rect, ThemeStyle};
use std::collections::BTreeMap;

#[test]
fn lockscreen_masks_and_submits_password_and_clears_failure() {
    let mut view = LockScreenView::default();
    view.set_password("secret123");
    let draw = view.paint();
    assert!(!format!("{draw:?}").contains("secret123"));
    assert!(format!("{draw:?}").contains("*********"));
    assert_eq!(
        view.submit(),
        Some(LockAction::SubmitPassword("secret123".to_owned()))
    );
    view.set_password("wrong");
    view.authentication_failed();
    assert_eq!(view.auth_state, AuthState::Failed);
    assert_eq!(view.error_shake_offset, 8.0);
    assert_eq!(view.password_mask(), "");
}

#[test]
fn lockscreen_input_masks_edits_clears_and_submits() {
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 800.0,
        height: 600.0,
    };
    let mut view = LockScreenView::default();
    let text =
        |value: &str| InputEvent::TextInput(kaze_ui::input::TextEvent::Commit(value.to_owned()));
    let _ = view.handle_input(&text("secret"), bounds);
    assert_eq!(view.password_mask(), "******");
    let _ = view.handle_input(
        &InputEvent::KeyPress {
            key: "Backspace".into(),
            modifiers: Modifiers::default(),
        },
        bounds,
    );
    assert_eq!(view.password_mask(), "*****");
    let _ = view.handle_input(
        &InputEvent::KeyPress {
            key: "Escape".into(),
            modifiers: Modifiers::default(),
        },
        bounds,
    );
    assert_eq!(view.password_mask(), "");
    assert_eq!(view.auth_state, AuthState::Idle);
    let _ = view.handle_input(&text("secret"), bounds);
    assert_eq!(
        view.handle_input(
            &InputEvent::KeyPress {
                key: "Return".into(),
                modifiers: Modifiers::default()
            },
            bounds
        ),
        Some(kaze_shell_session::lockscreen::LockScreenAction::SubmitPassword("secret".into()))
    );
}

#[test]
fn session_menu_and_polkit_support_keyboard_actions() {
    let mut menu = SessionMenu::default();
    assert_eq!(menu.key("ArrowDown"), None);
    assert_eq!(menu.selected(), SessionAction::Suspend);
    let mut dialog = PolkitDialog::default();
    dialog.identities = vec!["alice".to_owned(), "admin".to_owned()];
    dialog.set_password("pw");
    assert_eq!(dialog.password_mask(), "**");
    assert_eq!(
        dialog.key("Enter"),
        Some(PolkitAction::Authenticate {
            identity: "alice".to_owned(),
            password: "pw".to_owned()
        })
    );
    assert_eq!(dialog.key("Escape"), Some(PolkitAction::Cancel));
}

#[test]
fn settings_registry_searches_config_keys_and_titles() {
    let settings = SettingsWindow::new(Config::default());
    let rows = settings.registry();
    assert!(!rows.is_empty());
    let row = rows.first().expect("serialized config has setting entries");
    assert!(settings
        .search(&row.title.to_uppercase())
        .iter()
        .any(|item| item.config_key == row.config_key));
    let rendered = settings.render(
        &ThemeStyle::from(&UiPalette::default()),
        Rect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        },
    );
    assert!(!rendered.1.commands.is_empty());
}

#[test]
fn session_action_resolution_respects_enabled_rows_and_custom_commands() {
    let config = Config::default();
    let defaults = config.shell.session.actions.clone();
    let mut custom = defaults[1].clone();
    custom.action = "command".to_owned();
    custom.command = Some("  ".to_owned());
    let resolved = resolve_session_actions(&[custom], &defaults);
    assert!(!resolved.is_empty());
    assert!(resolved
        .iter()
        .all(|row| row.action != SessionAction::Command));
}

#[test]
fn settings_switch_tabs_and_emit_patches() {
    let mut settings = SettingsWindow::new(Config::default());
    settings.select_tab(SettingsTab::Plugins);
    settings.toggle("plugins.enabled", true);
    settings.slider("bar.opacity", 0.5);
    assert_eq!(settings.active_tab(), SettingsTab::Plugins);
    assert_eq!(settings.drain_patches().len(), 2);
}

#[test]
fn settings_pointer_switches_tabs_and_toggles_boolean_settings() {
    let mut settings = SettingsWindow::new(Config::default());
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 900.0,
        height: 700.0,
    };
    let tab_pt = Point {
        x: 60.0,
        y: 78.0 + 2.0 * 36.0 + 10.0,
    };
    settings.handle_pointer(
        InputEvent::Press {
            position: tab_pt,
            button: 1,
        },
        bounds,
    );
    settings.handle_pointer(
        InputEvent::Release {
            position: tab_pt,
            button: 1,
        },
        bounds,
    );
    assert_eq!(settings.active_tab(), SettingsTab::Bar);
    let entries: Vec<_> = settings
        .registry()
        .into_iter()
        .filter(|entry| entry.section == SettingsTab::Bar)
        .collect();
    let (index, entry) = entries
        .iter()
        .enumerate()
        .find(|(_, entry)| {
            entry.value_type == kaze_shell_session::settings_window::SettingValueType::Boolean
        })
        .expect("bar has a boolean setting");
    let row_pt = Point {
        x: 300.0,
        y: 56.0 + index as f32 * 60.0 + 20.0,
    };
    assert_eq!(
        settings.handle_pointer(
            InputEvent::Press {
                position: row_pt,
                button: 1,
            },
            bounds,
        ),
        None
    );
    let patch = settings.handle_pointer(
        InputEvent::Release {
            position: row_pt,
            button: 1,
        },
        bounds,
    );
    let (key, value) = patch.expect("boolean card click emits a patch");
    assert_eq!(key, entry.config_key);
    assert_eq!(
        settings
            .drain_patches()
            .last()
            .map(|patch| patch.path.clone()),
        Some(key)
    );
    assert!(value == "true" || value == "false");
}

#[test]
fn session_pointer_hover_and_click_select_exact_action() {
    let mut menu = SessionMenu::default();
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        width: 900.0,
        height: 600.0,
    };
    let point = Point { x: 290.0, y: 379.0 };
    menu.handle_pointer(InputEvent::Move(point), bounds);
    assert_eq!(menu.selected(), SessionAction::Hibernate);
    assert_eq!(
        menu.handle_pointer(
            InputEvent::Press {
                position: point,
                button: 1
            },
            bounds
        ),
        None
    );
    assert_eq!(
        menu.handle_pointer(
            InputEvent::Release {
                position: point,
                button: 1
            },
            bounds
        ),
        Some(SessionAction::Hibernate)
    );
}

#[test]
fn plugin_layer_converts_script_tree_to_draw_commands() {
    let mut tree = UiTreeNode {
        kind: "column".to_owned(),
        ..UiTreeNode::default()
    };
    let mut props = BTreeMap::new();
    props.insert(
        "text".to_owned(),
        UiTreeValue::String("Plugin label".to_owned()),
    );
    tree.children.push(UiTreeNode {
        kind: "label".to_owned(),
        props,
        ..UiTreeNode::default()
    });
    let mut layer = PluginLayer::from_tree(
        &tree,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 200.0,
        },
    );
    let style = ThemeStyle::from(&UiPalette::default());
    let draw = layer.paint(&style);
    assert!(draw
        .commands
        .iter()
        .any(|command| format!("{command:?}").contains("Plugin label")));
}

#[test]
fn settings_utf8_caret_nav_widget_inspector_and_color_picker_boundaries() {
    use kaze_config::config_types::WidgetConfig;
    use kaze_config::widget_setting_value::WidgetSettingValue;
    use kaze_render::core::styles::ColorF;
    use kaze_shell_session::dialogs::TextFieldBuffer;
    use kaze_shell_session::parity_session::{
        render_color_picker_state, render_settings_parity_with_extras, widget_inspector_fields,
        ColorPickerState, SettingsParity, SettingsParityExtras, SettingsSubview,
    };
    use kaze_ui::input::TextEvent;
    use kaze_ui::Palette;

    let mut buf = TextFieldBuffer::new("caf\u{00e9} bar");
    assert_eq!(buf.caret, "caf\u{00e9} bar".len());
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "Home".into(),
            modifiers: Modifiers::default(),
        },
        10,
    );
    assert_eq!(buf.caret, 0);
    for _ in 0..4 {
        buf.handle_input(
            &InputEvent::KeyPress {
                key: "Right".into(),
                modifiers: Modifiers::default(),
            },
            20,
        );
    }
    assert_eq!(buf.caret, "caf\u{00e9}".len());
    buf.handle_input(
        &InputEvent::KeyPress {
            key: "End".into(),
            modifiers: Modifiers::default(),
        },
        30,
    );
    assert_eq!(buf.caret, "caf\u{00e9} bar".len());

    let mut config = Config::default();
    let clock_fields = widget_inspector_fields(&config, "clock");
    assert!(clock_fields.iter().any(|(k, _)| k == "format"));
    let mut custom_widget = WidgetConfig::default();
    custom_widget
        .settings
        .insert("label".to_owned(), WidgetSettingValue::String("hi".into()));
    custom_widget
        .settings
        .insert("count".to_owned(), WidgetSettingValue::Integer(4));
    custom_widget
        .settings
        .insert("scale".to_owned(), WidgetSettingValue::Float(1.25));
    config.widgets.insert("custom".to_owned(), custom_widget);
    let (_, inspector_hits) = render_settings_parity_with_extras(
        &config,
        &SettingsParity::default(),
        &SettingsParityExtras {
            subview: SettingsSubview::WidgetInspector("custom"),
            ..SettingsParityExtras::default()
        },
        &Palette::dark_default(),
        1080,
        918,
    );
    assert!(inspector_hits
        .iter()
        .any(|h| h.id == "widget-setting:label"));
    assert!(inspector_hits
        .iter()
        .any(|h| h.id == "widget-setting:count-dec"));
    assert!(inspector_hits
        .iter()
        .any(|h| h.id == "widget-setting:count-inc"));
    assert!(inspector_hits
        .iter()
        .any(|h| h.id == "widget-setting:scale-dec"));
    assert!(inspector_hits
        .iter()
        .any(|h| h.id == "widget-setting:scale-inc"));

    let pal = Palette::dark_default();
    let mut picker = ColorPickerState::from_color(ColorF::rgba(1.0, 0.0, 0.0, 0.4));
    assert_eq!(picker.rgb_r_input.text, "255");
    assert_eq!(picker.hsl_h_input.text, "0");
    assert_eq!(picker.hsl_s_input.text, "100");
    assert_eq!(picker.hsl_l_input.text, "50");

    picker.apply_eyedropper_sample(ColorF::rgba(0.0, 1.0, 0.0, 1.0), true);
    assert!((picker.alpha - 0.4).abs() < 0.01);
    assert_eq!(picker.rgb_g_input.text, "255");
    assert_eq!(picker.hsl_h_input.text, "120");

    let (_, hits) = render_color_picker_state(&picker, &pal);
    let r_rect = hits
        .iter()
        .find(|h| h.id == "rgb-r")
        .map(|h| h.rect)
        .expect("rgb-r hit");
    picker.handle_input(
        &InputEvent::Press {
            position: Point {
                x: r_rect.x + 6.0,
                y: r_rect.y + 6.0,
            },
            button: 1,
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::KeyPress {
            key: "u".into(),
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        },
        &pal,
    );
    picker.handle_input(
        &InputEvent::TextInput(TextEvent::Commit("999".into())),
        &pal,
    );
    picker.handle_input(
        &InputEvent::KeyPress {
            key: "Return".into(),
            modifiers: Modifiers::default(),
        },
        &pal,
    );
    assert_eq!(picker.rgb_r_input.text, "255");
}
