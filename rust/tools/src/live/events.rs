//! `LiveSourceEvents.swift`: the file-system event stream of the source directories.
//!
//! The Swift class wraps FSEvents, so it exists on Apple hosts only; every other host gets `None` and the
//! registry polls instead. This port keeps that contract and the way the flags of one batch are read.

/// `kFSEventStreamEventFlagMustScanSubDirs`.
pub const MUST_SCAN_SUB_DIRS: u32 = 0x1;

/// The batch asks for a rescan when any of its events says the subdirectories must be scanned.
pub fn must_scan(flags: &[u32]) -> bool {
    flags.iter().any(|flag| flag & MUST_SCAN_SUB_DIRS != 0)
}

/// A running event stream. Hosts without a backend never produce one.
pub struct SourceEvents {
    _private: (),
}

impl SourceEvents {
    /// No directories, or no event backend on this host: `None`, and the caller polls.
    pub fn new(
        directories: &[String],
        _changed: Box<dyn FnMut(Vec<String>, bool)>,
    ) -> Option<Self> {
        if directories.is_empty() {
            return None;
        }
        None
    }
}
