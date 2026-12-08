use super::*;

impl ShellGuiState {
    pub(super) fn close_tray_menu(&mut self) {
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
        self.tray_menu_scroll = 0.0;
        self.tray_submenu_path.clear();
        self.tray_submenu_hovered.clear();
        self.tray_submenu_scroll.clear();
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

    pub(super) fn handle_tray_menu_input(
        &mut self,
        surface_id: &str,
        depth: usize,
        event: InputEvent,
        scroll_meta: Option<ScrollMeta>,
    ) -> bool {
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
        let menu = TrayMenu::level_with_interaction(items, 220, &self.style, hovered, scroll);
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
            let first_child = if select_first_enabled {
                TrayMenu::children_at(items, idx).and_then(|children| {
                    TrayMenu::level_with_interaction(children, 220, &state.style, None, 0.0)
                        .enabled_entries()
                        .first()
                        .map(|(child_idx, _)| *child_idx)
                })
            } else {
                None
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
                state.tray_submenu_scroll.push(0.0);
                state.mark_tray_dirty();
            } else if select_first_enabled {
                if let Some(slot) = state.tray_submenu_hovered.get_mut(effective_depth) {
                    if slot.is_none() {
                        *slot = first_child;
                        state.mark_tray_dirty();
                    }
                }
            }
        };
        match event {
            InputEvent::Move(position) => {
                let next = menu.hovered_index(position.x, position.y);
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
                            open_child(self, idx, true);
                            self.mark_tray_dirty();
                            return true;
                        }
                        self.close_tray_menu();
                        self.dispatch_tray_menu_item(&active_menu, menu_item_id);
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
                if let Some((idx, menu_item_id, enabled)) = menu.hit_entry(position.x, position.y) {
                    if !enabled {
                        return true;
                    }
                    if menu.entry_has_children(idx) {
                        open_child(self, idx, false);
                        return true;
                    }
                    if self.click_on_release {
                        self.pressed_target = Some(PressedTarget {
                            surface_id: surface_id.to_owned(),
                            button: 0x110,
                            hit_id: format!("{menu_item_id}"),
                            rect: Rect {
                                x: 0.0,
                                y: 0.0,
                                width: 220.0,
                                height: 10_000.0,
                            },
                        });
                        return true;
                    }
                    self.close_tray_menu();
                    self.dispatch_tray_menu_item(&active_menu, menu_item_id);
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
                if let Some((idx, menu_item_id, enabled)) = menu.hit_entry(position.x, position.y) {
                    if !enabled {
                        return true;
                    }
                    if target.hit_id == format!("{menu_item_id}") && !menu.entry_has_children(idx) {
                        self.close_tray_menu();
                        self.dispatch_tray_menu_item(&active_menu, menu_item_id);
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}
