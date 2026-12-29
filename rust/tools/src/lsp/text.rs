#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub character: usize,
}

#[derive(Clone, Copy, Default)]
struct Line {
    byte: usize,
    start: usize,
    end: usize,
}

#[derive(Clone)]
pub struct Text {
    text: String,
    lines: Vec<Line>,
    units: usize,
}

impl Text {
    pub fn new(text: String) -> Self {
        let mut this = Self {
            text,
            lines: Vec::new(),
            units: 0,
        };
        this.index();
        this
    }

    fn index(&mut self) {
        self.lines.clear();
        let mut current = Line::default();
        let mut offset = 0;
        let mut chars = self.text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            if c == '\n' || c == '\r' {
                current.end = offset;
                self.lines.push(current);
                let crlf = c == '\r' && chars.next_if(|(_, next)| *next == '\n').is_some();
                offset += 1 + usize::from(crlf);
                current = Line {
                    start: offset,
                    byte: at + 1 + usize::from(crlf),
                    end: offset,
                };
            } else {
                offset += c.len_utf16()
            }
        }
        current.end = offset;
        self.lines.push(current);
        self.units = offset;
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
    pub fn units(&self) -> usize {
        self.units
    }

    pub fn offset(&self, p: Position) -> usize {
        self.lines
            .get(p.line)
            .map_or(self.units, |l| l.start + p.character.min(l.end - l.start))
    }

    fn line(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|l| l.start <= offset)
            .saturating_sub(1)
    }

    pub fn position(&self, offset: usize) -> Position {
        let line = self.line(offset);
        Position {
            line,
            character: offset.min(self.lines[line].end) - self.lines[line].start,
        }
    }

    fn boundary(&self, offset: usize, line: Line) -> (usize, bool) {
        let mut units = line.start;
        for (byte, c) in self.text[line.byte..].char_indices() {
            if units == offset {
                return (line.byte + byte, false);
            }
            units += c.len_utf16();
            if units > offset {
                return (line.byte + byte, true);
            }
        }
        (self.text.len(), false)
    }

    pub fn replace(&mut self, from: Position, to: Position, new: &str) -> bool {
        let start = self.offset(from);
        let end = self.offset(to);
        if start > end {
            return false;
        }
        let line = self.line(start);
        let (a, split_a) = self.boundary(start, self.lines[line]);
        let (b, split_b) = self.boundary(end, self.lines[self.line(end)]);
        let after = if split_b {
            b + self.text[b..].chars().next().unwrap().len_utf8()
        } else {
            b
        };
        if split_a || split_b {
            let mut units = Vec::new();
            if split_a {
                units.push(self.text[a..].encode_utf16().next().unwrap())
            }
            units.extend(new.encode_utf16());
            if split_b {
                units.push(self.text[b..].encode_utf16().nth(1).unwrap())
            }
            self.text
                .replace_range(a..after, &String::from_utf16_lossy(&units));
            self.index();
        } else {
            self.text.replace_range(a..b, new);
            let units = new.encode_utf16().count();
            let removed = end - start;
            if end <= self.lines[line].end
                && !new.contains(['\r', '\n'])
                && self.lines[line].end - self.lines[line].start + units > removed
            {
                self.units = self.units - removed + units;
                self.lines[line].end = self.lines[line].end - removed + units;
                for l in &mut self.lines[line + 1..] {
                    l.start = l.start - removed + units;
                    l.end = l.end - removed + units;
                    l.byte = l.byte - (b - a) + new.len();
                }
            } else {
                self.index()
            }
        }
        true
    }
}
