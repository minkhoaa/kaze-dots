use std::array;

use kaze_config::{config_types::WidgetConfig, widget_setting_value::WidgetSettingStringMap};

use crate::widget_gesture::{
    builtin_gesture_defaults, parse_gesture_key, widget_type_gesture_defaults,
    widget_type_reserved_gestures, Gesture, GestureBinding, GestureMask, GESTURE_COUNT,
};

pub const EXEC_VERB: &str = "exec";
pub const NONE_VERB: &str = "none";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WidgetAction {
    Ipc { verb: String, args: String },
    Exec(String),
    None,
}

impl WidgetAction {
    pub fn is_bound(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn command_line(&self) -> Option<String> {
        match self {
            Self::Ipc { verb, args } => Some(if args.is_empty() {
                verb.clone()
            } else {
                format!("{verb} {args}")
            }),
            Self::Exec(command) => Some(format!("{EXEC_VERB} {command}")),
            Self::None => Some(String::new()),
        }
    }
}

fn is_c_locale_whitespace(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')
}

fn trim_ascii_start(value: &str) -> &str {
    value.trim_start_matches(is_c_locale_whitespace)
}

fn trim_ascii(value: &str) -> &str {
    trim_ascii_start(value).trim_end_matches(is_c_locale_whitespace)
}

pub fn parse_widget_action(value: &str) -> Result<WidgetAction, String> {
    let value = trim_ascii(value);
    if value.is_empty() {
        return Err("action is empty (use \"none\" to unbind)".into());
    }
    let (verb, tail) = match value.find(is_c_locale_whitespace) {
        Some(index) => (&value[..index], trim_ascii_start(&value[index + 1..])),
        None => (value, ""),
    };
    match verb {
        NONE_VERB if !tail.is_empty() => Err(format!("\"{NONE_VERB}\" takes no arguments")),
        NONE_VERB => Ok(WidgetAction::None),
        EXEC_VERB if tail.is_empty() => Err(format!("\"{EXEC_VERB}\" needs a command line")),
        EXEC_VERB => Ok(WidgetAction::Exec(tail.to_owned())),
        _ => Ok(WidgetAction::Ipc {
            verb: verb.to_owned(),
            args: tail.to_owned(),
        }),
    }
}

#[derive(Clone, Debug, Default)]
pub struct WidgetActionInputs<'a> {
    pub widget_type: &'a str,
    pub widget_config: Option<&'a WidgetConfig>,
    pub builtin_defaults: &'a [GestureBinding],
    pub widget_defaults: &'a [GestureBinding],
    pub manifest_defaults: &'a [(String, String)],
    pub bar_actions: Option<&'a WidgetSettingStringMap>,
    pub widget_actions: Option<&'a WidgetSettingStringMap>,
    pub reserved: GestureMask,
}

#[derive(Clone, Debug)]
pub struct WidgetActionBindings {
    actions: [Option<WidgetAction>; GESTURE_COUNT],
}

impl Default for WidgetActionBindings {
    fn default() -> Self {
        Self {
            actions: array::from_fn(|_| None),
        }
    }
}

impl WidgetActionBindings {
    pub fn resolve(inputs: WidgetActionInputs<'_>) -> Self {
        let builtin = if inputs.builtin_defaults.is_empty() {
            builtin_gesture_defaults()
        } else {
            inputs.builtin_defaults
        };
        let defaults = if inputs.widget_defaults.is_empty() {
            widget_type_gesture_defaults(inputs.widget_type, inputs.widget_config)
        } else {
            inputs.widget_defaults
        };
        let mut result = Self::default();
        for binding in builtin.iter().chain(defaults) {
            if let Ok(action) = parse_widget_action(binding.action) {
                result.actions[binding.gesture.index()] = Some(action);
            }
        }
        for (key, value) in inputs.manifest_defaults {
            if let Some(gesture) = parse_gesture_key(key).filter(|g| !inputs.reserved.contains(*g))
            {
                if let Ok(action) = parse_widget_action(value) {
                    result.actions[gesture.index()] = Some(action);
                }
            }
        }
        for table in [inputs.bar_actions, inputs.widget_actions]
            .into_iter()
            .flatten()
        {
            for (key, value) in table {
                if let Some(gesture) =
                    parse_gesture_key(key).filter(|g| !inputs.reserved.contains(*g))
                {
                    if let Ok(action) = parse_widget_action(value) {
                        result.actions[gesture.index()] = Some(action);
                    }
                }
            }
        }
        for index in 0..GESTURE_COUNT {
            let gesture = [
                Gesture::Left,
                Gesture::Right,
                Gesture::Middle,
                Gesture::Back,
                Gesture::Forward,
                Gesture::ScrollUp,
                Gesture::ScrollDown,
            ][index];
            if inputs.reserved.contains(gesture) {
                result.actions[index] = None;
            }
        }
        result
    }

