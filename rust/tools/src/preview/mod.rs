//! The preview logic of `Sources/LoomTools/Portable`: the variants of the contact sheet, the sheet and stage layouts,
//! and the pane model (the event log, the session state and the tree rows).
use crate::scenario;
mod expansion;
mod pane_model;
mod sheet_layout;
mod swift;
mod variants;

pub use loom_code_editor::preview::{DevicePreset, FrameStyle, StageLayout};
pub use pane_model::{
    CompilationFailure, ConsentState, Event, EventLog, PreviewSymbol, SessionState, SessionTransition, StateSlot, TreeRow,
    literal,
};
pub use sheet_layout::{Pixels, SheetLayout};
pub use swift::{Rect, Size, double_description};
pub use expansion::{Candidate, Row, candidates, decode_variants, expanded, tile_label};
pub use variants::{CapturedTile, assemble, reply, variant_reports};
