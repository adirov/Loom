#![deny(unsafe_code)]

pub mod check;
mod check_command;
pub mod driver;
pub mod editor_window;
pub use driver::{handles, run};
pub mod cost;
pub mod docs;
pub mod fixture;
pub mod fuzz;
pub mod inspector;
pub use loom_compiler::formatter;
pub mod live;
pub mod lsp;
pub mod repair;
pub use loom_compiler::{Record, Value};
#[rustfmt::skip]
#[path = "../../compiler/src/date.rs"]
pub mod date;
#[rustfmt::skip]
#[path = "../../compiler/src/json.rs"]
pub mod json;
#[rustfmt::skip]
#[path = "../../compiler/src/number.rs"]
pub mod number;
pub mod agent;
pub mod arguments;
pub mod budget;
pub mod catalog;
pub mod diff;
pub mod elements;
pub mod export;
pub mod files;
pub mod find;
pub mod mcp;
pub mod overrides;
pub mod preview;
#[allow(unsafe_code)]
mod process_clock;
#[cfg(windows)]
pub use process_clock::windows_system_directory;
pub mod profile;
pub mod protocol;
pub mod runner;
pub mod sandbox;
pub mod scaffold;
pub mod scenario;
pub mod skin;
pub mod theme_export;
