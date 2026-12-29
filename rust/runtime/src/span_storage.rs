use crate::binary::Constants;
use crate::builtins::spans::rich;
pub use crate::builtins::spans::emphasis::{RichMarkdown, marker, rich_markdown};
pub use crate::builtins::spans::ranges::SpanPart;
pub(crate) mod attributes;
pub use attributes::{SpanFields, span_plan};
mod markdown;
use crate::model::{StringId, TableRange, Value};
use crate::values::{Arena, COLLECTION_LIMIT, DYNAMIC, Error, Result, STRING_BYTES, Values};

pub fn inline_color(s: &str) -> Option<&str> {
    use crate::builtins::color::Color;
    match Color::or_clear(s)? {
        Color::Token(name) => Some(name),
        _ => None,
    }
}

pub fn inline_marked(text: &str) -> bool { crate::builtins::spans::emphasis::has_marker(text) }
pub fn span_limits() -> (usize, usize) { (crate::builtins::spans::MAX_RUNS, STRING_BYTES) }
pub use crate::builtins::spans::emphasis::inline_style;

pub fn normalized_quote<T>(
    value: crate::session::Input<'_>,
    consume: impl FnOnce(Values<'_>, Value) -> Option<T>,
) -> Option<T> {
    let c = Constants::default();
    let mut a = Arena::default();
    let input = value.value(&c, &mut a).ok()?;
    let quote = rich::quote(&c, &mut a, input, None).ok()?;
    consume(Values { constants: &c, arena: &a }, quote)
}

pub fn composed<T>(
    value: crate::session::Input<'_>,
    mode: &str,
    ink: crate::session::Input<'_>,
    weight: &str,
    consume: impl FnOnce(Values<'_>, Spans<'_>) -> Option<T>,
) -> Option<T> {
    let c = Constants::default();
    let mut a = Arena::default();
    let input = value.value(&c, &mut a).ok()?;
    let ink = ink.value(&c, &mut a).ok()?;
    let Value::Spans(id) = crate::builtins::spans::markdown::compose(&c, &mut a, input, mode, ink, weight).ok()? else { return None };
    let v = Values { constants: &c, arena: &a };
    consume(v, v.spans(id).ok()?)
}

pub fn highlight_change(old: crate::session::Input<'_>, new: crate::session::Input<'_>) -> Result<bool> {
    let constants = Constants::default();
    let mut arena = Arena::default();
    let before = old.value(&constants, &mut arena)?;
    let after = new.value(&constants, &mut arena)?;
    crate::builtins::spans::highlight::paint_only(Values { constants: &constants, arena: &arena }, before, after)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanRun {
    pub location: u32,
    pub length: u32,
    pub attributes: Value,
    pub attribute_bytes: u32,
}

#[derive(Clone, Copy)]
struct Stored {
    text: StringId,
    runs: TableRange,
    plain: bool,
}

#[derive(Default)]
pub(crate) struct SpanStorage {
    entries: Vec<Stored>,
    runs: Vec<SpanRun>,
}

pub struct Spans<'a> {
    pub text: StringId,
    pub plain: bool,
    pub runs: &'a [SpanRun],
}

impl Arena {
    pub(crate) fn store_spans(
        &mut self,
        constants: &Constants<'_>,
        text: StringId,
        runs: &[SpanRun],
        plain: bool,
    ) -> Result<Value> {
        if runs.len() > COLLECTION_LIMIT || plain && !runs.is_empty() {
            return Err(Error::Limit("span runs"));
        }
        let values = Values {
            constants,
            arena: self,
        };
        let text_value = values.string(text)?;
        if text_value.len() > STRING_BYTES {
            return Err(Error::Limit("span text"));
        }
        let units = if runs.is_empty() {
            0
        } else {
            crate::builtins::text::utf16_count(text_value) as u32
        };
        for run in runs {
            if run.location > units || run.length > units - run.location {
                return Err(Error::InvalidReference);
            }
            if !matches!(run.attributes, Value::Null | Value::Record(_)) {
                return Err(Error::InvalidReference);
            }
        }
        self.charge(size_of_val(runs) + size_of::<Stored>())?;
        let range = TableRange {
            start: self.spans.runs.len() as u32,
            count: runs.len() as u32,
        };
        let id = self.spans.entries.len() as u32;
        self.spans.runs.extend_from_slice(runs);
        self.spans.entries.push(Stored {
            text,
            runs: range,
            plain,
        });
        Ok(Value::Spans(DYNAMIC | id))
    }
}

impl<'a> Values<'a> {
    pub fn spans(self, id: u32) -> Result<Spans<'a>> {
        let index = id.checked_sub(DYNAMIC).ok_or(Error::InvalidReference)?;
        let stored = self
            .arena
            .spans
            .entries
            .get(index as usize)
            .ok_or(Error::InvalidReference)?;
        Ok(Spans {
            text: stored.text,
            plain: stored.plain,
            runs: stored
                .runs
                .slice(&self.arena.spans.runs)
                .ok_or(Error::InvalidReference)?,
        })
    }

    pub fn is_plain(self, spans: Value) -> Result<bool> {
        rich::is_plain(self, spans)
    }

    pub(crate) fn transfer_spans(self, id: u32, into: &mut Arena, depth: usize) -> Result<Value> {
        let spans = self.spans(id)?;
        let Value::String(text) = self.transfer(Value::String(spans.text), into, depth + 1)? else {
            return Err(Error::InvalidReference);
        };
        if spans.runs.is_empty() {
            return into.store_spans(self.constants, text, &[], spans.plain);
        }
        const INLINE: usize = 4;
        if spans.runs.len() <= INLINE {
            let mut inline = [SpanRun {
                location: 0,
                length: 0,
                attributes: Value::Null,
                attribute_bytes: 0,
            }; INLINE];
            for (dst, &run) in inline.iter_mut().zip(spans.runs) {
                *dst = SpanRun {
                    attributes: self.transfer(run.attributes, into, depth + 1)?,
                    ..run
                };
            }
            return into.store_spans(self.constants, text, &inline[..spans.runs.len()], spans.plain);
        }
        let mut runs = Vec::with_capacity(spans.runs.len());
        for &run in spans.runs {
            runs.push(SpanRun {
                attributes: self.transfer(run.attributes, into, depth + 1)?,
                ..run
            });
        }
        into.store_spans(self.constants, text, &runs, spans.plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn run_ranges_use_utf16_and_transfer_their_attributes() {
        let constants = Constants::default();
        let mut arena = Arena::default();
        let Value::String(id) = arena.string("a😀".into()).unwrap() else {
            panic!()
        };
        let run = SpanRun {
            location: 1,
            length: 2,
            attributes: Value::Null,
            attribute_bytes: 0,
        };
        assert!(
            arena
                .store_spans(&constants, id, &[SpanRun { length: 3, ..run }], false)
                .is_err()
        );
        let value = arena.store_spans(&constants, id, &[run], false).unwrap();
        let from = Values {
            constants: &constants,
            arena: &arena,
        };
        let mut remaining = 51;
        assert!(from.charge_state(value, &mut remaining, 0).is_err());
        let mut remaining = 53;
        from.charge_state(value, &mut remaining, 0).unwrap();
        assert_eq!(remaining, 0);
        let mut new = Arena::default();
        let v = from.transfer(value, &mut new, 0).unwrap();
        let to = Values {
            constants: &constants,
            arena: &new,
        };
        assert_eq!(to.text(v).unwrap(), "a😀");
        let Value::Spans(index) = v else { panic!() };
        assert_eq!(to.spans(index).unwrap().runs, &[run]);
    }
}

impl SpanStorage {
    pub(crate) fn mark(&self) -> (usize, usize) {
        (self.entries.len(), self.runs.len())
    }
    pub(crate) fn count(&self) -> usize {
        self.entries.len()
    }
    pub(crate) fn after(&self, mark: (usize, usize)) -> Self {
        Self {
            entries: self.entries[mark.0..].to_vec(),
            runs: self.runs[mark.1..].to_vec(),
        }
    }
    pub(crate) fn taken(&self, at: usize, before: usize) -> (StringId, Vec<SpanRun>, bool) {
        let stored = self.entries[at];
        let runs = TableRange {
            start: stored.runs.start - if stored.runs.count == 0 { stored.runs.start } else { before as u32 },
            ..stored.runs
        };
        let runs = runs.slice(&self.runs).unwrap_or_default().to_vec();
        (stored.text, runs, stored.plain)
    }
    pub(crate) fn keep(&mut self, text: StringId, runs: &[SpanRun], plain: bool) -> (u32, usize) {
        let range = TableRange {
            start: self.runs.len() as u32,
            count: runs.len() as u32,
        };
        self.runs.extend_from_slice(runs);
        self.entries.push(Stored { text, runs: range, plain });
        (self.entries.len() as u32 - 1, size_of_val(runs) + size_of::<Stored>())
    }
    pub(crate) fn rewind(&mut self, mark: (usize, usize)) {
        self.entries.truncate(mark.0);
        self.runs.truncate(mark.1);
    }
}
