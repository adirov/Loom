use super::field::{FieldError, Grapheme};
use loom_text_tools::{WordPart, WordRun};
use std::{borrow::Cow, ops::Range};

pub trait Characters {
    fn equal_content(&self, a: (&str, Grapheme), b: (&str, Grapheme)) -> bool {
        super::caret::same_content(a, b)
    }

    fn dictionary_breaks(&self, _text: &str) -> Cow<'_, [usize]> {
        Cow::Borrowed(&[])
    }

    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>>;
}

pub struct AsciiCharacters;
impl Characters for AsciiCharacters {
    fn non_ascii(&self, _: &str) -> Option<Cow<'_, [Grapheme]>> {
        None
    }
}

pub struct Clusters<'a> {
    rest: &'a str,
    measured: Option<Cow<'a, [Grapheme]>>,
    index: usize,
}

impl<'a> Clusters<'a> {
    pub fn new(rules: &'a impl Characters, text: &'a str) -> Result<Self, FieldError> {
        let measured = if text.is_ascii() {
            None
        } else {
            let runs = rules
                .non_ascii(text)
                .ok_or(FieldError::CharacterBoundaries)?;
            let mut remaining = text;
            for g in runs.iter() {
                if g.bytes == 0 {
                    return Err(FieldError::CharacterBoundaries);
                }
                remaining = remaining
                    .get(g.bytes..)
                    .ok_or(FieldError::CharacterBoundaries)?;
            }
            if !remaining.is_empty() {
                return Err(FieldError::CharacterBoundaries);
            }
            Some(runs)
        };
        Ok(Self {
            rest: text,
            measured,
            index: 0,
        })
    }
}

impl<'a> Iterator for Clusters<'a> {
    type Item = (&'a str, Grapheme);
    fn next(&mut self) -> Option<Self::Item> {
        let b = *self.rest.as_bytes().first()?;
        let g = if let Some(runs) = &mut self.measured {
            {
                let g = *runs.get(self.index)?;
                self.index += 1;
                g
            }
        } else {
            Grapheme {
                bytes: if self.rest.starts_with("\r\n") { 2 } else { 1 },
                letter: b.is_ascii_alphabetic(),
                number: b.is_ascii_digit(),
                decimal: b.is_ascii_digit().then(|| b - b'0'),
                newline: matches!(b, b'\r' | b'\n' | 11 | 12),
                whitespace: matches!(b, 9..=13 | 32),
            }
        };
        let (cluster, rest) = self.rest.split_at(g.bytes);
        self.rest = rest;
        Some((cluster, g))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordKind {
    Newline,
    Word,
    Space,
    Other,
}

#[derive(Clone, Copy)]
struct WordCluster {
    start: usize,
    kind: WordKind,
    run: Option<WordRun>,
    word_body: bool,
    split: bool,
}

#[derive(Default)]
pub struct WordMap {
    units: usize,
    clusters: Vec<WordCluster>,
}

impl WordMap {
    pub fn update(&mut self, rules: &impl Characters, text: &str) -> Result<(), FieldError> {
        let mut clusters = Clusters::new(rules, text)?.peekable();
        self.units = 0;
        self.clusters.clear();
        let mut prior = None;
        while let Some((s, g)) = clusters.next() {
            let part = WordPart::classified(s, g.letter, g.number);
            let after = clusters
                .peek()
                .map(|&(s, g)| WordPart::classified(s, g.letter, g.number));
            let run = part.run(prior, after);
            let kind = if g.newline {
                WordKind::Newline
            } else if run == Some(WordRun::Letters) {
                WordKind::Word
            } else if g.whitespace {
                WordKind::Space
            } else {
                WordKind::Other
            };
            self.clusters.push(WordCluster {
                start: self.units,
                kind,
                run,
                word_body: part.is_word_body(),
                split: false,
            });
            self.units += s.encode_utf16().count();
            prior = Some(part);
        }
        Ok(())
    }

    fn at(&self, offset: usize) -> usize {
        if offset >= self.units {
            self.clusters.len()
        } else {
            self.clusters
                .partition_point(|c| c.start <= offset)
                .saturating_sub(1)
        }
    }

    fn unit(&self, index: usize) -> usize {
        self.clusters.get(index).map_or(self.units, |g| g.start)
    }

    pub fn move_word(&self, snapped_offset: usize, forward: bool) -> usize {
        let mut i = self.at(snapped_offset);
        if !forward && self.unit(i) < snapped_offset {
            i += 1;
        }
        let mut run = None;
        while let Some(g) = if forward {
            self.clusters.get(i)
        } else {
            i.checked_sub(1).and_then(|i| self.clusters.get(i))
        } {
            if run.is_some() && g.run != run {
                break;
            }
            run = g.run;
            if forward {
                i += 1;
            } else {
                i -= 1;
            }
        }
        self.unit(i)
    }

    pub fn word_at(&self, snapped_offset: usize) -> Range<usize> {
        let mut i = self.at(snapped_offset);
        if i > 0
            && self
                .clusters
                .get(i)
                .is_none_or(|g| g.kind == WordKind::Newline)
        {
            i -= 1;
        }
        let Some(g) = self.clusters.get(i).filter(|g| g.kind != WordKind::Newline) else {
            let at = snapped_offset.min(self.units);
            return at..at;
        };
        let mut end = i + 1;
        while self
            .clusters
            .get(end)
            .is_some_and(|other| other.kind == g.kind)
        {
            end += 1;
        }
        while i > 0 && self.clusters[i - 1].kind == g.kind {
            i -= 1;
        }
        self.unit(i)..self.unit(end)
    }
}

fn without_spaces(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(ch as u32,
            0x0e00..=0x0eff | 0x1000..=0x109f | 0x1780..=0x17ff | 0x3040..=0x30ff |
            0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x3ffff
        ) && ch.is_alphabetic()
    })
}

impl WordMap {
    pub fn update_dictionary(
        &mut self,
        rules: &impl Characters,
        text: &str,
    ) -> Result<(), FieldError> {
        self.update(rules, text)?;
        if text.is_ascii() || !without_spaces(text) {
            return Ok(());
        }
        let mut first = 0;
        let mut chars = text.char_indices().peekable();
        let mut units = 0;
        while first < self.clusters.len() {
            let mut last = first + 1;
            while last < self.clusters.len()
                && self.clusters[last].kind == self.clusters[first].kind
            {
                last += 1;
            }
            let start = self.unit(first);
            let end = self.unit(last);
            let byte = chars.peek().map_or(text.len(), |p| p.0);
            while units < end {
                units += chars
                    .next()
                    .ok_or(FieldError::CharacterBoundaries)?
                    .1
                    .len_utf16();
            }
            let bytes = byte..chars.peek().map_or(text.len(), |p| p.0);
            let run = &text[bytes];
            if last > first + 1 && without_spaces(run) {
                for &cut in rules.dictionary_breaks(run).iter() {
                    if cut > 0 && cut < end - start {
                        let at = start + cut;
                        let i = self.at(at);
                        if self.unit(i) == at {
                            self.clusters[i].split = true;
                        }
                    }
                }
            }
            first = last;
        }
        Ok(())
    }

