use std::collections::BTreeMap;

pub(crate) struct Attribute<T> {
    base: Option<T>,
    marks: BTreeMap<usize, T>,
}

impl<T> Default for Attribute<T> {
    fn default() -> Self {
        Self {
            base: None,
            marks: BTreeMap::new(),
        }
    }
}

impl<T: Copy> Attribute<T> {
    pub(crate) fn replace(&mut self, value: T) {
        self.base = Some(value);
        self.marks.clear();
    }

    pub(crate) fn add(&mut self, index: usize, value: T) {
        self.marks.insert(index, value);
    }

    pub(crate) fn remove(&mut self, index: usize) -> bool {
        self.marks.remove(&index);
        self.marks.is_empty() && self.base.is_none()
    }

    pub(crate) fn current(&self) -> Option<T> {
        self.marks
            .last_key_value()
            .map(|(_, &item)| item)
            .or(self.base)
    }
}

#[derive(Default)]
pub(crate) struct Events(Vec<(usize, bool, usize)>);

impl Events {
    pub(crate) fn mark(&mut self, start: usize, end: usize, index: usize) {
        if start < end {
            self.0.push((start, true, index));
            self.0.push((end, false, index));
        }
    }

    pub(crate) fn sorted(mut self) -> impl Iterator<Item = (usize, bool, usize)> {
        self.0.sort_unstable();
        self.0.into_iter()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpanFields {
    pub start: isize,
    pub length: isize,
    pub slots: [isize; 6],
}

impl SpanFields {
    fn valid(&self, length: isize) -> bool {
        self.start >= 0
            && self.length > 0
            && self.length <= length - self.start
            && self.slots != [0; 6]
            && self.slots.iter().all(|&slot| slot >= 0)
    }
}

pub fn span_plan(length: isize, marks: &[SpanFields], output: &mut [SpanFields]) -> Option<usize> {
    if length <= 0 {
        return None;
    }
    let valid = marks.iter().enumerate().filter(|(_, m)| m.valid(length));
    let mut start = 0;
    let mut written = 0;
    let mut emit = |end, slots| {
        if start < end {
            *output.get_mut(written)? = SpanFields {
                start,
                length: end - start,
                slots,
            };
            start = end;
            written += 1;
        }
        Some(())
    };
    let ordered = valid.clone().try_fold(0, |end, (_, m)| {
        (m.start >= end).then_some(m.start + m.length)
    });
    if ordered.is_some() {
        for (_, mark) in valid {
            emit(mark.start, [0; 6])?;
            emit(mark.start + mark.length, mark.slots)?;
        }
    } else {
        let mut events = Events::default();
        for (index, mark) in valid {
            events.mark(mark.start as usize, (mark.start + mark.length) as usize, index);
        }
        let mut fields: [Attribute<isize>; 6] = Default::default();
        let mut events = events.sorted().peekable();
        while let Some(&(offset, _, _)) = events.peek() {
            emit(offset as isize, std::array::from_fn(|i| fields[i].current().unwrap_or(0)))?;
            while let Some((_, add, index)) = events.next_if(|e| e.0 == offset) {
                for (field, slot) in fields.iter_mut().zip(marks[index].slots) {
                    if slot != 0 {
                        if add {
                            field.add(index, slot);
                        } else {
                            field.remove(index);
                        }
                    }
                }
            }
        }
    }
    emit(length, [0; 6])?;
    Some(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(start: isize, length: isize, slots: [isize; 6]) -> SpanFields {
        SpanFields { start, length, slots }
    }

    fn plan(length: isize, marks: &[SpanFields]) -> Vec<SpanFields> {
        let mut output = vec![SpanFields::default(); 2 * marks.len() + 1];
        let count = span_plan(length, marks, &mut output).unwrap();
        output.truncate(count);
        output
    }

    #[test]
    fn span_plan_preserves_utf16_boundaries_and_restores_each_field() {
        let length = "a😀e\u{301}z".encode_utf16().count() as isize;
        let marks = [
            mark(1, 4, [1, 1, 1, 1, 0, 0]),
            mark(2, 2, [0, 2, 0, 2, 1, 0]),
            mark(0, 3, [0, 3, 0, 0, 0, 1]),
            mark(3, 2, [0, 0, 0, 4, 0, 0]),
        ];
        assert_eq!(
            plan(length, &marks),
            [
                mark(0, 1, [0, 3, 0, 0, 0, 1]),
                mark(1, 1, [1, 3, 1, 1, 0, 1]),
                mark(2, 1, [1, 3, 1, 2, 1, 1]),
                mark(3, 1, [1, 2, 1, 4, 1, 0]),
                mark(4, 1, [1, 1, 1, 4, 0, 0]),
                mark(5, 1, [0; 6]),
            ]
        );
    }

    #[test]
    fn span_plan_ignores_invalid_marks_without_overflow_or_empty_splits() {
        let marks = [
            mark(-1, 1, [1; 6]),
            mark(isize::MIN, 1, [1; 6]),
            mark(1, 0, [1; 6]),
            mark(2, -1, [1; 6]),
            mark(2, 2, [0; 6]),
            mark(1, 1, [-1; 6]),
            mark(isize::MAX, 1, [1; 6]),
            mark(1, isize::MAX, [1; 6]),
        ];
        assert_eq!(plan(5, &marks), [mark(0, 5, [0; 6])]);
        assert_eq!(plan(isize::MAX, &marks), [mark(0, isize::MAX, [0; 6])]);
        assert_eq!(span_plan(0, &marks, &mut []), None);
        assert_eq!(span_plan(isize::MIN, &marks, &mut []), None);
    }

    #[test]
    fn span_plan_handles_more_than_the_vm_run_limit_with_and_without_sorting() {
        let mut marks: Vec<_> = (0..640).map(|i| mark(i * 2 + 1, 1, [1; 6])).collect();
        let ordered = plan(1281, &marks);
        assert_eq!(ordered.len(), 1281);
        for (i, run) in ordered.iter().enumerate() {
            assert_eq!(*run, mark(i as isize, 1, [(i % 2) as isize; 6]));
        }
        marks.reverse();
        assert_eq!(plan(1281, &marks), ordered);
    }

    #[test]
    fn span_plan_matches_individual_attribute_writes_across_all_three_range_orders() {
        let ranges: Vec<_> = (0..5).flat_map(|i| (i + 1..=5).map(move |end| (i, end - i))).collect();
        for &(a, x) in &ranges {
            for &(b, y) in &ranges {
                for &(c, z) in &ranges {
                    let marks = [
                        mark(a, x, [9, 8, 0, 7, 0, 0]),
                        mark(b, y, [0, 5, 4, 0, 1, 0]),
                        mark(c, z, [0, 3, 0, 2, 0, 1]),
                    ];
                    let mut expected = [[0; 6]; 5];
                    for m in marks {
                        for fields in &mut expected[m.start as usize..(m.start + m.length) as usize] {
                            for (field, slot) in fields.iter_mut().zip(m.slots) {
                                if slot > 0 {
                                    *field = slot;
                                }
                            }
                        }
                    }
                    let actual: Vec<_> = plan(5, &marks)
                        .into_iter()
                        .flat_map(|m| std::iter::repeat_n(m.slots, m.length as usize))
                        .collect();
                    assert_eq!(actual, expected, "{marks:?}");
                }
            }
        }
    }
}
