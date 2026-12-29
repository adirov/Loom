#![forbid(unsafe_code)]

mod affixes;
mod check;
mod compounds;
mod conversion;
mod correction;
mod dictionary;
mod encoding;
mod field;
mod flags;
mod hash;
mod letters;
mod reader;
mod rules;
mod similarity;
mod stems;
mod suggestions;
mod tables;
mod text;
mod typing;
mod words;

pub use check::Checker;
pub use correction::{choice, choice_utf16, may_change, may_change_utf16};
pub use dictionary::Dictionary;
pub use field::{Edited, FieldSpelling};
pub use text::{Finished, Script, Word, finished, surroundings, words};
pub use typing::{QuoteMarks, Substitution, dashes, quotes};
