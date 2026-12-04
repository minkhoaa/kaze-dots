use std::fs;
use std::path::Path;

use kaze_core::core::resource_paths::asset_path;
use kaze_core::i18n::i18n::tr;
use kaze_core::util::file_utils::{is_output_path_applicable, xdg_path_for_display};
use toml::{Table, Value};

use crate::template_engine::parse_output_paths;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuiltinTemplateInfo {
    pub id: String,
    pub name: String,
    pub category: String,
    pub documentation_url: String,
    pub output_paths: Vec<String>,
    pub output_dynamic: bool,
    pub output_path_dynamic_command: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvailableTemplate {
    pub id: String,
    pub display_name: String,
    pub category: String,
    pub documentation_url: String,
    pub output_paths: Vec<String>,
    pub output_dynamic: bool,
}

pub fn load_builtin_template_info(path: &Path) -> Result<Vec<BuiltinTemplateInfo>, String> {
    let root: Table = fs::read_to_string(path)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|e: toml::de::Error| e.to_string())?;
    let templates = root.get("templates").and_then(Value::as_table);
    let mut entries: Vec<_> = root
        .get("catalog")
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(id, info)| {
            let info = info.as_table()?;
            let field = |key| {
                info.get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            let template = templates
                .and_then(|table| table.get(id))
                .and_then(Value::as_table);
            let dynamic = template
                .and_then(|table| table.get("output_path_dynamic"))
                .and_then(Value::as_str);
            Some(BuiltinTemplateInfo {
                id: id.clone(),
                name: field("name"),
                category: field("category"),
                documentation_url: field("documentation_url"),
                output_paths: parse_output_paths(
                    template.and_then(|table| table.get("output_path")),
                ),
                output_dynamic: dynamic.is_some(),
                output_path_dynamic_command: dynamic.unwrap_or_default().to_owned(),
            })
        })
        .collect();
    entries.sort_by(|a, b| (&a.category, &a.id).cmp(&(&b.category, &b.id)));
    Ok(entries)
}

pub fn available_templates() -> Vec<AvailableTemplate> {
    available_templates_from(&asset_path("templates/builtin.toml")).unwrap_or_default()
}

pub fn available_templates_from(path: &Path) -> Result<Vec<AvailableTemplate>, String> {
    let mut entries: Vec<_> = load_builtin_template_info(path)?
        .into_iter()
        .map(|entry| AvailableTemplate {
            display_name: if entry.name.is_empty() {
                entry.id.clone()
            } else {
                entry.name
            },
            id: entry.id,
            category: entry.category,
            documentation_url: entry.documentation_url,
            output_paths: entry.output_paths,
            output_dynamic: entry.output_dynamic,
        })
        .collect();
    entries.sort_by(|a, b| (&a.display_name, &a.id).cmp(&(&b.display_name, &b.id)));
    Ok(entries)
}

pub fn format_template_tooltip(template: &AvailableTemplate) -> String {
    let mut lines: Vec<_> = template
        .output_paths
        .iter()
        .filter(|path| is_output_path_applicable(path))
        .map(|path| xdg_path_for_display(path))
        .collect();
    if lines.is_empty() {
        lines.extend(
            template
                .output_paths
                .iter()
                .map(|path| xdg_path_for_display(path)),
        );
    }
    if template.output_dynamic {
        lines.push(tr("settings.schema.templates.dynamic-output"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_joins_supported_outputs_without_running_commands(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("builtin.toml");
        fs::write(
            &path,
            r#"
[catalog]
ignored = true
[catalog.zeta]
name = 'Alpha'
category = 'b'
documentation_url = 'manual'
[catalog.beta]
category = 'a'
[catalog.alpha]
category = 'a'
[templates.zeta]
output_path = ['$XDG_CONFIG_HOME/kaze-test/accent', false, 'local.conf']
output_path_dynamic = 'exit 99'
[templates.beta]
output_path = 'single.conf'
output_path_dynamic = false
[templates.unlisted]
output_path = 'unlisted.conf'
"#,
        )?;
        let entries = load_builtin_template_info(&path)?;
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta", "zeta"]
        );
        assert_eq!(entries[1].output_paths, ["single.conf"]);
        assert!(!entries[1].output_dynamic);
        assert_eq!(
            entries[2].output_paths,
            ["$XDG_CONFIG_HOME/kaze-test/accent", "local.conf"]
        );
        assert!(entries[2].output_dynamic);
        assert_eq!(entries[2].output_path_dynamic_command, "exit 99");
        assert_eq!(entries[2].documentation_url, "manual");
        let available = available_templates_from(&path)?;
        assert_eq!(
            available
                .iter()
                .map(|entry| entry.display_name.as_str())
                .collect::<Vec<_>>(),
            ["Alpha", "alpha", "beta"]
        );
        assert_eq!(
            format_template_tooltip(&available[0]),
            format!(
                "~/.config/kaze-test/accent\nlocal.conf\n{}",
                tr("settings.schema.templates.dynamic-output")
            )
        );
        assert!(format_template_tooltip(&available[1]).is_empty());
        Ok(())
    }

    #[test]
    fn missing_catalog_is_empty_but_invalid_toml_is_an_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("builtin.toml");
        assert!(load_builtin_template_info(&path).is_err());
        fs::write(&path, "[templates.test]\noutput_path = 'test.conf'\n")?;
        assert!(load_builtin_template_info(&path)?.is_empty());
        fs::write(&path, "[")?;
        assert!(load_builtin_template_info(&path).is_err());
        Ok(())
    }
}
