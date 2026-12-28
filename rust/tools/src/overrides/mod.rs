//! Screen overrides: the pure core of `Sources/LoomUI/Portable/Override*.swift`.
//!
//! * `merge`: the line diff, the unified diff and its reverse, the three-way merge.
//! * `signing`: the HMAC-SHA256 signature of an override file and its `.sig` sidecar.
//! * `record`: the base a change was made against and the signed record kept beside an override.
//! * `history`: the numbered versions of a screen, with undo, redo and goto.
//! * `decoders`: records and histories read back from their files.
//! * `storage`: the folder of override files and the history store over it (folder and clock are arguments).
//! * `rules`: which screen a file name belongs to.
//! * `resolver`: skins, the user's components, `.loomb` refusal and the other checks of `ScreenResolver`.
//! * `checks`: the libraries and contract checks of a compiled override.
//! * `policy`: what to do with an override when its screen has moved on.
//! * `watcher_policy`: the revision and snapshot bookkeeping of the folder watcher.

pub mod checks;
pub mod compile_cache;
pub mod decoders;
pub mod history;
pub mod loom_compiler_host;
pub mod merge;
pub mod module_catalog;
pub mod module_overrides;
pub mod policy;
pub mod reconciler;
pub mod record;
pub mod resolver;
pub mod rules;
pub mod signing;
pub mod storage;
pub mod watcher_policy;

pub use history::{History, Move, Version};
pub use record::{Base, OverrideRecord, State, Versioning};
pub use policy::{Candidate, Outcome, ReconciliationPolicy};
pub use signing::{OverrideError, Signature, Signer};
pub use storage::{Folder, HistoryStore};
