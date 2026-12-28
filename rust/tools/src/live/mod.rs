//! The live-reload logic of `Sources/LoomTools/Portable/LiveRegistry.swift`, `LiveChange.swift` and
//! `LiveSourceEvents.swift`: which sources a file change touches, rescans, revision subscriptions and the
//! retry of failed compiles. Scheduling (the checkout queue, the compile thread, file-system events) stays
//! with the host; the core here is synchronous and takes the clock as an argument.

mod events;
pub(crate) mod paths;
mod registry;
mod revisions;
mod rules;

pub use events::{MUST_SCAN_SUB_DIRS, SourceEvents, must_scan};
pub use paths::{delete_extension, directory_of, file_name, resolved_file};
pub use registry::{
    Appearance, CompileFailure, Compiler, Font, LiveRegistry, ModuleSource, Options, Resolver,
    Strings,
};
pub use revisions::{LiveRevisions, Snapshot, Subscription};
pub use rules::{LiveChange, LiveRules};