    fn piece(&self, at: usize) -> Range<usize> {
        let Some(g) = self.clusters.get(at) else {
            return at..at;
        };
        let mut start = at;
        let mut end = at + 1;
        while start > 0 && !self.clusters[start].split && self.clusters[start - 1].kind == g.kind {
            start -= 1
        }
        while end < self.clusters.len()
            && !self.clusters[end].split
            && self.clusters[end].kind == g.kind
        {
            end += 1
        }
        start..end
    }

    pub fn dictionary_word(&self, offset: usize) -> Range<usize> {
        let run = self.word_at(offset);
        if run.is_empty() {
            return run;
        }
        let part = self.piece(self.at(offset.min(run.end - 1)));
        self.unit(part.start)..self.unit(part.end)
    }

    pub fn double_click(&self, offset: usize) -> Option<Range<usize>> {
        let word = self.dictionary_word(offset);
        if !word.contains(&offset) {
            return None;
        }
        let slice = &self.clusters[self.at(word.start)..self.at(word.end)];
        (slice.iter().any(|c| c.word_body) || slice.iter().all(|c| c.kind == WordKind::Space))
            .then_some(word)
    }

    pub(super) fn deletion_edge(&self, from: usize, to: usize) -> usize {
        let start = self.at(from.min(to));
        let end = self.clusters.partition_point(|c| c.start < from.max(to));
        let mut breaks = (start..end).filter(|&i| self.clusters[i].kind == WordKind::Newline);
        if from < to {
            breaks
                .next()
                .map_or(to, |i| self.unit(if i == start { i + 1 } else { i }))
        } else {
            breaks
                .next_back()
                .map_or(to, |i| self.unit(if i + 1 == end { i } else { i + 1 }))
        }
    }

    pub fn dictionary_step(
        &self,
        edit: &super::field::TextEdit,
        offset: usize,
        forward: bool,
        windows: bool,
    ) -> usize {
        if forward && windows {
            let i = self.at(offset);
            if i == self.clusters.len() || self.clusters[i].kind == WordKind::Newline {
                return self.unit(i + 1);
            }
            let end = self.dictionary_word(offset).end;
            let gap = self.word_at(end);
            if self.clusters[self.at(gap.start)..self.at(gap.end)]
                .iter()
                .all(|c| c.kind == WordKind::Space)
            {
                return gap.end;
            }
            return end;
        }
        let snapped = edit.snapped(offset);
        let edge = self.move_word(snapped, forward);
        if edge == snapped
            || !without_spaces(
                &edit.text()[edit.byte(edge.min(snapped))..edit.byte(edge.max(snapped))],
            )
        {
            return edge;
        }
        let run = self.word_at(if forward {
            edge.saturating_sub(1)
        } else {
            edge
        });
        let mut first = self.at(run.start);
        let end = self.at(run.end);
        let mut found = edge;
        while first < end {
            let part = self.piece(first);
            if self.clusters[part.clone()].iter().any(|c| c.word_body) {
                if forward && self.unit(part.end) > offset {
                    return self.unit(part.end);
                }
                if !forward && self.unit(part.start) < offset {
                    found = self.unit(part.start);
                }
            }
            first = part.end;
        }
        found
    }
}

#[cfg(test)]
#[path = "dictionary_tests.rs"]
mod tests;
