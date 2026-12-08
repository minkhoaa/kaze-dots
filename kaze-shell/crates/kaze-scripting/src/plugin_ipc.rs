use crate::{
    plugin_id::is_valid_plugin_entry_id,
    script_runtime::ScriptRuntime,
    script_runtime_types::{ScriptCallOptions, ScriptSnapshot},
};
use kaze_config::config_types::{output_matches_selector, OutputIdentity};
use kaze_ipc::{
    cli::find_msg_command,
    ipc_service::{IpcHandlerOptions, IpcService},
};
use serde_json::json;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const USAGE: &str =
    "error: usage: plugin <author/plugin:entry> <target[:bar-name]> <event> [payload]\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchResult {
    Handled,
    Failed,
    MissingHost,
    MissingCallback,
}

pub trait PluginIpcEndpoint {
    fn entry_id(&self) -> &str;
    fn output_name(&self) -> &str;
    fn bar_name(&self) -> &str;
    fn dispatch_ipc(&self, event: &str, payload: &str, snapshot: ScriptSnapshot) -> DispatchResult;
}

pub struct RuntimeIpcEndpoint {
    pub entry: String,
    pub output: String,
    pub bar: String,
    pub runtime: Rc<ScriptRuntime>,
}

impl PluginIpcEndpoint for RuntimeIpcEndpoint {
    fn entry_id(&self) -> &str {
        &self.entry
    }
    fn output_name(&self) -> &str {
        &self.output
    }
    fn bar_name(&self) -> &str {
        &self.bar
    }
    fn dispatch_ipc(
        &self,
        event: &str,
        payload: &str,
        mut snapshot: ScriptSnapshot,
    ) -> DispatchResult {
        match self.runtime.has_on_ipc() {
            None => DispatchResult::MissingHost,
            Some(false) => DispatchResult::MissingCallback,
            Some(true) => {
                snapshot.output_name.clone_from(&self.output);
                snapshot.bar_name.clone_from(&self.bar);
                if self
                    .runtime
                    .call(
                        "onIpc",
                        vec![json!(event), json!(payload)],
                        snapshot,
                        ScriptCallOptions::default(),
                    )
                    .is_ok()
                {
                    DispatchResult::Handled
                } else {
                    DispatchResult::Failed
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IpcOutput {
    pub connector: String,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial: String,
}

#[derive(Default)]
pub struct PluginIpcRouter {
    next: u64,
    endpoints: BTreeMap<u64, Rc<dyn PluginIpcEndpoint>>,
    outputs: Vec<IpcOutput>,
    focused: String,
}

impl PluginIpcRouter {
    pub fn bind(router: Rc<RefCell<Self>>, service: &mut IpcService) -> bool {
        let Some(spec) = find_msg_command("plugin") else {
            return false;
        };
        service.bind(
            spec,
            move |args| router.borrow().dispatch(args),
            IpcHandlerOptions::default(),
        );
        true
    }
    pub fn set_outputs(&mut self, outputs: Vec<IpcOutput>, focused: String) {
        self.outputs = outputs;
        self.focused = focused;
    }
    pub fn register(&mut self, endpoint: Rc<dyn PluginIpcEndpoint>) -> u64 {
        self.next += 1;
        self.endpoints.insert(self.next, endpoint);
        self.next
    }
    pub fn unregister(&mut self, id: u64) {
        self.endpoints.remove(&id);
    }
    pub fn dispatch(&self, args: &str) -> String {
        fn word(args: &mut &str) -> Option<String> {
            *args = args.trim_start();
            if args.is_empty() {
                return None;
            }
            let end = args.find(char::is_whitespace).unwrap_or(args.len());
            let word = args[..end].to_owned();
            *args = &args[end..];
            Some(word)
        }
        let mut args = args;
        let (Some(entry), Some(target), Some(event)) =
            (word(&mut args), word(&mut args), word(&mut args))
        else {
            return USAGE.into();
        };
        let (selector, bar) = target
            .split_once(':')
            .map_or((target.as_str(), None), |(selector, bar)| {
                (selector, Some(bar))
            });
        if !is_valid_plugin_entry_id(&entry) || selector.is_empty() || bar == Some("") {
            return USAGE.into();
        }
        let matches = |e: &&Rc<dyn PluginIpcEndpoint>| {
            e.entry_id() == entry && bar.is_none_or(|bar| bar == e.bar_name())
        };
        let all = selector == "all";
        let output = match selector {
            "all" => None,
            "focused" => Some(self.focused.as_str()),
            value => {
                let mut outputs = self.outputs.iter().filter(|o| {
                    output_matches_selector(
                        value,
                        &OutputIdentity {
                            connector_name: &o.connector,
                            description: &o.description,
                            make: &o.make,
                            model: &o.model,
                            serial_number: &o.serial,
                        },
                    )
                });
                let matched = outputs.next();
                if outputs.next().is_some() {
                    return format!("error: target '{target}' matched multiple outputs; use a connector name or 'all'\n");
                }
                Some(
                    matched.map_or(if self.outputs.is_empty() { value } else { "" }, |o| {
                        o.connector.as_str()
                    }),
                )
            }
        };
        let candidates: Vec<_> = self
            .endpoints
            .values()
            .filter(matches)
            .filter(|e| output.is_none_or(|name| !name.is_empty() && name == e.output_name()))
            .collect();
        if candidates.is_empty()
            && self
                .endpoints
                .values()
                .filter(matches)
                .any(|e| e.output_name().is_empty())
        {
            return format!(
                "error: '{entry}' is a service-style entry with no output; use target 'all'\n"
            );
        }
        if !all && candidates.len() > 1 {
            return format!("error: target '{target}' matched multiple plugin instances; use '<target>:<bar-name>' or 'all'\n");
        }
        let mut handled = 0;
        let mut failed = 0;
        let mut missing_host = false;
        let mut missing_callback = false;
        for endpoint in candidates {
            match endpoint.dispatch_ipc(
                &event,
                args.trim_start(),
                ScriptSnapshot {
                    focused_output_name: self.focused.clone(),
                    ..ScriptSnapshot::default()
                },
            ) {
                DispatchResult::Handled => handled += 1,
                DispatchResult::Failed => failed += 1,
                DispatchResult::MissingHost => missing_host = true,
                DispatchResult::MissingCallback => missing_callback = true,
            }
        }
        match (handled, failed) {
            (0, 0) if missing_host => "error: matched plugin entry is not ready\n".into(),
            (0, 0) if missing_callback => {
                "error: matched plugin entry has no onIpc callback\n".into()
            }
            (0, 0) => format!("error: no plugin entry matched '{entry}' on target '{target}'\n"),
            (0, _) => "error: plugin onIpc callback failed\n".into(),
            (_, 0) => format!("ok: dispatched {handled}\n"),
            _ => format!("error: dispatched {handled}, failed {failed}\n"),
        }
    }
}
