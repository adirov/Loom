//! Screen overrides: the pure core of `Sources/LoomUI/Portable/Override*.swift`.
//!
//! * `merge`: the line diff, the unified diff and its reverse, the three-way merge.
//! * `signing`: the HMAC-SHA256 signature of an override file and its `.sig` sidecar.
//! * `record`: the base a change was made against and the signed record kept beside an override.
//! * `history`: the numbered versions of a screen, with undo, redo and goto.
//! * `decoders`: records and histories read back from their files.
//! * `storage`: the folder of override files and the history store over it (folder and clock are arguments).
//! * `rules`: which screen a file name belongs to.

pub mod decoders;
pub mod history;
pub mod merge;
pub mod record;
pub mod rules;
pub mod signing;
pub mod storage;

pub use history::{History, Move, Version};
pub use record::{Base, OverrideRecord, State, Versioning};
pub use signing::{OverrideError, Signature, Signer};
pub use storage::{Folder, HistoryStore};
