use crate::{cost::Cost, docs::quote, files};
use std::path::Path;

mod limits;
pub use limits::{Budget, evaluate};

impl Budget {
    pub fn load(file: &Path, presentation: &str) -> Result<Self, String> {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let bytes = file
            .exists()
            .then(|| files::bytes(file, 4096, false))
            .transpose()
            .map_err(|_| format!("Expected a numeric budget object in {name}"))?;
        Self::parse(presentation, &name, bytes.as_deref())
    }

    pub fn regressions(&self, cost: &Cost) -> Vec<String> {
        [
            ("views", cost.views),
            ("layers", cost.layers),
            ("blurs", cost.blurs),
            ("workPerRow", cost.row),
            ("workPerFrame", cost.frame),
        ]
        .into_iter()
        .filter_map(|(key, n)| {
            let limit = *self.costs.get(key)?;
            (n as f64 > limit).then(|| format!("{key} {n} > {limit}"))
        })
        .collect()
    }

    pub fn cost_json(&self) -> String {
        format!(
            "{{{}}}",
            self.costs
                .iter()
                .map(|(k, n)| format!("{}:{n}", quote(k)))
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}
