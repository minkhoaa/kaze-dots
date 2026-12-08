#[derive(Clone, Debug, Default)]
pub struct Flag {
    pub long_name: &'static str,
    pub short_name: &'static str,
    pub value_name: &'static str,
    pub description: &'static str,
    pub choices: &'static [&'static str],
    pub default_value: &'static str,
    pub repeatable: bool,
    pub required: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Positional {
    pub name: &'static str,
    pub description: &'static str,
    pub choices: &'static [&'static str],
    pub required: bool,
    pub variadic: bool,
    pub join_remaining: bool,
    pub runtime_provider: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Command {
    pub name: &'static str,
    pub summary: &'static str,
    pub details: &'static str,
    pub epilog: &'static str,
    pub flags: Vec<Flag>,
    pub positionals: Vec<Positional>,
    pub subcommands: Vec<Command>,
    pub hidden: bool,
}

pub fn canonical_name(flag: &Flag) -> &str {
    if flag.long_name.is_empty() {
        flag.short_name
    } else {
        flag.long_name
    }
}

pub fn find_subcommand<'a>(command: &'a Command, name: &str) -> Option<&'a Command> {
    command.subcommands.iter().find(|child| child.name == name)
}

pub fn validate_command(command: &Command) -> bool {
    for (index, flag) in command.flags.iter().enumerate() {
        if flag.long_name.is_empty() && flag.short_name.is_empty() {
            return false;
        }
        if flag.value_name.is_empty()
            && (!flag.choices.is_empty() || !flag.default_value.is_empty() || flag.required)
        {
            return false;
        }
        if !flag.long_name.is_empty() && flag.long_name == flag.short_name {
            return false;
        }
        if command.flags[index + 1..].iter().any(|other| {
            (!flag.long_name.is_empty()
                && (flag.long_name == other.long_name || flag.long_name == other.short_name))
                || (!flag.short_name.is_empty()
                    && (flag.short_name == other.long_name || flag.short_name == other.short_name))
        }) {
            return false;
        }
    }
    let mut collector = false;
    for (index, positional) in command.positionals.iter().enumerate() {
        if positional.variadic && positional.join_remaining {
            return false;
        }
        if positional.variadic || positional.join_remaining {
            if collector || index + 1 != command.positionals.len() {
                return false;
            }
            collector = true;
        }
    }
    for (index, child) in command.subcommands.iter().enumerate() {
        if !validate_command(child)
            || command.subcommands[index + 1..]
                .iter()
                .any(|other| child.name == other.name)
        {
            return false;
        }
    }
    true
}
