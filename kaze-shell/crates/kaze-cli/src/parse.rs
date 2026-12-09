use crate::schema::{canonical_name, Command, Flag};

#[derive(Clone, Debug, Default)]
pub struct ParsedArgs<'a, 'c> {
    pub flag_values: Vec<(&'c Flag, &'a str)>,
    pub positionals: Vec<&'a str>,
    pub joined_remaining: String,
    pub help_requested: bool,
}

impl<'a, 'c> ParsedArgs<'a, 'c> {
    pub fn has(&self, name: &str) -> bool {
        self.flag_values
            .iter()
            .any(|(flag, _)| canonical_name(flag) == name)
    }

    pub fn value(&self, name: &str) -> &str {
        self.flag_values
            .iter()
            .rev()
            .find(|(flag, _)| canonical_name(flag) == name)
            .map_or("", |(_, value)| value)
    }

    pub fn value_or<'b>(&'b self, name: &str, default: &'b str) -> &'b str {
        self.flag_values
            .iter()
            .rev()
            .find(|(flag, _)| canonical_name(flag) == name)
            .map_or(default, |(_, value)| value)
    }

    pub fn values(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.flag_values
            .iter()
            .filter(move |(flag, _)| canonical_name(flag) == name)
            .map(|(_, value)| *value)
    }
}

fn choice_error(value: &str, name: &str, choices: &[&str]) -> String {
    format!(
        "error: invalid value '{}' for {} (expected {})",
        value,
        name,
        choices.join(", ")
    )
}

fn count_remaining_positionals(
    command: &Command,
    args: &[&str],
    mut after_double_dash: bool,
) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < args.len() {
        let token = args[index];
        if !after_double_dash {
            if token == "--" {
                after_double_dash = true;
                index += 1;
                continue;
            }
            if token == "-h" || token == "--help" {
                break;
            }
            if token.starts_with('-') && token.len() > 1 {
                let spelling = token.split_once('=').map_or(token, |(a, _)| a);
                if let Some(flag) = command
                    .flags
                    .iter()
                    .find(|flag| flag.long_name == spelling || flag.short_name == spelling)
                {
                    if !flag.value_name.is_empty() && !token.contains('=') {
                        index += 1;
                    }
                }
                index += 1;
                continue;
            }
        }
        count += 1;
        index += 1;
    }
    count
}

pub fn parse_args<'a, 'c>(
    command: &'c Command,
    args: &'a [&'a str],
) -> Result<ParsedArgs<'a, 'c>, String> {
    let mut parsed = ParsedArgs::default();
    let mut assigned = vec![false; command.positionals.len()];
    let mut positional_index = 0;
    let mut index = 0;
    let mut after_double_dash = false;
    while index < args.len() {
        let token = args[index];
        if !after_double_dash {
            if token == "--" {
                after_double_dash = true;
                index += 1;
                continue;
            }
            if token == "-h" || token == "--help" {
                parsed.help_requested = true;
                return Ok(parsed);
            }
            if token.starts_with('-') && token.len() > 1 {
                let (spelling, inline) = token
                    .split_once('=')
                    .map_or((token, None), |(a, b)| (a, Some(b)));
                let found = command
                    .flags
                    .iter()
                    .find(|flag| flag.long_name == spelling || flag.short_name == spelling);
                let Some(flag) = found else {
                    return Err(format!("error: unknown argument: {}", token));
                };
                let mut value = "1";
                if flag.value_name.is_empty() {
                    if inline.is_some() {
                        return Err(format!("error: {} does not take a value", spelling));
                    }
                } else {
                    if let Some(inline_value) = inline {
                        value = inline_value;
                    } else {
                        index += 1;
                        let Some(next) = args.get(index) else {
                            return Err(format!("error: {} requires a value", token));
                        };
                        value = next;
                    }
                    if !flag.choices.is_empty() && !flag.choices.contains(&value) {
                        return Err(choice_error(value, flag.value_name, flag.choices));
                    }
                }
                if !flag.repeatable {
                    parsed
                        .flag_values
                        .retain(|(current, _)| !std::ptr::eq(*current, flag));
                }
                parsed.flag_values.push((flag, value));
                index += 1;
                continue;
            }
        }
        let remaining = count_remaining_positionals(command, &args[index..], after_double_dash);
        while positional_index < command.positionals.len()
            && !command.positionals[positional_index].required
        {
            let required_after = command.positionals[positional_index + 1..]
                .iter()
                .filter(|positional| positional.required)
                .count();
            if remaining <= required_after {
                positional_index += 1;
            } else {
                break;
            }
        }
        if positional_index < command.positionals.len()
            && command.positionals[positional_index].join_remaining
        {
            assigned[positional_index] = true;
            parsed.joined_remaining = args[index..].join(" ");
            break;
        }
        let Some(positional) = command.positionals.get(positional_index) else {
            return Err(format!("error: unexpected argument: {}", token));
        };
        if !positional.choices.is_empty() && !positional.choices.contains(&token) {
            return Err(choice_error(
                token,
                &format!("<{}>", positional.name),
                positional.choices,
            ));
        }
        assigned[positional_index] = true;
        parsed.positionals.push(token);
        if !positional.variadic {
            positional_index += 1;
        }
        index += 1;
    }
    for (index, positional) in command.positionals.iter().enumerate() {
        if positional.required && !assigned[index] {
            return Err(format!(
                "error: missing required argument <{}>",
                positional.name
            ));
        }
    }
    for flag in &command.flags {
        if flag.required && !parsed.has(canonical_name(flag)) {
            return Err(format!(
                "error: missing required flag {}",
                canonical_name(flag)
            ));
        }
    }
    Ok(parsed)
}
