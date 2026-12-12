use super::*;

impl ShellGuiState {
    pub(super) fn cleanup_closed_panel_state(&mut self) {
        if self.dmenu_active {
            self.dmenu_finished = Some(None);
        }
        if let Some(cookie) = self.polkit_cookie.take() {
            self.pending_media_net
                .push(LiveMediaNetCommand::CancelPolkit { cookie });
        }
        self.polkit_authenticating = false;
        self.polkit.set_password("");
        if let Some(prompt) = self.cc_network_prompt.take() {
            if !prompt.id.is_empty() {
                self.pending_media_net
                    .push(LiveMediaNetCommand::RespondNetworkSecret {
                        id: prompt.id,
                        username: String::new(),
                        password: None,
                    });
            }
        }
        if let Some(pair) = self.cc_bluetooth_pairing.take() {
            self.pending_media_net
                .push(LiveMediaNetCommand::RespondBluetoothPairing {
                    id: pair.id,
                    accepted: false,
                    response: String::new(),
                });
        }
        self.cc_reply_state = None;
        self.cc_audio_menu = None;
        self.cc_keyboard_focused_hit = None;
        self.cancel_session_countdown();
        self.session_keyboard_selected = false;
        self.annotation_overlay = None;
        self.annotation_preview = None;
        self.annotation_preview_dirty = false;
        self.region_overlay = None;
        self.pending_region_geom_tx = None;
        self.eyedropper_overlay = None;
        self.cancel_pending_screen_capture();
        self.switcher_suppress_ctrl_release = false;
        self.setup_file_dialog_open = false;
        self.avatar_file_dialog = None;
        self.active_dmenu_source_command = None;
        self.launcher_context_menu_index = None;
        self.launcher_drag_source = None;
        self.launcher_reorder_target = None;
        self.clipboard_confirm_delete = None;
        self.clipboard_confirm_clear = None;
        self.pending_settings_reset = None;
        self.settings_scrollbar_drag.release(true);
        self.settings_sidebar_drag.release(true);
        self.settings_menu_open = false;
        self.settings_text_input = None;
        self.wallpaper_monitor_menu_open = false;
        self.wallpaper_palette_menu_open = false;
        self.wallpaper_color_picker_open = false;
        self.confirm_dialog = None;
        self.plugin_layer_tree = None;
    }

    pub(super) fn cleanup_departing_panel_state(&mut self, prev: Option<&PanelId>) {
        if prev == self.panel_manager.active() {
            return;
        }
        match prev {
            Some(PanelId::Launcher) => {
                if self.dmenu_active {
                    self.dmenu_finished = Some(None);
                }
                self.active_dmenu_source_command = None;
                self.launcher_context_menu_index = None;
                self.launcher_drag_source = None;
                self.launcher_reorder_target = None;
            }
            Some(PanelId::ControlCenter) => {
                self.cancel_pending_network_and_bluetooth_prompts();
                self.cc_reply_state = None;
                self.cc_audio_menu = None;
                self.cc_keyboard_focused_hit = None;
            }
            Some(PanelId::Clipboard) => {
                self.clipboard_confirm_delete = None;
                self.clipboard_confirm_clear = None;
            }
            Some(PanelId::Switcher) => {
                self.switcher_suppress_ctrl_release = false;
            }
            Some(PanelId::Custom(name)) if name == "session" => {
                self.cancel_session_countdown();
                self.session_keyboard_selected = false;
            }
            Some(PanelId::Custom(name)) if name == "settings" => {
                self.pending_settings_reset = None;
                self.settings_scrollbar_drag.release(true);
                self.settings_sidebar_drag.release(true);
                self.settings_menu_open = false;
                self.settings_text_input = None;
                self.avatar_file_dialog = None;
            }
            Some(PanelId::Custom(name)) if name == "setup-wizard" => {
                self.setup_file_dialog_open = false;
            }
            Some(PanelId::Custom(name)) if name == "wallpaper" => {
                self.wallpaper_monitor_menu_open = false;
                self.wallpaper_palette_menu_open = false;
                self.wallpaper_color_picker_open = false;
            }
            Some(PanelId::Custom(name)) if name == "confirm" => {
                self.confirm_dialog = None;
            }
            Some(PanelId::Custom(name)) if name == "plugin-layer" => {
                self.plugin_layer_tree = None;
            }
            Some(PanelId::Custom(name)) if name == "annotate" => {
                self.annotation_overlay = None;
                self.annotation_preview = None;
                self.annotation_preview_dirty = false;
            }
            Some(PanelId::Custom(name)) if name == "region-capture" => {
                self.region_overlay = None;
                self.pending_region_geom_tx = None;
            }
            Some(PanelId::Custom(name)) if name == "eyedropper" => {
                self.eyedropper_overlay = None;
            }
            _ => {}
        }
    }

