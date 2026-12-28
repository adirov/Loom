use crate::controls::{
    characters::Characters,
    code_entry::{CodeEntry, TypedCode},
    field::Grapheme,
};
use super::motion::FRAME;
use loom_motion::{CodeDigitCells, CodeDigitPose};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeFieldDigit {
    pub cell: usize,
    pub digit: u8,
    pub pose: CodeDigitPose,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodeFieldSample {
    pub count: u8,
    pub outlined: Option<usize>,
    pub disabled: bool,
    pub digits: Vec<CodeFieldDigit>,
    pub shifts: Vec<(usize, f64)>,
}

impl CodeFieldSample {
    pub fn shift(&self, cell: usize) -> f64 {
        self.shifts.iter().find(|shift| shift.0 == cell).map_or(0., |shift| shift.1)
    }
}

#[derive(Default)]
pub(crate) struct CodeDigits {
    pub(crate) instance: u32,
    entry: CodeEntry,
    pub(crate) cells: CodeDigitCells,
    pub(crate) sample: CodeFieldSample,
}

pub(crate) struct DecimalCharacters;

fn decimal_value(ch: char) -> Option<u8> {
    if let Some(d) = ch.to_digit(10) {
        return Some(d as u8);
    }
    let code = ch as u32;
    for base in [0xFF10, 0x0660, 0x06F0, 0x0966] {
        if (base..base + 10).contains(&code) {
            return Some((code - base) as u8);
        }
    }
    None
}

impl Characters for DecimalCharacters {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        Some(Cow::Owned(
            text.chars()
                .map(|ch| {
                    let decimal = decimal_value(ch);
                    Grapheme {
                        bytes: ch.len_utf8(),
                        number: decimal.is_some() || ch.is_numeric(),
                        decimal,
                        ..Default::default()
                    }
                })
                .collect(),
        ))
    }
}

impl CodeDigits {
    pub(crate) fn update(
        &mut self,
        instance: u32,
        typed: Option<&TypedCode>,
        count: u8,
        text: &str,
        caret: Option<usize>,
        focused: bool,
        disabled: bool,
        draws_frame: bool,
        time: f64,
    ) -> Option<f64> {
        self.instance = instance;
        if let Some(typed) = typed {
            self.entry.clone_from(&typed.entry);
        }
        let _ = self.entry.resize(i32::from(count));
        let _ = self.entry.show(&DecimalCharacters, text);
        self.entry.focused = caret.map(|offset| self.entry.cell(offset));
        let waits = !draws_frame && self.cells.differs(self.entry.cells());
        if !waits {
            self.cells.show(self.entry.cells(), time);
        }
        self.sample.count = count;
        self.sample.outlined = self.entry.outlined(focused, disabled);
        self.sample.disabled = disabled;
        self.sample.digits.clear();
        for cell in 0..usize::from(count) {
            for digit in self.cells.digits(cell, time) {
                if digit.pose.opacity > 0.0 {
                    self.sample.digits.push(CodeFieldDigit {
                        cell,
                        digit: digit.digit,
                        pose: digit.pose,
                    });
                }
            }
        }
        if waits { Some(0.) } else { self.cells.is_moving(time).then_some(FRAME) }
    }
}
