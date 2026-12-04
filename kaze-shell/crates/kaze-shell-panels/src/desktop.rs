pub struct Output {
    pub connector: String,
    pub name: u32,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub done: bool,
    pub usable: bool,
    pub width: i32,
    pub height: i32,
}

pub struct OutputSelection {
    pub index: Option<usize>,
    pub ambiguous: bool,
}

fn token_match(text: &str, needle: &str) -> bool {
    if text.is_empty() || needle.is_empty() {
        return false;
    }
    text.match_indices(needle).any(|(start, value)| {
        let end = start + value.len();
        (start == 0
            || text[..start]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace))
            && (end == text.len() || text[end..].chars().next().is_some_and(char::is_whitespace))
    })
}

fn usable(output: &Output) -> bool {
    output.done && output.usable && output.width > 0 && output.height > 0
}

fn key(output: &Output) -> String {
    if output.connector.is_empty() {
        output.name.to_string()
    } else {
        output.connector.clone()
    }
}

fn matches(output: &Output, selector: &str) -> bool {
    (!output.connector.is_empty() && selector == output.connector)
        || token_match(&output.description, selector)
        || token_match(&output.make, selector)
        || token_match(&output.model, selector)
        || token_match(&output.serial, selector)
}

pub fn select_output(outputs: &[Output], selector: &str) -> OutputSelection {
    if let Some((index, _)) = outputs
        .iter()
        .enumerate()
        .find(|(_, output)| usable(output) && (selector.is_empty() || key(output) == selector))
    {
        return OutputSelection {
            index: Some(index),
            ambiguous: false,
        };
    }
    let mut selected = None;
    for (index, output) in outputs.iter().enumerate() {
        if usable(output) && matches(output, selector) {
            if selected.is_some() {
                return OutputSelection {
                    index: None,
                    ambiguous: true,
                };
            }
            selected = Some(index);
        }
    }
    OutputSelection {
        index: selected,
        ambiguous: false,
    }
}
