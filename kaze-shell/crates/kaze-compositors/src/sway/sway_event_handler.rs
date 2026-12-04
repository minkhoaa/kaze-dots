use std::io;

use super::{
    sway_keyboard_backend as keyboard, sway_output_backend as output, sway_runtime::*,
    sway_workspace_backend as workspace,
};
use crate::compositor_event_subscriptions::Changes;
use crate::keyboard_backend::KeyboardLayoutState;
use crate::output_backend::OutputState;
use crate::unix_socket::invalid;
use crate::wire::{flag, json};
use crate::workspace_backend::WorkspaceSnapshot;

#[derive(Debug, Default)]
pub struct State {
    pub workspaces: WorkspaceSnapshot,
    pub keyboard: Option<KeyboardLayoutState>,
    pub outputs: OutputState,
    subscribed: bool,
}

impl State {
    pub fn message(&mut self, frame: Frame) -> io::Result<(Changes, Vec<u32>)> {
        let value = json(&frame.payload)?;
        let result = match frame.kind {
            SUBSCRIBE => {
                if !flag(&value, "success") {
                    return Err(invalid("sway refused IPC subscription"));
                }
                self.subscribed = true;
                (
                    Changes::CONNECTION,
                    vec![GET_WORKSPACES, GET_TREE, GET_INPUTS, GET_OUTPUTS],
                )
            }
            GET_WORKSPACES => {
                workspace::load_workspaces(&mut self.workspaces, &value)
                    .ok_or_else(|| invalid("invalid sway workspaces"))?;
                (Changes::WORKSPACES, vec![])
            }
            GET_TREE => {
                workspace::load_tree(&mut self.workspaces, &value)
                    .ok_or_else(|| invalid("invalid sway tree"))?;
                (Changes::WINDOWS | Changes::WORKSPACES, vec![])
            }
            GET_INPUTS => {
                self.keyboard = keyboard::layout(&value);
                (Changes::KEYBOARD, vec![])
            }
            GET_OUTPUTS => {
                self.outputs =
                    output::outputs(&value).ok_or_else(|| invalid("invalid sway outputs"))?;
                (Changes::OUTPUTS, vec![])
            }
            WORKSPACE_EVENT if self.subscribed => (
                Changes::empty(),
                vec![GET_WORKSPACES, GET_TREE, GET_OUTPUTS],
            ),
            WINDOW_EVENT if self.subscribed => (Changes::empty(), vec![GET_TREE, GET_WORKSPACES]),
            OUTPUT_EVENT if self.subscribed => (
                Changes::empty(),
                vec![GET_OUTPUTS, GET_WORKSPACES, GET_TREE],
            ),
            INPUT_EVENT if self.subscribed && keyboard::layout_change(&value) => {
                (Changes::empty(), vec![GET_INPUTS])
            }
            _ => (Changes::empty(), vec![]),
        };
        Ok(result)
    }
}
