use kaze_launcher::plugin_launcher_provider::PluginLauncherProvider;
use kaze_scripting::plugin_manager::PluginManager;
use kaze_scripting::plugin_source_paths::PluginPaths;

pub struct ApplicationPlugins {
    pub manager: PluginManager,
    providers: Vec<PluginLauncherProvider>,
    generation: u64,
}

impl ApplicationPlugins {
    pub fn new() -> Self {
        Self {
            manager: PluginManager::new(
                PluginPaths {
                    state: std::path::PathBuf::new(),
                    local: std::path::PathBuf::new(),
                },
                Default::default(),
            ),
            providers: Vec::new(),
            generation: 0,
        }
    }

    pub fn reload_plugin_launcher_providers(
        &mut self,
        entries: impl IntoIterator<Item = (String, String)>,
    ) {
        self.providers = entries
            .into_iter()
            .map(|(id, prefix)| PluginLauncherProvider::new(id, prefix))
            .collect();
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn provider_count(&self) -> usize {
        self.providers.len()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

impl Default for ApplicationPlugins {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::ApplicationPlugins;

    #[test]
    fn reload_replaces_launcher_providers() {
        let mut plugins = ApplicationPlugins::new();
        plugins.reload_plugin_launcher_providers([(String::from("one"), String::from("1"))]);
        assert_eq!(plugins.provider_count(), 1);
        let first_generation = plugins.generation();
        plugins.reload_plugin_launcher_providers([]);
        assert_eq!(plugins.provider_count(), 0);
        assert_ne!(plugins.generation(), first_generation);
    }
}
