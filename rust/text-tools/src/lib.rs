#![forbid(unsafe_code)]

mod changes;
mod edits;
mod field_runs;
mod letters;
mod links;
mod markdown;
mod unicode;

pub use changes::{
    Kind, Pairs, Run, Window, clusters, composed_sequence, is_space_unit, kind, pairs, pairs_in, unit_window, window,
};
pub use edits::{TextEdits, TextMark};
pub use field_runs::{FieldRun, FieldTextRuns, Position, WordPart, WordRun};
pub use links::{has_complete_tail, link_batch, links};
pub use markdown::{
    Link, Mark, Markdown, MarkdownSearch, Template, Unit, each_mark_with_edges, each_run, marks, needs_parsing, parse,
    parse_marked, parse_marked_text, single_bold,
};
pub use unicode::is_word_scalar;
