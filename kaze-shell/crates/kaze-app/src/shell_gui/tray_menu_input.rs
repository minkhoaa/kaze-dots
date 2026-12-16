use super::*;

const TRAY_MENU_WIDTH: u32 = 220;

impl ShellGuiState {
    pub(super) fn close_tray_menu(&mut self) {
        self.tray_bar = None;
        if let Some(active) = self.active_tray_menu.take() {
            if !active.menu_path.is_empty() && !active.item_id.starts_with("__") {
                self.pending_tray_commands.push(LiveTrayCommand::CloseMenu {
                    item_id: active.item_id,
                    menu_path: active.menu_path,
                });
            }
        }
        self.dock_context_menu = None;
        self.tray_menu_hovered = None;
        self.tray_menu_keyboard_focus = false;
        self.tray_menu_scroll = 0.0;
        self.motion.clear_tray_scrolls_from(0);
        self.tray_submenu_path.clear();
        self.tray_submenu_hovered.clear();
        self.tray_submenu_scroll.clear();
        if self.pressed_target.as_ref().is_some_and(|t| {
            t.surface_id == "kaze-tray-menu" || t.surface_id.starts_with("kaze-tray-submenu-")
        }) {
            self.pressed_target = None;
        }
        self.mark_tray_dirty();
    }

    pub(super) fn reconcile_tray_menu_with_items(&mut self) {
        let should_close = self.active_tray_menu.as_ref().is_some_and(|active| {
            !active.item_id.starts_with("__")
                && !self.tray_items.iter().any(|id| id == &active.item_id)
        });
        if should_close {
            self.close_tray_menu();
        }
    }

