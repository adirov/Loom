use crate::text::{Word, surroundings, words};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

const MOST_LETTERS: usize = 4096;
const LONGEST_TURN: Duration = Duration::from_millis(4);

pub struct Edited<'a> {
    pub letters: &'a [u16],
    pub selection: Range<usize>,
    pub is_typing: bool,
    pub is_composing: bool,
    pub is_left: bool,
}

pub struct FieldSpelling {
    longest_turn: Duration,
    letters: Vec<u16>,
    marks: Vec<Range<usize>>,
    pending: Pending,
    skipped: Option<Range<usize>>,
    selection: Range<usize>,
    revision: Option<usize>,
    was_composing: bool,
}

impl Default for FieldSpelling {
    fn default() -> Self {
        Self::with_longest_turn(LONGEST_TURN)
    }
}

impl FieldSpelling {
    pub fn with_longest_turn(longest_turn: Duration) -> Self {
        Self {
            longest_turn,
            letters: Vec::new(),
            marks: Vec::new(),
            pending: Pending::default(),
            skipped: None,
            selection: 0..0,
            revision: None,
            was_composing: false,
        }
    }

    pub fn marks(&self) -> &[Range<usize>] {
        &self.marks
    }

    pub fn letters(&self) -> &[u16] {
        &self.letters
    }

    pub fn mark_at(&self, offset: usize) -> Option<Range<usize>> {
        self.marks.iter().find(|mark| mark.start <= offset && offset <= mark.end).cloned()
    }

    pub fn is_pending(&self) -> bool {
        !self.pending.0.is_empty()
    }

    pub fn waits_in(&self, seen: Range<usize>) -> bool {
        self.pending.first_in(seen).is_some()
    }

    pub fn needs_update(&self, revision: usize, seen: Range<usize>) -> bool {
        self.revision != Some(revision) || self.waits_in(seen)
    }

    pub fn update(
        &mut self,
        edit: Edited<'_>,
        revision: usize,
        seen: Range<usize>,
        check: impl FnMut(&Word, &mut Vec<Range<usize>>),
    ) {
        self.follow(edit.letters);
        if edit.is_composing {
            self.was_composing = true;
            return;
        }
        let typed = (edit.is_typing || self.was_composing) && !edit.is_left && edit.selection.is_empty();
        self.was_composing = false;
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.skipped = None;
            self.pending = Pending::default();
            self.pending.insert(0..self.letters.len());
        } else if edit.is_left || self.selection != edit.selection {
            let stays = |word: &Range<usize>| {
                let caret = edit.selection.start;
                !edit.is_left && edit.selection.is_empty() && word.start <= caret && caret <= word.end
            };
            if let Some(word) = self.skipped.take_if(|word| !stays(word)) {
                self.add(word);
            }
        }
        let caret = typed.then_some(edit.selection.start);
        self.selection = edit.selection;
        self.check(seen, caret, check);
    }

    fn add(&mut self, range: Range<usize>) {
        let around = range.start.saturating_sub(1)..(range.end + 1).min(self.letters.len());
        self.pending.insert(if range.is_empty() { around } else { range });
    }

    fn follow(&mut self, letters: &[u16]) {
        if self.letters == letters {
            return;
        }
        let same = |pair: &(&u16, &u16)| pair.0 == pair.1;
        let start = self.letters.iter().zip(letters).take_while(same).count();
        let (old, new) = (&self.letters[start..], &letters[start..]);
        let end = old.iter().rev().zip(new.iter().rev()).take_while(same).count();
        let (last, next) = (start + old.len() - end, start + new.len() - end);
        if end == 0 && last == self.letters.len() {
            self.letters.truncate(start);
            self.letters.extend_from_slice(&letters[start..]);
        } else {
            self.letters
                .splice(start..last, letters[start..next].iter().copied());
        }
        let untouched = |range: Range<usize>| {
            if range.end < start {
                Some(range)
            } else {
                (range.start > last).then(|| range.start - last + next..range.end - last + next)
            }
        };
        self.marks.retain_mut(|range| {
            if range.end < start {
                true
            } else if range.start > last {
                range.start = range.start - last + next;
                range.end = range.end - last + next;
                true
            } else {
                false
            }
        });
        self.pending.replace(start..last, next);
        self.add(start..next);
        if let Some(kept) = self.skipped.take().and_then(untouched) {
            self.add(kept);
        }
    }

    fn check(&mut self, seen: Range<usize>, caret: Option<usize>, mut check: impl FnMut(&Word, &mut Vec<Range<usize>>)) {
        let Some(wanted) = self.pending.first_in(seen) else { return };
        let mut range = surroundings(&self.letters, wanted);
        if range.len() > MOST_LETTERS {
            let cut = range.start + MOST_LETTERS;
            range.end = surroundings(&self.letters, cut..cut).end;
        }
        let words = words(&self.letters, range.clone());
        let typed = caret.and_then(|caret| words.iter().position(|word| word.range.start <= caret && caret <= word.range.end));
        let (mut found, began) = (Vec::new(), Instant::now());
        for (index, word) in words.iter().enumerate() {
            if Some(index) == typed {
                continue;
            }
            check(word, &mut found);
            if began.elapsed() > self.longest_turn && word.range.end < range.end {
                range.end = word.range.end;
                break;
            }
        }
        self.pending.remove(range.clone());
        if let Some(typed) = typed {
            self.skipped = Some(words[typed].range.clone());
        }
        self.marks.retain(|mark| mark.end <= range.start || range.end <= mark.start);
        self.marks.append(&mut found);
        self.marks.sort_by_key(|mark| mark.start);
    }
}

