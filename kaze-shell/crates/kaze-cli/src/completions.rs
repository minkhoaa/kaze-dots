use crate::schema::Command;
use std::fmt::Write;

fn table(command: &Command, path: &str, fish: bool, output: &mut String) {
    let quote = |value: &str| {
        if fish {
            format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
        } else {
            format!("'{}'", value.replace('\'', "'\\''"))
        }
    };
    let mut row = |key: &str, values: &[&str], provider: &str| {
        let key = quote(&format!("{path}{key}"));
        if !provider.is_empty() {
            let command = format!(
                "kaze-shell completions --provider {} 2>/dev/null",
                quote(provider)
            );
            if fish {
                let _ = writeln!(output, "case {key}\n{command}");
            } else {
                let _ = writeln!(
                    output,
                    r#"{key}) reply=(); while IFS= read -r candidate; do reply+=("$candidate"); done < <({command}) ;;"#
                );
            }
            return;
        }
        let values = values
            .iter()
            .map(|s| quote(s))
            .collect::<Vec<_>>()
            .join(" ");
        if fish {
            let _ = writeln!(output, "case {key}");
            if values.is_empty() {
                output.push_str("return 0\n");
            } else {
                let _ = writeln!(output, "printf '%s\\n' {values}");
            }
        } else {
            let _ = writeln!(output, "{key}) reply=({values}) ;;");
        }
    };
    let mut flags = vec!["-h", "--help"];
    for flag in &command.flags {
        for name in [flag.long_name, flag.short_name]
            .into_iter()
            .filter(|s| !s.is_empty())
        {
            flags.push(name);
            if !flag.value_name.is_empty() {
                row(&format!(":{name}"), flag.choices, "");
            }
        }
    }
    row("", &flags, "");
    let children = command.subcommands.iter().filter(|child| !child.hidden);
    let mut first: Vec<_> = children.clone().map(|child| child.name).collect();
    for (index, arg) in command.positionals.iter().enumerate() {
        if index == 0 && arg.runtime_provider.is_empty() {
            first.extend_from_slice(arg.choices);
        } else if !arg.choices.is_empty() || !arg.runtime_provider.is_empty() {
            row(&format!(":{index}"), arg.choices, arg.runtime_provider);
        }
        if arg.variadic || arg.join_remaining {
            row(":more", arg.choices, arg.runtime_provider);
        }
    }
    if !first.is_empty() {
        row(":0", &first, "");
    }
    for child in children {
        table(child, &format!("{path}/{}", child.name), fish, output);
    }
}

fn sh(root: &Command) -> String {
    let mut script = String::from("_kaze_values() {\ncase \"$1\" in\n");
    table(root, "root", false, &mut script);
    script.push_str(
        r#"*) reply=(); return 1 ;;
esac
}
_kaze_candidates() {
    local ctx=root pos=0 allow_flags=1 arg value='' prefix='' candidate
    local -a reply
    candidates=()
    for arg in "$@"; do
        if [[ -n $value ]]; then
            value=''
        elif [[ $allow_flags == 1 && $arg == -- ]]; then
            allow_flags=0
        elif [[ $allow_flags == 1 && $arg == -* ]]; then
            if _kaze_values "$ctx:$arg"; then value=$arg; fi
        elif [[ $pos == 0 && $arg != *'/'* && $arg != *:* ]] && _kaze_values "$ctx/$arg"; then
            ctx="$ctx/$arg"
        else
            pos=$((pos + 1))
        fi
    done
    if [[ $allow_flags == 1 && -z $value && $cur == --*=* ]]; then
        value=${cur%%=*}
        prefix="$value="
    fi
    if [[ -n $value ]]; then
        _kaze_values "$ctx:$value" || return 0
        for candidate in "${reply[@]}"; do candidates+=("$prefix$candidate"); done
    else
        if [[ $allow_flags == 1 ]]; then
            _kaze_values "$ctx"
            candidates+=("${reply[@]}")
        fi
        if _kaze_values "$ctx:$pos" || _kaze_values "$ctx:more"; then
            candidates+=("${reply[@]}")
        fi
    fi
}
"#,
    );
    script
}

pub fn generate_bash(root: &Command) -> String {
    let mut script = sh(root);
    script.push_str(
        r#"_kaze_completions() {
    local cur="${COMP_WORDS[COMP_CWORD]}" candidate
    local -a candidates
    _kaze_candidates "${COMP_WORDS[@]:1:COMP_CWORD-1}"
    COMPREPLY=()
    for candidate in "${candidates[@]}"; do
        if [[ $candidate == "$cur"* ]]; then COMPREPLY+=("$candidate"); fi
    done
}
complete -F _kaze_completions kaze-shell
"#,
    );
    script
}

pub fn generate_zsh(root: &Command) -> String {
    let mut script = String::from("#compdef kaze-shell\n");
    script.push_str(&sh(root));
    script.push_str(
        r#"_kaze_completions() {
    local cur=$words[CURRENT]
    local -a candidates
    _kaze_candidates "${words[@]:1:$((CURRENT-2))}"
    compadd -- "${candidates[@]}"
}
if [[ $ZSH_EVAL_CONTEXT == *:file ]]; then
    compdef _kaze_completions kaze-shell
else
    _kaze_completions
fi
"#,
    );
    script
}

pub fn generate_fish(root: &Command) -> String {
    let mut script = String::from("function _kaze_values\nswitch $argv[1]\n");
    table(root, "root", true, &mut script);
    script.push_str(r#"case '*'
return 1
end
end
function _kaze_candidates
    set -l args (commandline -opc)
    set -e args[1]
    set -l ctx root
    set -l pos 0
    set -l options 1
    set -l value ''
    for arg in $args
        if test -n "$value"
            set value ''
        else if test $options = 1; and test "$arg" = --
            set options 0
        else if test $options = 1; and string match -q -- '-*' "$arg"
            if _kaze_values "$ctx:$arg" >/dev/null
                set value $arg
            end
        else if test $pos = 0; and not string match -rq '[:/]' -- "$arg"; and _kaze_values "$ctx/$arg" >/dev/null
            set ctx "$ctx/$arg"
        else
            set pos (math $pos + 1)
        end
    end
    if test -n "$value"
        _kaze_values "$ctx:$value"
    else if test $options = 1; and string match -q -- '--*=*' (commandline -ct)
        set -l parts (string split -m1 = -- (commandline -ct))
        for choice in (_kaze_values "$ctx:$parts[1]")
            echo "$parts[1]=$choice"
        end
    else
        if test $options = 1
            _kaze_values "$ctx"
        end
        _kaze_values "$ctx:$pos"; or _kaze_values "$ctx:more"
    end
end
complete -c kaze-shell -f -a '(_kaze_candidates)'
"#);
    script
}