    fn tray_items_at_depth<'a>(
        root: &'a [kaze_shell_bar::tray_menu::TrayMenuItem],
        path: &[usize],
        depth: usize,
    ) -> Option<&'a [kaze_shell_bar::tray_menu::TrayMenuItem]> {
        let mut items = root;
        for &idx in path.iter().take(depth) {
            items = TrayMenu::children_at(items, idx)?;
        }
        Some(items)
    }

    pub(super) fn tray_level_width(&self, menu: &ActiveTrayMenu, depth: usize) -> u32 {
        if depth == 0 && menu.item_id == "__tray_drawer__" {
            let cfg = kaze_shell_bar::widgets_rich::resolve_tray_config(
                self.settings.config.widgets.get("tray"),
            );
            kaze_shell_bar::widgets_rich::compute_tray_drawer_layout(&cfg, menu.view.items.len())
                .width
                .ceil()
                .max(180.0) as u32
        } else {
            TRAY_MENU_WIDTH
        }
    }

    pub(super) fn reveal_tray_keyboard_focus(&mut self) {
        if !self.tray_menu_keyboard_focus {
            return;
        }
        let Some(active) = &self.active_tray_menu else {
            return;
        };
        let mut entries = active.view.items.as_slice();
        for depth in 0..=self.tray_submenu_path.len() {
            let child = self.tray_submenu_path.get(depth).copied();
            let hover = if depth == 0 {
                self.tray_menu_hovered
            } else {
                self.tray_submenu_hovered.get(depth - 1).copied().flatten()
            };
            let width = self.tray_level_width(active, depth);
            let scroll = if depth == 0 {
                &mut self.tray_menu_scroll
            } else {
                &mut self.tray_submenu_scroll[depth - 1]
            };
            if let Some(index) = child.or(hover) {
                let menu =
                    TrayMenu::level_with_interaction(entries, width, &self.style, hover, *scroll);
                if menu.enabled_entries().iter().any(|&(i, _)| i == index) {
                    *scroll = menu.scroll_to_entry(index);
                }
            }
            let Some(children) = child.and_then(|index| TrayMenu::children_at(entries, index))
            else {
                break;
            };
            entries = children;
        }
    }

    pub(super) fn handle_tray_menu_input(
        &mut self,
        surface_id: &str,
        depth: usize,
        event: InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
        if self.locked {
            if self.active_tray_menu.is_some() {
                self.close_tray_menu();
            }
            return false;
        }
        let Some(active_menu) = self.active_tray_menu.clone() else {
            return false;
        };
        let effective_depth = if matches!(event, InputEvent::KeyPress { .. }) {
            self.tray_submenu_path.len()
        } else {
            depth
        };
        let Some(items) = Self::tray_items_at_depth(
            &active_menu.view.items,
            &self.tray_submenu_path,
            effective_depth,
        ) else {
            return false;
        };
        let hovered = if effective_depth == 0 {
            self.tray_menu_hovered
        } else {
            self.tray_submenu_hovered
                .get(effective_depth - 1)
                .copied()
                .flatten()
        };
        let scroll = if effective_depth == 0 {
            self.tray_menu_scroll
        } else {
            self.tray_submenu_scroll
                .get(effective_depth - 1)
                .copied()
                .unwrap_or(0.0)
        };
        let offset = match &event {
            InputEvent::Move(_) | InputEvent::Press { .. } | InputEvent::Release { .. } => self
                .motion
                .rendered_tray_scroll(&active_menu.item_id, effective_depth)
                .unwrap_or(scroll),
            _ => scroll,
        };
        let width = self
            .motion
            .rendered_tray_width(&active_menu.item_id, effective_depth)
            .unwrap_or_else(|| self.tray_level_width(&active_menu, effective_depth));
        let menu = TrayMenu::level_with_interaction(items, width, &self.style, hovered, offset);
        let hit_at = |p| {
            self.motion
                .tray_source_point(&active_menu.item_id, effective_depth, p)
                .and_then(|point| menu.hit_entry(point.x, point.y))
        };
        let set_hovered = |state: &mut Self, next: Option<usize>| {
            if effective_depth == 0 {
                state.tray_menu_hovered = next;
            } else {
                if state.tray_submenu_hovered.len() < effective_depth {
                    state.tray_submenu_hovered.resize(effective_depth, None);
                }
                state.tray_submenu_hovered[effective_depth - 1] = next;
            }
        };
        let set_scroll = |state: &mut Self, next_scroll: f32| {
            if effective_depth == 0 {
                state.tray_menu_scroll = next_scroll;
            } else {
                if state.tray_submenu_scroll.len() < effective_depth {
                    state.tray_submenu_scroll.resize(effective_depth, 0.0);
                }
                state.tray_submenu_scroll[effective_depth - 1] = next_scroll;
            }
        };
        let open_child = |state: &mut Self, idx: usize, select_first_enabled: bool| {
            let changed = state.tray_submenu_path.get(effective_depth).copied() != Some(idx)
                || state.tray_submenu_path.len() != effective_depth + 1;
            let (first_child, child_scroll) = if select_first_enabled {
                TrayMenu::children_at(items, idx)
                    .and_then(|children| {
                        let menu = TrayMenu::level_with_interaction(
                            children,
                            TRAY_MENU_WIDTH,
                            &state.style,
                            None,
                            0.0,
                        );
                        let &(first, _) = menu.enabled_entries().first()?;
                        Some((Some(first), menu.scroll_to_entry(first)))
                    })
                    .unwrap_or_default()
            } else {
                (None, 0.0)
            };
            if changed {
                if let Some(
                    TrayMenuItem::Entry {
                        id: menu_item_id, ..
                    }
                    | TrayMenuItem::ToggleEntry {
                        id: menu_item_id, ..
                    },
                ) = items
                    .iter()
                    .filter(|item| !matches!(item, TrayMenuItem::Separator))
                    .nth(idx)
                {
                    if !active_menu.menu_path.is_empty() && !active_menu.item_id.starts_with("__") {
                        state
                            .pending_tray_commands
                            .push(LiveTrayCommand::AboutToShow {
                                item_id: active_menu.item_id.clone(),
                                menu_path: active_menu.menu_path.clone(),
                                menu_item_id: *menu_item_id,
                                anchor_x: active_menu.anchor_x,
                                anchor_y: active_menu.anchor_y,
                            });
                    }
                }
                state.tray_submenu_path.truncate(effective_depth);
                state.tray_submenu_path.push(idx);
                state.tray_submenu_hovered.truncate(effective_depth);
                state.tray_submenu_hovered.push(first_child);
                state.tray_submenu_scroll.truncate(effective_depth);
                state.tray_submenu_scroll.push(child_scroll);
                state.motion.clear_tray_scrolls_from(effective_depth + 1);
                state.mark_tray_dirty();
            } else if select_first_enabled {
                if let Some(slot) = state.tray_submenu_hovered.get_mut(effective_depth) {
                    if slot.is_none() {
                        *slot = first_child;
                        if let Some(scroll) = state.tray_submenu_scroll.get_mut(effective_depth) {
                            *scroll = child_scroll;
                        }
                        state.mark_tray_dirty();
                    }
                }
            }
        };
        match event {
            InputEvent::Move(position) => {
                self.tray_menu_keyboard_focus = false;
                let next = hit_at(position).and_then(|(idx, _, enabled)| enabled.then_some(idx));
                let mut changed = next != hovered;
                if changed {
                    set_hovered(self, next);
                }
                if let Some(idx) = next {
                    if menu.entry_has_children(idx) {
                        open_child(self, idx, false);
                        changed = true;
                    } else if self.tray_submenu_path.len() > effective_depth {
                        self.tray_submenu_path.truncate(effective_depth);
                        self.tray_submenu_hovered.truncate(effective_depth);
                        self.tray_submenu_scroll.truncate(effective_depth);
                        changed = true;
                    }
                }
                if changed {
                    self.mark_tray_dirty();
                }
                changed
            }
            InputEvent::Leave => {
                if self.tray_submenu_path.len() <= effective_depth && hovered.is_some() {
                    set_hovered(self, None);
                    self.mark_tray_dirty();
                    return true;
                }
                false
            }
            InputEvent::Scroll { dy, .. } if dy != 0.0 => {
                let delta = Self::scroll_step_px(dy, scroll_meta, 30.0);
                let next = (scroll + delta).clamp(0.0, menu.max_scroll());
                if (next - scroll).abs() > 0.1 {
                    self.tray_menu_keyboard_focus = false;
                    set_scroll(self, next);
                    self.mark_tray_dirty();
                    return true;
                }
                false
            }
            InputEvent::KeyPress { ref key, .. } => match key.as_str() {
                "Escape" => {
                    if !self.tray_submenu_path.is_empty() {
                        self.tray_submenu_path.pop();
                        self.tray_submenu_hovered
                            .truncate(self.tray_submenu_path.len());
                        self.tray_submenu_scroll
                            .truncate(self.tray_submenu_path.len());
                        self.mark_tray_dirty();
                    } else {
                        self.close_tray_menu();
                    }
                    true
                }
                "Left" | "ArrowLeft" => {
                    if !self.tray_submenu_path.is_empty() {
                        self.tray_submenu_path.pop();
                        self.tray_submenu_hovered
                            .truncate(self.tray_submenu_path.len());
                        self.tray_submenu_scroll
                            .truncate(self.tray_submenu_path.len());
                        self.mark_tray_dirty();
                        true
                    } else {
                        false
                    }
                }
                "Right" | "ArrowRight" => {
                    if let Some(idx) = hovered.filter(|&i| menu.entry_has_children(i)) {
                        self.tray_menu_keyboard_focus = true;
                        open_child(self, idx, true);
                        self.mark_tray_dirty();
                        return true;
                    }
                    false
                }
                "Home" | "End" => {
                    let enabled = menu.enabled_entries();
                    if enabled.is_empty() {
                        return false;
                    }
                    let next_idx = if key == "Home" {
                        enabled[0].0
                    } else {
                        enabled[enabled.len() - 1].0
                    };
                    self.tray_menu_keyboard_focus = true;
                    set_hovered(self, Some(next_idx));
                    let next_scroll = menu.scroll_to_entry(next_idx);
                    set_scroll(self, next_scroll);
                    self.mark_tray_dirty();
                    true
                }
                "Down" | "ArrowDown" | "Up" | "ArrowUp" => {
                    let enabled = menu.enabled_entries();
                    if enabled.is_empty() {
                        return false;
                    }
                    let cur = hovered.and_then(|h| enabled.iter().position(|(idx, _)| *idx == h));
                    let next_pos = if matches!(key.as_str(), "Down" | "ArrowDown") {
                        cur.map_or(0, |p| (p + 1) % enabled.len())
                    } else {
                        cur.map_or(enabled.len() - 1, |p| {
                            (p + enabled.len() - 1) % enabled.len()
                        })
                    };
                    let next_idx = enabled[next_pos].0;
                    self.tray_menu_keyboard_focus = true;
                    set_hovered(self, Some(next_idx));
                    let next_scroll = menu.scroll_to_entry(next_idx);
                    set_scroll(self, next_scroll);
                    self.mark_tray_dirty();
                    true
                }
                "Return" | "Enter" | "KP_Enter" | "space" | " " => {
                    let enabled = menu.enabled_entries();
                    let chosen = hovered
                        .and_then(|h| {
                            enabled
                                .iter()
                                .find(|(idx, _)| *idx == h)
                                .map(|&(idx, id)| (idx, id))
                        })
                        .or_else(|| enabled.first().copied());
                    if let Some((idx, menu_item_id)) = chosen {
                        if menu.entry_has_children(idx) {
                            self.tray_menu_keyboard_focus = true;
                            open_child(self, idx, true);
                            self.mark_tray_dirty();
                            return true;
                        }
                        self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                        self.close_tray_menu();
                        return true;
                    }
                    false
                }
                _ => false,
            },
            InputEvent::Press {
                position,
                button: 0x110 | 1,
            } => {
                if let Some((idx, menu_item_id, enabled)) = hit_at(position) {
                    if !enabled {
                        return true;
                    }
                    self.tray_menu_keyboard_focus = false;
                    if menu.entry_has_children(idx) {
                        open_child(self, idx, false);
                        return true;
                    }
                    if self.click_on_release {
                        self.pressed_target = Some(PressedTarget {
                            panel_item: None,
                            surface_id: surface_id.to_owned(),
                            button: 0x110,
                            hit_id: format!("{menu_item_id}"),
                            rect: Rect {
                                x: 0.0,
                                y: 0.0,
                                width: width as f32,
                                height: 10_000.0,
                            },
                        });
                        return true;
                    }
                    self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                    self.close_tray_menu();
                    return true;
                }
                false
            }
            InputEvent::Release {
                position,
                button: 0x110 | 1,
            } if self.click_on_release => {
                let pressed = self.pressed_target.take();
                let Some(target) = pressed.filter(|t| t.surface_id == surface_id) else {
                    return false;
                };
                if let Some((idx, menu_item_id, enabled)) = hit_at(position) {
                    if !enabled {
                        return true;
                    }
                    if target.hit_id == format!("{menu_item_id}") && !menu.entry_has_children(idx) {
                        self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                        self.close_tray_menu();
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod cycle5c_tests {
    use super::*;
    use kaze_shell_bar::dock::{DockContextMenuEntry, DockMenuEntryId};
    use kaze_ui::input::Modifiers;

    fn dock_menu_state(entry_id: DockMenuEntryId) -> ShellGuiState {
        let mut state = ShellGuiState::new();
        state.pinned_apps.clear();
        state.desktop_entries = vec![DesktopEntry {
            id: "org.example.app".to_owned(),
            name: "Example".to_owned(),
            exec: "true".to_owned(),
            icon: "example".to_owned(),
            path: PathBuf::from("/usr/share/applications/example.desktop"),
            ..DesktopEntry::default()
        }];
        state.running_windows = vec![LiveWindow {
            urgent: false,
            id: "win-1".to_owned(),
            title: "Example".to_owned(),
            app_id: "org.example.app".to_owned(),
            workspace: "1".to_owned(),
            focused: true,
        }];
        state.dock_context_menu = Some((
            "org.example.app".to_owned(),
            vec![DockContextMenuEntry {
                id: entry_id,
                label: "Action".to_owned(),
                icon: None,
                enabled: true,
            }],
        ));
        state.active_tray_menu = Some(ActiveTrayMenu {
            item_id: "__dock_menu__:org.example.app".to_owned(),
            menu_path: String::new(),
            anchor_x: 100,
            anchor_y: 100,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: true,
            view: TrayMenuView {
                items: vec![TrayMenuItem::Entry {
                    id: 1,
                    label: "Action".to_owned(),
                    enabled: true,
                    checked: None,
                    children: Vec::new(),
                }],
            },
        });
        state
    }

    fn menu_entry(id: i32, enabled: bool, children: Vec<TrayMenuItem>) -> TrayMenuItem {
        TrayMenuItem::Entry {
            id,
            label: format!("Item {id}"),
            enabled,
            checked: None,
            children,
        }
    }

    fn menu_state(items: Vec<TrayMenuItem>) -> ShellGuiState {
        let mut state = ShellGuiState::new();
        state.apply_tray_menu_loaded("demo".into(), "/menu".into(), 0, 0, None, Some(1), items);
        state.motion.enable_live(1.0);
        state.motion.sync_config(true, 1.0, false);
        state
    }

    #[test]
    fn tray_pointer_follows_rendered_row_not_scroll_target() {
        let position = Point { x: 84.0, y: 81.0 };
        for depth in [0, 1] {
            let rows = (1..=30).map(|id| menu_entry(id, true, vec![])).collect();
            let mut state = menu_state(if depth == 0 {
                rows
            } else {
                vec![menu_entry(31, true, rows)]
            });
            let surface = if depth == 0 {
                "kaze-tray-menu"
            } else {
                state.tray_submenu_path.push(0);
                state.tray_submenu_scroll.push(0.0);
                "kaze-tray-submenu-1"
            };
            state.click_on_release = true;
            state.motion.sync_tray_menu(Some("demo"), "top", depth);
            state.motion.sync_tray_scroll(depth, 0.0);
            let wheel = InputEvent::Scroll {
                position,
                dx: 0.0,
                dy: 1.0,
            };
            assert!(state.handle_tray_menu_input(surface, depth, wheel.clone(), None));
            assert_eq!(state.motion.sync_tray_scroll(depth, 30.0), 0.0);
            assert!(state.handle_tray_menu_input(surface, depth, InputEvent::Move(position), None));
            assert_eq!(
                if depth == 0 {
                    state.tray_menu_hovered
                } else {
                    state.tray_submenu_hovered[0]
                },
                Some(2)
            );
            assert!(state.handle_tray_menu_input(
                surface,
                depth,
                InputEvent::Press {
                    position,
                    button: 1
                },
                None
            ));
            assert_eq!(
                state
                    .pressed_target
                    .as_ref()
                    .expect("pressed tray entry")
                    .hit_id,
                "3"
            );
            assert!(state.handle_tray_menu_input(surface, depth, wheel, None));
            assert_eq!(
                if depth == 0 {
                    state.tray_menu_scroll
                } else {
                    state.tray_submenu_scroll[0]
                },
                60.0
            );
            assert!(state.handle_tray_menu_input(
                surface,
                depth,
                InputEvent::Release {
                    position,
                    button: 1
                },
                None
            ));
            assert!(matches!(
                state.pending_tray_commands.first(),
                Some(LiveTrayCommand::ClickMenuItem {
                    menu_item_id: 3,
                    ..
                })
            ));
            assert!(state.motion.rendered_tray_scroll("demo", depth).is_none());
        }
    }

    #[test]
    fn tray_opening_gates_hidden_presses_and_maps_move_and_release() {
        let mut state = menu_state((1..=4).map(|id| menu_entry(id, true, vec![])).collect());
        state.click_on_release = true;
        state.motion.sync_tray_menu(Some("demo"), "top", 0);
        state.motion.sync_tray_scroll(0, 0.0);
        let scene =
            kaze_render::Scene::new(220, 132).with_transition(kaze_render::SurfaceTransition {
                pivot_x: 110.0,
                scale_x: 0.94,
                scale_y: 0.94,
                translate_y: -7.0,
                clip_rect: Some(kaze_render::Rect::new(64.15, -7.0, 91.7, 73.04)),
                clip_radii: [12.0; 4],
                ..Default::default()
            });
        state.motion.record_tray_pose(0, &scene);
        let surface = "kaze-tray-menu";
        let p = Point { x: 110.0, y: 32.4 };
        let hidden = Point { x: 12.0, y: 12.0 };
        let press = |position| InputEvent::Press {
            position,
            button: 1,
        };
        let release = |position| InputEvent::Release {
            position,
            button: 1,
        };
        assert!(!state.handle_tray_menu_input(surface, 0, press(hidden), None));
        assert!(state.handle_tray_menu_input(surface, 0, InputEvent::Move(p), None));
        assert_eq!(state.tray_menu_hovered, Some(1));
        assert!(state.handle_tray_menu_input(surface, 0, press(p), None));
        assert!(!state.handle_tray_menu_input(surface, 0, release(hidden), None));
        assert!(state.pressed_target.is_none());
        assert!(state.pending_tray_commands.is_empty());
        assert!(state.handle_tray_menu_input(surface, 0, press(p), None));
        assert!(state.handle_tray_menu_input(surface, 0, release(p), None));
        assert!(matches!(
            state.pending_tray_commands.first(),
            Some(LiveTrayCommand::ClickMenuItem {
                menu_item_id: 2,
                ..
            })
        ));
    }

    #[test]
    fn tray_pointer_without_matching_render_uses_current_menu_scroll() {
        let mut state = menu_state((1..=30).map(|id| menu_entry(id, true, vec![])).collect());
        state.tray_menu_scroll = 30.0;
        state.motion.sync_tray_menu(Some("previous"), "top", 0);
        state.motion.sync_tray_scroll(0, 0.0);
        let p = Point { x: 84.0, y: 81.0 };
        assert!(state.handle_tray_menu_input("kaze-tray-menu", 0, InputEvent::Move(p), None));
        assert_eq!(state.tray_menu_hovered, Some(3));
        state.motion.sync_tray_menu(Some("demo"), "top", 0);
        assert_eq!(
            state.motion.sync_tray_scroll(0, state.tray_menu_scroll),
            30.0
        );
    }

    #[test]
    fn tray_keyboard_open_reveals_first_enabled_child_without_activation() {
        let key = |k: &str| InputEvent::KeyPress {
            key: k.into(),
            modifiers: Modifiers::default(),
        };
        for open in ["ArrowRight", "Return", "space"] {
            let rows: Vec<_> = (1..=30)
                .map(|id| menu_entry(id, id >= 25, vec![]))
                .collect();
            let mut state = menu_state(vec![menu_entry(31, true, rows.clone())]);
            for k in ["Home", open] {
                assert!(state.handle_tray_menu_input("kaze-tray-menu", 0, key(k), None));
            }
            assert_eq!(state.tray_submenu_hovered, [Some(24)]);
            let menu = TrayMenu::level_with_interaction(
                &rows,
                220,
                &state.style,
                Some(24),
                state.tray_submenu_scroll[0],
            );
            let (y, h) = menu.entry_visual_band(24).expect("visible tray entry");
            assert!(y >= 0.0 && y + h <= menu.size.1 as f32);
            assert!(!state
                .pending_tray_commands
                .iter()
                .any(|cmd| matches!(cmd, LiveTrayCommand::ClickMenuItem { .. })));
            assert!(state.handle_tray_menu_input("kaze-tray-menu", 0, key("Escape"), None));
            assert!(state.tray_submenu_path.is_empty());
            assert_eq!(state.tray_menu_hovered, Some(0));
        }
    }

    #[test]
    fn dock_menu_exit_keeps_its_opening_edge_across_repaints() {
        use kaze_config::config_types::{BarConfig, DockEdge};
        for edge in [
            DockEdge::Top,
            DockEdge::Left,
            DockEdge::Bottom,
            DockEdge::Right,
        ] {
            let mut state = dock_menu_state(DockMenuEntryId::TogglePin);
            state.settings.config.dock.position = edge;
            state.settings.config.bars = vec![BarConfig {
                position: "top".into(),
                ..Default::default()
            }];
            state.motion.enable_live(1.0);
            state.motion.set_gpu_transitions(true);
            let draw = |state: &mut ShellGuiState, id: &str| {
                state
                    .render_surface_specs(1920, 1080)
                    .into_iter()
                    .find(|(spec, _)| spec.id == id)
                    .expect("menu")
                    .1
                    .transition
                    .expect("transition")
            };
            let open = draw(&mut state, "kaze-tray-menu");
            state
                .motion
                .tick(Instant::now() + Duration::from_millis(50));
            state.close_tray_menu();
            for _ in 0..2 {
                let exit = draw(&mut state, "kaze-tray-menu-closing");
                assert_eq!((open.pivot_x, open.pivot_y), (exit.pivot_x, exit.pivot_y));
            }
        }
    }

    #[test]
    fn dock_context_menu_return_executes_action_and_closes() {
        let mut state = dock_menu_state(DockMenuEntryId::CloseAllWindows);
        let handled = state.handle_tray_menu_input(
            "kaze-tray-menu",
            0,
            InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: Modifiers::default(),
            },
            None,
        );
        assert!(handled);
        assert_eq!(state.pending_close_windows, vec!["win-1"]);
        assert!(state.active_tray_menu.is_none());
        assert!(state.dock_context_menu.is_none());
    }

    #[test]
    fn dock_context_menu_pointer_press_and_release_execute_and_clear_pressed_target() {
        let mut state = dock_menu_state(DockMenuEntryId::TogglePin);
        state.click_on_release = true;
        let items = state
            .active_tray_menu
            .as_ref()
            .expect("active menu")
            .view
            .items
            .clone();
        let menu = TrayMenu::level_with_interaction(&items, 220, &state.style, None, 0.0);
        let (y, h) = menu.entry_visual_band(0).expect("first entry band");
        let pt = Point {
            x: 40.0,
            y: y + h * 0.5,
        };
        assert!(state.handle_tray_menu_input(
            "kaze-tray-menu",
            0,
            InputEvent::Press {
                position: pt,
                button: 0x110,
            },
            None,
        ));
        assert!(state.pressed_target.is_some());
        assert!(state.handle_tray_menu_input(
            "kaze-tray-menu",
            0,
            InputEvent::Release {
                position: pt,
                button: 0x110,
            },
            None,
        ));
        assert_eq!(state.pinned_apps, vec!["org.example.app"]);
        assert!(state.active_tray_menu.is_none());
        assert!(state.pressed_target.is_none());

        let mut press_state = dock_menu_state(DockMenuEntryId::TogglePin);
        press_state.click_on_release = false;
        press_state.pressed_target = Some(PressedTarget {
            panel_item: None,
            surface_id: "kaze-tray-submenu-1".to_owned(),
            button: 0x110,
            hit_id: "1".to_owned(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 220.0,
                height: 40.0,
            },
        });
        assert!(press_state.handle_tray_menu_input(
            "kaze-tray-menu",
            0,
            InputEvent::Press {
                position: pt,
                button: 1,
            },
            None,
        ));
        assert_eq!(press_state.pinned_apps, vec!["org.example.app"]);
        assert!(press_state.active_tray_menu.is_none());
        assert!(press_state.pressed_target.is_none());
    }

    #[test]
    fn dbus_menu_emits_click_before_close_menu() {
        let mut state = ShellGuiState::new();
        state.active_tray_menu = Some(ActiveTrayMenu {
            item_id: ":1.42/StatusNotifierItem".to_owned(),
            menu_path: "/MenuBar".to_owned(),
            anchor_x: 10,
            anchor_y: 20,
            local_anchor_rect: None,
            output: None,
            serial: None,
            from_dock: false,
            view: TrayMenuView {
                items: vec![TrayMenuItem::Entry {
                    id: 7,
                    label: "Open".to_owned(),
                    enabled: true,
                    checked: None,
                    children: Vec::new(),
                }],
            },
        });
        assert!(state.handle_tray_menu_input(
            "kaze-tray-menu",
            0,
            InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: Modifiers::default(),
            },
            None,
        ));
        assert_eq!(state.pending_tray_commands.len(), 2);
        assert!(matches!(
            &state.pending_tray_commands[0],
            LiveTrayCommand::ClickMenuItem {
                menu_item_id: 7,
                ..
            }
        ));
        assert!(matches!(
            &state.pending_tray_commands[1],
            LiveTrayCommand::CloseMenu { .. }
        ));
    }

    #[test]
    fn locked_tray_menu_input_closes_active_menu_and_blocks_dispatch() {
        let mut state = dock_menu_state(DockMenuEntryId::CloseAllWindows);
        state.locked = true;
        let handled = state.handle_tray_menu_input(
            "kaze-tray-menu",
            0,
            InputEvent::KeyPress {
                key: "Return".to_owned(),
                modifiers: Modifiers::default(),
            },
            None,
        );
        assert!(!handled);
        assert!(state.active_tray_menu.is_none());
        assert!(state.pending_close_windows.is_empty());
    }
}
