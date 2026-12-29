pub use loom_compiler::fixture::{Block, COMMANDS, Step, check, parse};

use crate::{Record, files, scenario::Scenarios};
use std::{collections::BTreeMap, fs, path::Path};

impl Scenarios {
    pub fn load(screen: &Path) -> Result<Self, String> {
        let json = screen.with_extension("mock.json");
        let loom = screen.with_extension("mock.loom");
        if json.exists() && loom.exists() {
            return Err(format!(
                "use one mock file for {}",
                screen.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        if json.exists() {
            files::bytes(&json, 2 << 20, true)
                .and_then(|b| Self::json(&b))
                .map_err(|e| format!("{}: {e}", json.display()))
        } else if loom.exists() {
            fs::read_to_string(&loom)
                .map_err(|e| e.to_string())
                .and_then(|s| Self::loom(s.trim_start_matches('\u{feff}')))
                .map_err(|e| format!("{}: {e}", loom.display()))
        } else {
            Self::build(&Record::empty(), BTreeMap::new())
        }
    }
    pub fn loom(source: &str) -> Result<Self, String> {
        use crate::runner::expression::{Constant, evaluate};
        Self::parse(source, |expr| evaluate(expr, &Constant))
    }
}
