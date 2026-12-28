use super::Stage;
use crate::{
    hashing::Map,
    layout::page::PageLayout,
    model::Value,
    values::{Result, Values},
};
use std::ops::Range;

const LENGTH: f64 = 0.2;
const MAX_SPANS: usize = 512;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Hidden {
    text: String,
    ranges: Vec<Range<u32>>,
    pictures: Vec<(Range<u32>, String, String)>,
}

impl Hidden {
    pub(crate) fn read(values: Values<'_>, markdown: Value, text: String, spans: Value) -> Result<Self> {
        values.with_markdown_runs(markdown, text, spans, |text, spans, values| {
            let mut found = Self { text, ..Self::default() };
            match spans {
                Value::Spans(id) => {
                    for run in values.spans(id)?.runs {
                        found.add(values, run.location..run.location + run.length, run.attributes)?;
                    }
                }
                Value::List(range) => {
                    let mut start = 0;
                    for &part in values.list(range)?.iter().take(MAX_SPANS) {
                        let piece = if let Value::Record(_) = part { values.lookup(part, "text")? } else { part };
                        if piece == Value::Null {
                            continue;
                        }
                        let end = start + values.text(piece)?.encode_utf16().count() as u32;
                        found.add(values, start..end, part)?;
                        start = end;
                    }
                }
                _ => {}
            }
            Ok(found)
        })?
    }

    fn add(&mut self, values: Values<'_>, range: Range<u32>, attributes: Value) -> Result<()> {
        if !matches!(attributes, Value::Record(_)) || !values.truth(values.lookup(attributes, "spoiler")?)? {
            return Ok(());
        }
        let name = |key| match values.lookup(attributes, key)? {
            Value::String(id) => Ok(values.string(id)?.to_owned()),
            _ => Ok(String::new()),
        };
        let (image, emoji) = (name("image")?, name("emoji")?);
        if !image.is_empty() || !emoji.is_empty() {
            self.pictures.push((range.clone(), image, emoji));
        }
        match self.ranges.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => self.ranges.push(range),
        }
        Ok(())
    }
}

struct Uncovered {
    hidden: Hidden,
    since: f64,
    shown: f64,
}

#[derive(Default)]
pub(crate) struct UncoveredTexts(Map<u32, Uncovered>);

impl UncoveredTexts {
    pub(crate) fn holds(&self, element: u32) -> bool {
        !self.0.is_empty() && self.0.contains_key(&element)
    }

    pub(crate) fn begin(&mut self, element: u32, hidden: Hidden, since: f64) {
        self.0.insert(element, Uncovered { hidden, since, shown: 0. });
    }

    pub(crate) fn follow(&mut self, element: u32, next: Option<&Hidden>) -> bool {
        self.0.get(&element).is_some_and(|text| Some(&text.hidden) != next) && self.0.remove(&element).is_some()
    }

    pub(crate) fn forget(&mut self, element: u32) {
        if !self.0.is_empty() {
            self.0.remove(&element);
        }
    }

    pub(super) fn tick(&mut self, stage: Stage) -> bool {
        let mut changed = false;
        for text in self.0.values_mut() {
            let shown = ((stage.time - text.since) / LENGTH).clamp(0., 1.);
            changed |= shown != text.shown;
            text.shown = shown;
        }
        changed
    }

    pub(super) fn moves(&self) -> bool {
        self.0.values().any(|text| text.shown < 1.)
    }
}

impl PageLayout {
    pub fn uncovered(&self, element: u32) -> f64 {
        self.uncovered_texts.0.get(&element).map_or(0., |text| text.shown * text.shown * (3. - 2. * text.shown))
    }

    pub fn is_uncovered(&self, element: u32) -> bool {
        self.uncovered_texts.holds(element)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hidden(text: &str) -> Hidden {
        Hidden { text: text.into(), ranges: std::iter::once(0..2).collect(), pictures: Vec::new() }
    }

    #[test]
    fn a_text_fades_in_for_a_fifth_of_a_second() {
        let mut texts = UncoveredTexts::default();
        assert!(!texts.tick(Stage::at(1.)) && !texts.moves());
        texts.begin(4, hidden("ab"), 1.);
        assert!(!texts.tick(Stage::at(1.)) && texts.moves());
        assert!(texts.tick(Stage::at(1.1)) && texts.moves());
        assert!((texts.0[&4].shown - 0.5).abs() < 1e-9);
        assert!(texts.tick(Stage::at(2.)) && !texts.moves());
        assert!(!texts.tick(Stage::at(3.)));
    }

    #[test]
    fn other_hidden_words_are_covered_again() {
        let mut texts = UncoveredTexts::default();
        texts.begin(4, hidden("ab"), 0.);
        texts.follow(4, Some(&hidden("ab")));
        assert!(texts.holds(4));
        texts.follow(4, Some(&hidden("cd")));
        assert!(!texts.holds(4));
        texts.begin(4, hidden("ab"), 0.);
        texts.follow(4, None);
        assert!(!texts.holds(4));
    }
}