#[derive(Default)]
struct Pending(Vec<Range<usize>>);

impl Pending {
    fn first_in(&self, seen: Range<usize>) -> Option<Range<usize>> {
        let first = self.0.get(self.0.partition_point(|range| range.end <= seen.start))?;
        let shared = first.start.max(seen.start)..first.end.min(seen.end);
        (!shared.is_empty()).then_some(shared)
    }

    fn insert(&mut self, mut range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let from = self.0.partition_point(|known| known.end < range.start);
        let to = self.0.partition_point(|known| known.start <= range.end);
        if from < to {
            range = range.start.min(self.0[from].start)..range.end.max(self.0[to - 1].end);
        }
        self.0.splice(from..to, [range]);
    }

    fn remove(&mut self, range: Range<usize>) {
        self.replace(range.clone(), range.end);
    }

    fn replace(&mut self, range: Range<usize>, next: usize) {
        let mut kept = Vec::with_capacity(self.0.len() + 1);
        for known in self.0.drain(..) {
            let before = known.start..known.end.min(range.start);
            let after = known.start.max(range.end)..known.end;
            kept.extend((!before.is_empty()).then_some(before));
            kept.extend((!after.is_empty()).then(|| after.start - range.end + next..after.end - range.end + next));
        }
        self.0 = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dictionary;

    fn dictionary() -> Dictionary {
        Dictionary::read(b"SET UTF-8\nTRY aehlorstw\nSFX S Y 1\nSFX S 0 s .\n", b"3\nhello\nworld/S\nthe\n").unwrap()
    }

    struct Typed {
        words: Dictionary,
        letters: Vec<u16>,
        selection: Range<usize>,
        is_composing: bool,
        spelling: FieldSpelling,
    }

    impl Typed {
        fn new(longest_turn: Duration) -> Self {
            Self { words: dictionary(), letters: Vec::new(), selection: 0..0, is_composing: false, spelling: FieldSpelling::with_longest_turn(longest_turn) }
        }

        fn update(&mut self, is_typing: bool, is_left: bool, seen: Range<usize>) {
            let edit = Edited { letters: &self.letters, selection: self.selection.clone(), is_typing, is_composing: self.is_composing, is_left };
            let words = &self.words;
            self.spelling.update(edit, 0, seen, |word, found| wrong(words, word, found));
        }

        fn write(&mut self, text: &str) -> &mut Self {
            for letter in text.encode_utf16() {
                self.letters.splice(self.selection.clone(), [letter]);
                self.selection = self.selection.start + 1..self.selection.start + 1;
                self.update(true, false, 0..usize::MAX);
            }
            self
        }

        fn place(&mut self, caret: usize) -> &mut Self {
            self.selection = caret..caret;
            self.update(false, false, 0..usize::MAX);
            self
        }

        fn marks(&self) -> &[Range<usize>] {
            self.spelling.marks()
        }
    }

    fn wrong(words: &Dictionary, word: &Word, found: &mut Vec<Range<usize>>) {
        word.misspellings(found, || words.uses_middle_dot(), |word| words.accepts(&String::from_utf16_lossy(&word.letters)));
    }

    fn all(words: &Dictionary, letters: &[u16]) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        super::words(letters, 0..letters.len()).iter().for_each(|word| wrong(words, word, &mut found));
        found
    }

