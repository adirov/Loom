//! The logic of the portable code editor: the buffer, the typing rules, the marks, the search matches and
//! the draft history. Every offset counts UTF-16 units, as the `NSRange` of the Swift editor does.
#![forbid(unsafe_code)]

mod buffer;
mod geometry;
mod highlight;
mod layout;
mod minimap;
mod popup;
pub mod preview;
pub mod sheet;
mod scanner;
mod draft;
mod lines;
mod marks;
mod matches;
mod range;
mod scan;
mod text;
mod typing;

pub use buffer::{CodeBuffer, CodeChange, Move};
pub use draft::{Cursor, DraftError, DraftHistory, History, HistoryMove, Report, ReportVersion, Version, iso8601};
pub use lines::LineOffsetIndex;
pub use marks::{CodeDiagnosticMark, CodeDiagnosticMarks, CodeJsonCompletion, CodeLineChanges, Diagnostic};
pub use matches::CodeMatches;
pub use range::NsRange;
pub use scan::{imports, is_in_string};
pub use typing::{BracketSearch, CodeEdit, CodeTyping, Syntax};
pub use geometry::{Point, Rect, Size};
pub use layout::{CodeLayout, Row};
pub use minimap::{DEFAULT_WIDTH, Layout as MinimapLayout, Raster, Role};
pub use popup::{
    Access, CompletionItem, CompletionList, DocEntry, EditorEntryRow, EditorPopupLayout, ItemKind, ParameterDoc, Title, popup_summary,
};
pub use scanner::{InlineColor, color_tokens, image_calls};
pub use highlight::{syntax_pages, Syn as SyntaxKind, SynPage as SyntaxPage, SynToken as SyntaxToken};
pub use highlight::{syntax_ranges, CodeHighlight, CodeRepaint, CodeToken, CodeTokenPages, Kind as TokenKind, classify, json as json_tokens};
