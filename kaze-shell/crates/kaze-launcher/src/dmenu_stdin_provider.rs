use crate::{
    dmenu_provider::{lines, DmenuLine},
    fuzzy_match::score,
    launcher_provider::{rank, Activation, LauncherProvider, LauncherResult},
};

pub struct DmenuStdinProvider {
    id: String,
    lines: Vec<DmenuLine>,
}

impl DmenuStdinProvider {
    pub fn new(id: String, candidates: &str) -> Self {
        Self {
            id,
            lines: lines(candidates),
        }
    }
}

impl LauncherProvider for DmenuStdinProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn default_prefix(&self) -> &str {
        ""
    }

    fn query(&self, text: &str) -> Vec<LauncherResult> {
        let query = text.trim();
        let mut results: Vec<_> = self
            .lines
            .iter()
            .filter_map(|line| {
                let score = score(query, &line.searchable);
                score.is_finite().then(|| line.result(&self.id, score))
            })
            .collect();
        if !query.is_empty() && results.is_empty() {
            results.push(LauncherResult {
                id: text.into(),
                title: text.into(),
                query: Some(text.into()),
                provider_id: self.id.clone(),
                glyph_name: "terminal".into(),
                ..Default::default()
            });
        }
        rank(&mut results, 500);
        results
    }

    fn activate(&self, result: &LauncherResult) -> Option<Activation> {
        (result.provider_id == self.id
            && (self.lines.iter().any(|line| line.raw == result.id)
                || (!result.id.is_empty() && result.query.as_ref() == Some(&result.id))))
        .then(|| Activation::Select(result.id.clone()))
    }
}
