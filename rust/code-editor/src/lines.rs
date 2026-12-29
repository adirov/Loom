use crate::range::NsRange;

/// The UTF-16 offset where each line starts. A line ends after `\n` only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineOffsetIndex {
    starts: Vec<usize>,
    total_length: usize,
    may_contain_non_ascii: bool,
}

impl Default for LineOffsetIndex {
    fn default() -> Self {
        Self { starts: vec![0], total_length: 0, may_contain_non_ascii: false }
    }
}

impl LineOffsetIndex {
    pub fn starts(&self) -> &[usize] {
        &self.starts
    }

    pub fn total_length(&self) -> usize {
        self.total_length
    }

    pub fn may_contain_non_ascii(&self) -> bool {
        self.may_contain_non_ascii
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    pub fn rebuild(&mut self, text: &[u16]) {
        self.starts.clear();
        (self.total_length, self.may_contain_non_ascii) = Self::scan(text.iter().copied(), |start| self.starts.push(start));
    }

    pub fn scan(text: impl Iterator<Item = u16>, mut line: impl FnMut(usize)) -> (usize, bool) {
        let mut length = 0;
        let mut non_ascii = false;
        line(0);
        for unit in text {
            length += 1;
            if unit == 10 {
                line(length);
            } else if unit > 127 {
                non_ascii = true;
            }
        }
        (length, non_ascii)
    }

    pub fn replace(&mut self, range: NsRange, replacement: &[u16]) {
        let first = self.line(range.location);
        let last = first.max(self.line(range.max()));
        let mut added = Vec::new();
        for (index, &unit) in replacement.iter().enumerate() {
            if unit == 10 {
                added.push(range.location + index + 1);
            } else if unit > 127 {
                self.may_contain_non_ascii = true;
            }
        }
        let new_end = range.location + replacement.len();
        let count = added.len();
        self.starts.splice(first..last, added);
        self.total_length = self.total_length + replacement.len() - range.length;
        let old_end = range.max();
        if new_end >= old_end {
            let delta = new_end - old_end;
            if delta != 0 {
                for start in &mut self.starts[first + count..] {
                    *start += delta;
                }
            }
        } else {
            let delta = old_end - new_end;
            for start in &mut self.starts[first + count..] {
                *start -= delta;
            }
        }
    }

    /// Applies an edit that stays inside one line. Returns false when the edit changes the lines or the length.
    pub fn apply_edit(&mut self, range: NsRange, replacement: &[u16], new_length: usize) -> bool {
        let Some(non_ascii) = Self::adjust(&mut self.starts, self.total_length, range, replacement.iter().copied(), new_length) else {
            return false;
        };
        self.total_length = new_length;
        self.may_contain_non_ascii |= non_ascii;
        true
    }

    pub fn adjust(
        starts: &mut [usize],
        length: usize,
        range: NsRange,
        replacement: impl Iterator<Item = u16>,
        new_length: usize,
    ) -> Option<bool> {
        let end = range.location.checked_add(range.length)?;
        let line = Self::locate(starts, length, range.location);
        if end > length || starts.get(line).is_some_and(|&next| end >= next) {
            return None;
        }
        let mut non_ascii = false;
        let mut count = 0;
        for unit in replacement {
            if unit == 10 {
                return None;
            }
            non_ascii |= unit > 127;
            count += 1;
        }
        if (length - range.length).checked_add(count) != Some(new_length) {
            return None;
        }
        if length != new_length {
            let delta = new_length.wrapping_sub(length);
            for start in starts.get_mut(line..)? {
                *start = start.wrapping_add(delta);
            }
        }
        Some(non_ascii)
    }

    pub fn locate(starts: &[usize], length: usize, offset: usize) -> usize {
        let clamped = offset.min(length);
        starts.partition_point(|&start| start <= clamped).max(1)
    }

    /// The 1-based line holding `offset`; an offset past the end belongs to the last line.
    pub fn line(&self, offset: usize) -> usize {
        Self::locate(&self.starts, self.total_length, offset)
    }

    pub fn line_and_column(&self, offset: usize) -> (usize, usize) {
        let line = self.line(offset);
        let start = self.starts[line.min(self.starts.len()) - 1];
        (line, (offset + 1).saturating_sub(start).max(1))
    }

    pub fn offset(&self, line: usize) -> usize {
        self.starts[line.saturating_sub(1).min(self.starts.len() - 1)]
    }
}
