use std::ops::Range;

fn numeric_letters(c: char) -> bool {
    matches!(c as u32,
        0x3405 | 0x3483 | 0x382a | 0x3b4d | 0x4e00 | 0x4e03 | 0x4e07 | 0x4e09 | 0x4e24 | 0x4e5d |
        0x4e8c | 0x4e94 | 0x4e96 | 0x4eac | 0x4ebf..=0x4ec0 | 0x4edf | 0x4ee8 | 0x4f0d | 0x4f70 |
        0x4fe9 | 0x5006 | 0x5104 | 0x5146 | 0x5169 | 0x516b | 0x516d | 0x5341 | 0x5343..=0x5345 |
        0x534c | 0x53c1..=0x53c4 | 0x56db | 0x58f1 | 0x58f9 | 0x5e7a | 0x5efe..=0x5eff |
        0x5f0c..=0x5f0e | 0x5f10 | 0x62d0 | 0x62fe | 0x634c | 0x67d2 | 0x6d1e | 0x6f06 | 0x7396 |
        0x767e | 0x7695 | 0x79ed | 0x8086 | 0x842c | 0x8cae | 0x8cb3 | 0x8d30 | 0x920e | 0x94a9 |
        0x9621 | 0x9646 | 0x964c | 0x9678 | 0x96f6 | 0xf96b | 0xf973 | 0xf978 | 0xf9b2 | 0xf9d1 |
        0xf9d3 | 0xf9fd | 0x12038..=0x12039 | 0x12079 | 0x12226 | 0x1222b | 0x1230b | 0x1230d |
        0x12399 | 0x20001 | 0x20064 | 0x200e2 | 0x20121 | 0x2092a | 0x20983 | 0x2098c | 0x2099c |
        0x20aea | 0x20afd | 0x20b19 | 0x22390 | 0x22998 | 0x23b1b | 0x2626d | 0x2f890)
}

fn added_after_unicode_17(c: char) -> bool {
    matches!(c as u32,
        0x558 | 0x58b..=0x58c | 0x5c8..=0x5c9 | 0x208f | 0x209d..=0x209f | 0xa7dd | 0xa7e2 | 0xab6c..=0xab6d |
        0x107bb..=0x107bf | 0x10ecb..=0x10ecd | 0x10ed9..=0x10eee | 0x10ef3 | 0x10ef5 | 0x10ef7..=0x10ef8 |
        0x11b0a | 0x11df0..=0x11df1 | 0x1246f | 0x12475..=0x1247f | 0x12550..=0x12686 | 0x18cd6..=0x18cda |
        0x18d1f..=0x18d20 | 0x18e00..=0x19191 | 0x191a0..=0x191d2 | 0x1b123..=0x1b128 | 0x1b168 | 0x1d6a6 |
        0x1df1f..=0x1df24 | 0x1df2b..=0x1df81 | 0x1df90..=0x1df96 | 0x1dfcd..=0x1dfff | 0x2b81e | 0x3d000..=0x3fc3f)
}

#[derive(Clone, Copy)]
pub struct WordPart<'a> {
    pub text: &'a str,
    letter: bool,
    number: bool,
}

impl<'a> WordPart<'a> {
    fn new(text: &'a str) -> Self {
        let first = text.chars().next().filter(|&c| c.is_ascii() || !added_after_unicode_17(c));
        Self::classified(
            text,
            first.is_some_and(char::is_alphabetic),
            first.is_some_and(|c| c.is_numeric() || c >= '\u{3405}' && numeric_letters(c)),
        )
    }

    pub fn classified(text: &'a str, letter: bool, number: bool) -> Self {
        let emoji = text.len() > 3 && (letter || number) && loom_strings::has_emoji_style(text);
        Self { text, letter: letter && !emoji, number: number && !emoji }
    }

    pub fn is_word_body(self) -> bool {
        self.letter || self.number || self.text == "_"
    }

    fn hebrew(self) -> bool {
        self.text.chars().next().is_some_and(|c| matches!(c as u32, 0x5d0..=0x5f2 | 0xfb1d..=0xfb4f))
    }

    pub fn is_word(self, before: Option<Self>, after: Option<Self>) -> bool {
        if self.is_word_body() {
            return true;
        }
        let Some(before) = before else { return false };
        if matches!(self.text, "'" | "׳") && before.hebrew() {
            return true;
        }
        let Some(after) = after else { return false };
        match self.text {
            "\"" | "״" => before.hebrew() && after.hebrew(),
            "," | ";" | "\u{37e}" | "٫" | "٬" => before.number && after.number,
            "\u{ad}" | "·" | "\u{387}" => before.letter && after.letter,
            "'" | "’" | "." | "׳" => before.number && after.number || before.letter && after.letter,
            _ => false,
        }
    }