    pub fn for_widget(
        widget_type: &str,
        config: Option<&WidgetConfig>,
        bar: &WidgetSettingStringMap,
    ) -> Self {
        Self::resolve(WidgetActionInputs {
            widget_type,
            widget_config: config,
            bar_actions: Some(bar),
            widget_actions: find_action_table(config),
            reserved: widget_type_reserved_gestures(widget_type),
            ..WidgetActionInputs::default()
        })
    }

    pub(crate) fn bind(&mut self, gesture: Gesture, action: WidgetAction) {
        self.actions[gesture.index()] = Some(action);
    }

    pub fn find(&self, gesture: Gesture) -> Option<&WidgetAction> {
        self.actions[gesture.index()]
            .as_ref()
            .filter(|action| action.is_bound())
    }

    pub fn empty(&self) -> bool {
        self.bound_gestures().is_empty()
    }

    pub fn bound_gestures(&self) -> GestureMask {
        let mut mask = GestureMask::EMPTY;
        for gesture in [
            Gesture::Left,
            Gesture::Right,
            Gesture::Middle,
            Gesture::Back,
            Gesture::Forward,
            Gesture::ScrollUp,
            Gesture::ScrollDown,
        ] {
            if self.find(gesture).is_some() {
                mask.insert(gesture);
            }
        }
        mask
    }
}

pub fn find_action_table(config: Option<&WidgetConfig>) -> Option<&WidgetSettingStringMap> {
    config?.tables.get("actions")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parses_action_grammar() {
        assert_eq!(
            parse_widget_action("  exec   echo hi  "),
            Ok(WidgetAction::Exec("echo hi".into()))
        );
        assert_eq!(parse_widget_action("none"), Ok(WidgetAction::None));
        assert_eq!(
            parse_widget_action("media  toggle"),
            Ok(WidgetAction::Ipc {
                verb: "media".into(),
                args: "toggle".into()
            })
        );
        assert!(parse_widget_action("").is_err());
        assert!(parse_widget_action("exec").is_err());
        assert!(parse_widget_action("none x").is_err());
        assert_eq!(
            parse_widget_action("\u{00a0}"),
            Ok(WidgetAction::Ipc {
                verb: "\u{00a0}".into(),
                args: String::new()
            })
        );
        assert_eq!(
            parse_widget_action("exec:\u{00a0}"),
            Ok(WidgetAction::Ipc {
                verb: "exec:\u{00a0}".into(),
                args: String::new()
            })
        );
        assert_eq!(
            WidgetAction::Ipc {
                verb: "a".into(),
                args: String::new()
            }
            .command_line()
            .as_deref(),
            Some("a")
        );
    }

    #[test]
    fn merges_layers_and_rejects_reserved_gestures() {
        let mut bar = BTreeMap::new();
        bar.insert("left".into(), "bar-action".into());
        let mut widget = BTreeMap::new();
        widget.insert("left".into(), "widget-action".into());
        widget.insert("middle".into(), "none".into());
        let mut config = WidgetConfig::default();
        config.tables.insert("actions".into(), widget);
        let bindings = WidgetActionBindings::resolve(WidgetActionInputs {
            widget_type: "clock",
            widget_config: Some(&config),
            bar_actions: Some(&bar),
            widget_actions: find_action_table(Some(&config)),
            reserved: GestureMask::EMPTY,
            ..WidgetActionInputs::default()
        });
        assert_eq!(
            bindings
                .find(Gesture::Left)
                .and_then(WidgetAction::command_line)
                .as_deref(),
            Some("widget-action")
        );
        assert!(bindings.find(Gesture::Middle).is_none());
        let reserved = WidgetActionBindings::resolve(WidgetActionInputs {
            widget_type: "workspaces",
            bar_actions: Some(&bar),
            reserved: widget_type_reserved_gestures("workspaces"),
            ..WidgetActionInputs::default()
        });
        assert!(reserved.find(Gesture::Left).is_none());
    }

    #[test]
    fn exec_command_line_preserves_verb_and_parses_c_locale_whitespace_delimiters() {
        let exec = WidgetAction::Exec("foot --app-id demo".into());
        let line = exec.command_line().expect("exec command line");
        assert_eq!(line, "exec foot --app-id demo");
        assert_eq!(parse_widget_action(&line), Ok(exec));

        assert_eq!(
            parse_widget_action("exec\techo\thi"),
            Ok(WidgetAction::Exec("echo\thi".into()))
        );
        assert_eq!(
            parse_widget_action("media\n\ttoggle"),
            Ok(WidgetAction::Ipc {
                verb: "media".into(),
                args: "toggle".into(),
            })
        );
        assert_eq!(
            parse_widget_action("audio\x0b\x0cmute"),
            Ok(WidgetAction::Ipc {
                verb: "audio".into(),
                args: "mute".into(),
            })
        );
        assert!(parse_widget_action("none\targ").is_err());
    }
}
