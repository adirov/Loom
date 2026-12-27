//! The preview logic of `Sources/LoomTools/Portable`: the variants of the contact sheet, the sheet and stage layouts,
//! and the pane model (the event log, the session state and the tree rows).
mod pane_model;
mod sheet_layout;
mod stage_layout;
mod swift;
mod variants;

pub use pane_model::{
    CompilationFailure, ConsentState, Event, EventLog, PreviewSymbol, SessionState, SessionTransition, StateSlot, TreeRow,
    literal,
};
pub use sheet_layout::{Pixels, SheetLayout};
pub use stage_layout::{DevicePreset, FrameStyle, StageLayout};
pub use swift::{Rect, Size, double_description};
pub use variants::{Candidate, CapturedTile, Row, assemble, candidates, decode_variants, reply, tile_label, variant_reports};