    pub fn run(self, before: Option<Self>, after: Option<Self>) -> Option<WordRun> {
        if self.is_word(before, after) {
            Some(WordRun::Letters)
        } else {
            loom_strings::is_emoji(self.text).then_some(WordRun::Emoji)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordRun {
    Letters,
    Emoji,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub run: usize,
    pub character: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FieldRun<'a> {
    pub line: usize,
    pub joins_previous: bool,
    pub is_backwards: bool,
    pub bytes: Range<usize>,
    pub characters: &'a [u8],
    pub words: &'a [u8],
    pub ends_with_break: bool,
}

struct Start {
    line: usize,
    byte: usize,
    offset: usize,
    character: usize,
    word: usize,
    joins_previous: bool,
    is_backwards: bool,
    ends_with_break: bool,
}

pub struct FieldTextRuns {
    starts: Vec<Start>,
    bytes: usize,
    characters: Vec<u8>,
    units: Vec<u8>,
    words: Vec<u8>,
}

impl FieldTextRuns {
    const MAX: usize = u8::MAX as usize;

    pub fn new(text: &str, line_starts: &[usize], mut is_backwards: impl FnMut(usize, Range<usize>) -> bool) -> Self {
        let mut runs = Self {
            starts: Vec::with_capacity(line_starts.len().min(text.len() + 1)),
            bytes: 0,
            characters: Vec::with_capacity(text.len()),
            units: Vec::with_capacity(text.len()),
            words: Vec::new(),
        };
        let mut offset = 0;
        let mut line = 0;
        let mut opens_line = true;
        let mut backwards = false;
        let mut followed = None;
        let mut previous = None;
        let mut parts = loom_strings::characters(text).map(WordPart::new).peekable();
        loop {
            while line + 1 < line_starts.len() && line_starts[line + 1] <= runs.bytes {
                line += 1;
                opens_line = true;
            }
            let Some(part) = parts.next() else {
                if opens_line {
                    runs.open(line, offset, false, false);
                }
                break;
            };
            let is_break = matches!(part.text, "\n" | "\r\n");
            if !is_break {
                backwards = is_backwards(line, runs.bytes..runs.bytes + part.text.len());
            }
            let word = part.run(previous, parts.peek().copied());
            let mut starts_word = word.is_some() && word != followed;
            previous = Some(part);
            followed = word;
            let mut rest = part.text;
            while !rest.is_empty() {
                if opens_line
                    || runs.starts.last().is_some_and(|run| {
                        run.is_backwards != backwards || runs.characters.len() - run.character == Self::MAX
                    })
                {
                    runs.open(line, offset, !opens_line, backwards);
                    opens_line = false;
                }
                let last = runs.starts.len() - 1;
                let run = &mut runs.starts[last];
                if starts_word {
                    runs.words.push((runs.characters.len() - run.character) as u8);
                    starts_word = false;
                }
                let mut bytes = rest.len().min(Self::MAX);
                while !rest.is_char_boundary(bytes) {
                    bytes -= 1;
                }
                let units = if bytes == 1 { 1 } else { rest[..bytes].encode_utf16().count() };
                runs.characters.push(bytes as u8);
                runs.units.push(units as u8);
                run.ends_with_break = is_break;
                runs.bytes += bytes;
                offset += units;
                rest = &rest[bytes..];
            }
            opens_line = is_break;
        }
        runs
    }

    fn open(&mut self, line: usize, offset: usize, joins_previous: bool, is_backwards: bool) {
        self.starts.push(Start {
            line,
            byte: self.bytes,
            offset,
            character: self.characters.len(),
            word: self.words.len(),
            joins_previous,
            is_backwards,
            ends_with_break: false,
        });
    }

    fn end(&self, index: usize) -> usize {
        self.starts.get(index + 1).map_or(self.characters.len(), |s| s.character)
    }

    pub fn run(&self, index: usize) -> Option<FieldRun<'_>> {
        let start = self.starts.get(index)?;
        let next = self.starts.get(index + 1);
        Some(FieldRun {
            line: start.line,
            joins_previous: start.joins_previous,
            is_backwards: start.is_backwards,
            bytes: start.byte..next.map_or(self.bytes, |s| s.byte),
            characters: &self.characters[start.character..self.end(index)],
            words: &self.words[start.word..next.map_or(self.words.len(), |s| s.word)],
            ends_with_break: start.ends_with_break,
        })
    }

    pub fn runs(&self) -> impl Iterator<Item = FieldRun<'_>> {
        (0..self.starts.len()).filter_map(|i| self.run(i))
    }

    pub fn position(&self, offset: usize, line: Option<usize>) -> Position {
        let mut run = self.starts.partition_point(|s| s.offset <= offset) - 1;
        if run > 0 && self.starts[run].offset == offset && Some(self.starts[run].line) != line {
            let previous = &self.starts[run - 1];
            if !previous.ends_with_break && Some(previous.line) == line {
                run -= 1;
            }
        }
        let mut end = self.starts[run].offset;
        let character = self.units[self.starts[run].character..self.end(run)]
            .iter()
            .take_while(|&&size| {
                end += usize::from(size);
                end <= offset
            })
            .count();
        Position { run, character }
    }

    /// Начальное смещение UTF-16 и длины отдельных частей выбранного прогона.
    pub fn run_units(&self, run: usize) -> Option<(usize, &[u8])> {
        let start = self.starts.get(run)?;
        Some((start.offset, &self.units[start.character..self.end(run)]))
    }

    pub fn offsets(&self, run: usize) -> Vec<usize> {
        let Some(start) = self.starts.get(run) else { return Vec::new() };
        let sizes = &self.units[start.character..self.end(run)];
        let mut offsets = Vec::with_capacity(sizes.len() + 1);
        let mut offset = start.offset;
        offsets.push(offset);
        for &size in sizes {
            offset += usize::from(size);
            offsets.push(offset);
        }
        offsets
    }

    pub fn offset(&self, position: Position) -> Option<(usize, usize)> {
        let start = self.starts.get(position.run)?;
        let sizes = &self.units[start.character..self.end(position.run)];
        let units: usize = sizes.iter().take(position.character).map(|&size| usize::from(size)).sum();
        Some((start.offset + units, start.line))
    }
}
