//! The portable logic of the editor window in `Sources/LoomTools/Portable`: the design palette and `Value.literalPrefix`
//! (`EditorWindowPortable.swift`), the model of the element tree (`EditorTree.swift`) and the state of the library browser
//! with the values it hands to the browser document (`LibraryBrowser.swift`, `LibraryBrowserDocument.swift`).
mod browser;
mod ink;
mod literal_prefix;
mod palette;
mod tree;

pub use browser::{
    BrowserEntry, FILTER_TABS, Filter, LibraryBrowserState, Outcome, Row, Section, insert_title,
    snippet,
};
pub use ink::{
    Badge, BadgeStyle, DocPage, Face, Ink, TextRun, Tint, badge, hex, hex_color, hex_rgb, spans,
    tint_of_access, tint_of_kind,
};
use crate::preview::double_description;
pub use literal_prefix::{literal, literal_prefix, packet_literal};
pub use palette::*;
pub use tree::{
    EditorTreeModel, Element, Reload, ancestors, flags, label, retained_selection, rows,
};
