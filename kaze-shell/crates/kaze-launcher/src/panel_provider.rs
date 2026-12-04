use crate::{
    fuzzy_match::score,
    launcher_provider::{rank, Activation, LauncherProvider, LauncherResult},
    panel_catalog::PanelCatalog,
};

#[derive(Default)]
pub struct PanelProvider {
    pub catalog: PanelCatalog,
    pub available: Vec<String>,
}

impl LauncherProvider for PanelProvider {
    fn id(&self) -> &str {
        "Panels"
    }
    fn default_prefix(&self) -> &str {
        "pan"
    }
    fn track_usage(&self) -> bool {
        true
    }
    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let mut results: Vec<_> = self
            .available
            .iter()
            .filter(|id| !matches!(id.as_str(), "launcher" | "polkit"))
            .filter_map(|id| {
                let panel = self.catalog.describe(id);
                let s = score(
                    text.trim(),
                    &format!("{} {} {id}", panel.title, panel.subtitle).to_ascii_lowercase(),
                );
                s.is_finite().then(|| LauncherResult {
                    id: id.clone(),
                    provider_id: self.id().into(),
                    title: panel.title,
                    subtitle: panel.subtitle,
                    glyph_name: panel.glyph,
                    score: s,
                    ..Default::default()
                })
            })
            .collect();
        results.sort_by(|a, b| a.title.cmp(&b.title));
        rank(&mut results, 50);
        results
    }
    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        (result.provider_id == self.id()
            && !matches!(result.id.as_str(), "launcher" | "polkit")
            && self.available.contains(&result.id))
        .then(|| Activation::OpenPanel(result.id.clone()))
    }
}