    pub(super) fn close_active_panel_with_cleanup(&mut self) {
        self.cleanup_closed_panel_state();
        self.close_panel_and_sync();
        self.dirty = true;
        self.mark_panel_dirty();
    }

    pub(super) fn try_handle_panel_escape(&mut self) -> bool {
        if matches!(self.panel_manager.active(), Some(PanelId::Launcher)) {
            if self.launcher_drag_source.take().is_some() {
                self.launcher_reorder_target = None;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.launcher_context_menu_index.take().is_some() {
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "settings"
        ) {
            if self.pending_settings_reset.take().is_some() || self.settings_menu_open {
                self.settings_menu_open = false;
                self.mark_panel_dirty();
                return true;
            }
            if self.settings_text_input.is_some() {
                self.settings_text_input = None;
                self.settings_focus = None;
                self.mark_panel_dirty();
                return true;
            }
            if self.settings_subview != 0 {
                self.settings_subview = 0;
                self.settings_target_bar = None;
                self.settings_target_widget = None;
                self.settings_text_input = None;
                self.settings_scroll = 0.0;
                self.mark_panel_dirty();
                return true;
            }
            if !self.settings.query().is_empty() {
                self.settings_search_input = TextInput::new("");
                self.settings_preedit.clear();
                self.settings.set_query("");
                self.settings_scroll = 0.0;
                self.mark_panel_dirty();
                return true;
            }
            if self
                .settings_focus
                .as_deref()
                .is_some_and(|f| f.starts_with("setting:") || f == "search")
            {
                self.settings_focus = None;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "color-picker"
        ) && self.color_picker_state.focused_field.is_some()
        {
            self.color_picker_state.focused_field = None;
            self.mark_panel_dirty();
            return true;
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "session"
        ) && (self.session_countdown.is_some()
            || self.session_menu.confirming()
            || self.session_menu.pending_confirm.is_some())
        {
            self.cancel_session_countdown();
            self.mark_panel_dirty();
            return true;
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "polkit"
        ) {
            if let Some(cookie) = self.polkit_cookie.take() {
                self.pending_media_net
                    .push(LiveMediaNetCommand::CancelPolkit { cookie });
            }
            self.polkit_authenticating = false;
            self.polkit.set_password("");
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::ControlCenter) | Some(PanelId::Notifications)
        ) {
            if self.cc_reply_state.take().is_some() {
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if let Some(prompt) = self.cc_network_prompt.take() {
                if !prompt.id.is_empty() {
                    self.pending_media_net
                        .push(LiveMediaNetCommand::RespondNetworkSecret {
                            id: prompt.id,
                            username: String::new(),
                            password: None,
                        });
                }
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if let Some(pair) = self.cc_bluetooth_pairing.take() {
                self.pending_media_net
                    .push(LiveMediaNetCommand::RespondBluetoothPairing {
                        id: pair.id,
                        accepted: false,
                        response: String::new(),
                    });
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.cc_audio_menu.take().is_some() {
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.cc_keyboard_focused_hit.take().is_some() {
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "avatar-picker"
        ) {
            self.avatar_file_dialog = None;
            self.panel_manager.open(PanelId::ControlCenter);
            self.mark_panel_dirty();
            return true;
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "annotate"
        ) {
            if let Some(overlay) = self.annotation_overlay.as_mut() {
                if overlay.has_active_gesture() {
                    overlay.cancel_gesture();
                    self.annotation_preview_dirty = true;
                    self.dirty = true;
                    self.mark_panel_dirty();
                    return true;
                }
            }
            self.annotation_overlay = None;
            self.annotation_preview = None;
            self.annotation_preview_dirty = false;
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "keybinds"
        ) {
            if !self.keybinds_input.value().is_empty() {
                self.keybinds_input.set_value("");
                self.keybinds_input.set_preedit("");
                self.keybinds_scroll = 0.0;
                self.keybinds_status.clear();
                self.sync_keybinds_selection();
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.keybinds_group.is_some() {
                self.keybinds_group = None;
                self.keybinds_scroll = 0.0;
                self.keybinds_status.clear();
                self.sync_keybinds_selection();
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(self.panel_manager.active(), Some(PanelId::Clipboard)) {
            if self.clipboard_confirm_clear.is_some() || self.clipboard_confirm_delete.is_some() {
                self.clipboard_confirm_clear = None;
                self.clipboard_confirm_delete = None;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if !self.clipboard_query.is_empty() {
                self.clipboard_query.clear();
                self.clipboard_preedit.clear();
                self.clipboard_editor.reset();
                self.clipboard_cursor = 0;
                self.clipboard_scroll = 0.0;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.clipboard_filter != extras::ClipboardFilter::All {
                self.clipboard_filter = extras::ClipboardFilter::All;
                self.clipboard_scroll = 0.0;
                self.clipboard_preview_scroll = 0.0;
                if let Some(&first) = self.clipboard_indices().first() {
                    self.clipboard.selected = first;
                }
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "wallpaper"
        ) {
            if self.wallpaper_monitor_menu_open
                || self.wallpaper_palette_menu_open
                || self.wallpaper_color_picker_open
            {
                self.wallpaper_monitor_menu_open = false;
                self.wallpaper_palette_menu_open = false;
                self.wallpaper_color_picker_open = false;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if !self.wallpaper_panel.query.is_empty() || !self.wallpaper_panel.preedit.is_empty() {
                self.wallpaper_panel.query.clear();
                self.wallpaper_panel.preedit.clear();
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.wallpaper_favorites_only {
                self.wallpaper_favorites_only = false;
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.wallpaper_subdir.is_some() {
                let _ = self.parity_wallpaper_action("navigate-up");
                self.wallpaper_panel.selected = 0;
                self.wallpaper_panel.scroll_offset = 0;
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(self.panel_manager.active(), Some(PanelId::Overview))
            && (!self.overview_capture.query().is_empty()
                || !self.overview_capture.preedit.is_empty())
        {
            self.overview_capture.reset();
            self.overview.selected = 0;
            self.dirty = true;
            self.mark_panel_dirty();
            return true;
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "theme-hub"
        ) && !self.theme_hub_input.value().is_empty()
        {
            self.theme_hub_input.set_value("");
            self.theme_hub_input.set_preedit("");
            self.theme_hub_scroll = 0.0;
            self.theme_hub_selected = (self.theme_hub_filtered_count() > 0).then_some(0);
            self.dirty = true;
            self.mark_panel_dirty();
            return true;
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "vm"
        ) {
            if self.vm_hub_armed_snap_delete.take().is_some() {
                self.vm_hub_status.clear();
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.vm_hub_armed_delete.take().is_some() {
                self.vm_hub_status.clear();
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.vm_hub_snaps_vm.is_some() {
                self.reset_vm_hub_snapshots();
                self.vm_hub_status.clear();
                let max = self.vm_hub_max_scroll();
                self.vm_hub_scroll = self.vm_hub_scroll.clamp(0.0, max);
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
            if self.vm_hub_tab == extras::VmHubTab::Create
                && !self.vm_hub_name_input.value().is_empty()
            {
                self.vm_hub_name_input.set_value("");
                self.vm_hub_name_input.set_preedit("");
                self.vm_hub_status.clear();
                self.dirty = true;
                self.mark_panel_dirty();
                return true;
            }
        }
        if matches!(
            self.panel_manager.active(),
            Some(PanelId::Custom(name)) if name == "setup-wizard"
        ) && self.setup_file_dialog_open
        {
            self.setup_file_dialog_open = false;
            self.dirty = true;
            self.mark_panel_dirty();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod cycle5c_tests {
    use super::*;
    use kaze_ui::input::Modifiers;

    #[test]
    fn launcher_escape_cancels_drag_and_context_menu_before_closing_panel() {
        let esc = || InputEvent::KeyPress {
            key: "Escape".to_owned(),
            modifiers: Modifiers::default(),
        };

        let mut state = ShellGuiState::new();
        assert!(state.handle_action("panel-open launcher").is_ok());
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));

        state.launcher_drag_source = Some(0);
        state.launcher_reorder_target = Some(2);
        assert!(state.handle_input("kaze-panel", esc()));
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));
        assert!(state.launcher_drag_source.is_none());
        assert!(state.launcher_reorder_target.is_none());

        assert!(state.handle_input("kaze-panel", esc()));
        assert!(state.panel_manager.active().is_none());

        assert!(state.handle_action("panel-open launcher").is_ok());
        state.launcher_context_menu_index = Some(1);
        assert!(state.handle_input("kaze-panel", esc()));
        assert_eq!(state.panel_manager.active(), Some(&PanelId::Launcher));
        assert!(state.launcher_context_menu_index.is_none());

        assert!(state.handle_input("kaze-panel", esc()));
        assert!(state.panel_manager.active().is_none());
    }

    #[test]
    fn cleanup_closed_panel_state_clears_settings_wallpaper_dialog_and_plugin_state() {
        let mut state = ShellGuiState::new();
        state.active_dmenu_source_command = Some("kaze-display --menu".to_owned());
        state.settings_scrollbar_drag.active_id = Some("settings-scrollbar".to_owned());
        state.settings_sidebar_drag.active_id = Some("sidebar-scroll".to_owned());
        state.settings_menu_open = true;
        state.settings_text_input = Some(("theme.mode".to_owned(), TextInput::new("dark")));
        state.wallpaper_monitor_menu_open = true;
        state.wallpaper_palette_menu_open = true;
        state.wallpaper_color_picker_open = true;
        state.confirm_dialog = Some((ConfirmDialog::new("T", "M"), "act".to_owned()));
        state.plugin_layer_tree = Some(UiTreeNode {
            kind: "column".to_owned(),
            key: "root".to_owned(),
            props: std::collections::BTreeMap::new(),
            children: Vec::new(),
        });

        state.cleanup_closed_panel_state();

        assert!(state.active_dmenu_source_command.is_none());
        assert!(state.settings_scrollbar_drag.active_id.is_none());
        assert!(state.settings_sidebar_drag.active_id.is_none());
        assert!(!state.settings_menu_open);
        assert!(state.settings_text_input.is_none());
        assert!(!state.wallpaper_monitor_menu_open);
        assert!(!state.wallpaper_palette_menu_open);
        assert!(!state.wallpaper_color_picker_open);
        assert!(state.confirm_dialog.is_none());
        assert!(state.plugin_layer_tree.is_none());
    }

    #[test]
    fn cleanup_departing_panel_state_only_cleans_left_panel() {
        let mut state = ShellGuiState::new();
        state.panel_manager.open(PanelId::Custom("confirm".into()));
        state.confirm_dialog = Some((ConfirmDialog::new("T", "M"), "act".to_owned()));
        let same_prev = Some(PanelId::Custom("confirm".into()));
        state.cleanup_departing_panel_state(same_prev.as_ref());
        assert!(state.confirm_dialog.is_some());

        state
            .panel_manager
            .open(PanelId::Custom("wallpaper".into()));
        state.wallpaper_monitor_menu_open = true;
        state.cleanup_departing_panel_state(same_prev.as_ref());
        assert!(state.confirm_dialog.is_none());
        assert!(state.wallpaper_monitor_menu_open);

        let wp_prev = Some(PanelId::Custom("wallpaper".into()));
        state.panel_manager.open(PanelId::Launcher);
        state.cleanup_departing_panel_state(wp_prev.as_ref());
        assert!(!state.wallpaper_monitor_menu_open);

        state.launcher_context_menu_index = Some(2);
        state.launcher_drag_source = Some(0);
        state.launcher_reorder_target = Some(1);
        state.active_dmenu_source_command = Some("kaze-keys --menu".to_owned());
        let launcher_prev = Some(PanelId::Launcher);
        state.panel_manager.open(PanelId::ControlCenter);
        state.cleanup_departing_panel_state(launcher_prev.as_ref());
        assert!(state.launcher_context_menu_index.is_none());
        assert!(state.launcher_drag_source.is_none());
        assert!(state.launcher_reorder_target.is_none());
        assert!(state.active_dmenu_source_command.is_none());

        state.cc_reply_state = Some((1, TextInput::new("hi"), "reply".to_owned()));
        let cc_prev = Some(PanelId::ControlCenter);
        state.panel_manager.open(PanelId::Clipboard);
        state.cleanup_departing_panel_state(cc_prev.as_ref());
        assert!(state.cc_reply_state.is_none());

        state.push_clipboard_text_entry("entry".to_owned());
        state.request_clipboard_delete(0, false);
        assert!(state.clipboard_confirm_delete.is_some());
        state.clipboard_confirm_clear = Some(state.clipboard_generation);
        let clip_prev = Some(PanelId::Clipboard);
        state.panel_manager.open(PanelId::Custom("session".into()));
        state.cleanup_departing_panel_state(clip_prev.as_ref());
        assert!(state.clipboard_confirm_delete.is_none());
        assert!(state.clipboard_confirm_clear.is_none());

        state.session_countdown = Some((0, Instant::now() + Duration::from_secs(5), 5.0));
        state.session_pending_entry = SessionParity::from_config(&state.settings.config)
            .entries
            .first()
            .cloned();
        let sess_prev = Some(PanelId::Custom("session".into()));
        state.panel_manager.open(PanelId::Calendar);
        state.cleanup_departing_panel_state(sess_prev.as_ref());
        assert!(state.session_countdown.is_none());
        assert!(state.session_pending_entry.is_none());
    }
}