    #[test]
    fn a_word_is_marked_when_the_caret_leaves_it() {
        let mut field = Typed::new(Duration::MAX);
        assert_eq!(field.write("hello wrold").marks(), []);
        assert_eq!(field.write(",").marks(), [6..11]);
        assert_eq!(field.write(" teh").marks(), [6..11]);
        assert_eq!(field.place(0).marks(), [6..11, 13..16]);
        assert_eq!(field.spelling.mark_at(16), Some(13..16));
        assert_eq!(field.spelling.mark_at(12), None);
    }

    #[test]
    fn a_mark_goes_while_the_word_is_typed_on_and_moves_with_the_text() {
        let mut field = Typed::new(Duration::MAX);
        field.write("wrold hello ").place(5);
        assert_eq!(field.write("s").marks(), []);
        assert_eq!(field.write(" ").marks(), [0..6]);
        assert_eq!(field.place(0).write("the ").marks(), []);
        assert_eq!(field.place(16).marks(), [4..10]);
    }

    #[test]
    fn marked_text_of_an_input_method_waits() {
        let mut field = Typed::new(Duration::MAX);
        field.write("wrold hello ").place(0).is_composing = true;
        assert_eq!(field.write("teh").marks(), []);
        field.is_composing = false;
        assert_eq!(field.place(3).marks(), []);
        assert_eq!(field.write(" ").marks(), [0..3]);
        assert_eq!(field.place(16).marks(), [0..3, 4..9]);
    }

    #[test]
    fn only_what_is_seen_is_checked() {
        let mut field = Typed::new(Duration::MAX);
        field.letters = "hello wrold ".repeat(1000).encode_utf16().collect();
        while field.spelling.needs_update(0, 6000..6100) {
            field.update(false, false, 6000..6100);
        }
        assert!(field.spelling.is_pending());
        assert_eq!(field.marks().iter().filter(|mark| mark.start < 6100 && mark.end > 6000).count(), 8);
        assert!(field.marks().len() < 400);
    }

    #[test]
    fn a_slow_check_goes_on_in_the_next_turn() {
        let mut field = Typed::new(LONGEST_TURN);
        field.letters = "hello wrold ".repeat(20).encode_utf16().collect();
        let (mut turns, mut checked) = (0, 0);
        while field.spelling.needs_update(0, 0..usize::MAX) {
            let edit = Edited { letters: &field.letters, selection: 0..0, is_typing: false, is_composing: false, is_left: true };
            field.spelling.update(edit, 0, 0..usize::MAX, |word, found| {
                checked += 1;
                if checked % 10 == 0 {
                    std::thread::sleep(LONGEST_TURN * 2);
                }
                wrong(&field.words, word, found);
            });
            turns += 1;
        }
        assert!(turns > 3);
        assert_eq!(field.marks(), all(&field.words, &field.letters));
    }

    #[test]
    fn marks_are_those_of_the_whole_text_after_any_edits() {
        let long = "hello wrold ".repeat(90);
        let run = "wrold,".repeat(30);
        let pieces = [&long, &run, "wrold", " ", "hello", ",", "-", "teh", "@", "\n", "the", "'", ".", "é", "👍", "s", ""];
        let mut state = 0x5EEDu64;
        let mut random = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit.max(1) as u64) as usize
        };
        for _ in 0..40 {
            let mut field = Typed::new(LONGEST_TURN);
            for _ in 0..60 {
                let start = random(field.letters.len() + 1);
                let end = (start + [0, 0, random(8)][random(3)]).min(field.letters.len());
                let piece: Vec<_> = pieces[random(pieces.len())].encode_utf16().collect();
                let caret = start + piece.len();
                field.letters.splice(start..end, piece);
                field.selection = caret..caret;
                if field.letters.len() > 6000 {
                    let cut = random(field.letters.len());
                    field.letters.drain(..cut);
                    field.selection = 0..0;
                }
                field.is_composing = random(8) == 0;
                if random(3) > 0 {
                    let from = random(field.letters.len() + 1);
                    let seen = [0..usize::MAX, from..from + random(400)][random(2)].clone();
                    field.update(random(2) == 0, false, seen);
                }
            }
            field.is_composing = false;
            field.update(false, true, 0..usize::MAX);
            while field.spelling.is_pending() {
                field.update(false, true, 0..usize::MAX);
            }
            assert_eq!(field.marks(), all(&field.words, &field.letters), "{}", String::from_utf16_lossy(&field.letters));
        }
    }
}
