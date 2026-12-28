use crate::curve::{Curve, CurveKind, Preset, SpringCurve};
use std::sync::LazyLock;

const DURATION: f64 = 0.2;
const TOP: f64 = 7.0;
const RISE: f64 = 5.0;
const SMALLEST: f64 = 0.1;
const LEAST: f64 = 0.01;
const CELL_SIDE: f64 = 40.0;

static GROWTH: LazyLock<SpringCurve> =
    LazyLock::new(|| SpringCurve::settling_in(5.0, 900.0, 88.0, DURATION));

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeDigitPose {
    pub rise: f64,
    pub scale: f64,
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeDigit {
    pub digit: u8,
    pub pose: CodeDigitPose,
}

pub struct CodeDigitMotion;

impl CodeDigitMotion {
    pub const EASE: Curve = Curve::new(CurveKind::Preset(Preset::EaseOut), DURATION, 0.0);

    pub fn frame(width: f64, height: f64) -> [f64; 4] {
        [((CELL_SIDE - width) / 2.0).round(), TOP, width, height]
    }

    pub fn entering(elapsed: f64) -> CodeDigitPose {
        if elapsed >= DURATION {
            return CodeDigitPose { rise: 0.0, scale: 1.0, opacity: 1.0 };
        }
        let shown = Self::EASE.progress(elapsed);
        let left = GROWTH.remaining(elapsed.max(0.0));
        CodeDigitPose {
            rise: RISE * (1.0 - shown),
            scale: 1.0 - (1.0 - SMALLEST) * left,
            opacity: shown,
        }
    }

    pub fn leaving(elapsed: f64, from_opacity: f64) -> CodeDigitPose {
        let gone = Self::EASE.progress(elapsed);
        CodeDigitPose {
            rise: 0.0,
            scale: 1.0 - (1.0 - LEAST) * gone,
            opacity: from_opacity * (1.0 - gone),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Leaving {
    digit: u8,
    opacity: f64,
    start: f64,
}

impl Leaving {
    fn pose(self, time: f64) -> CodeDigitPose {
        CodeDigitMotion::leaving(time - self.start, self.opacity)
    }
}

#[derive(Clone, Debug)]
struct Cell {
    digit: Option<u8>,
    start: f64,
    leaving: Vec<Leaving>,
}

impl Default for Cell {
    fn default() -> Self {
        Self { digit: None, start: f64::NEG_INFINITY, leaving: Vec::new() }
    }
}

impl Cell {
    fn pose(&self, time: f64) -> CodeDigitPose {
        CodeDigitMotion::entering(time - self.start)
    }

    fn show(&mut self, next: Option<u8>, time: f64) {
        self.leaving.retain(|item| CodeDigitCells::is_window(item.start, time));
        if self.digit == next {
            return;
        }
        if let Some(digit) = self.digit {
            self.leaving.push(Leaving {
                digit,
                opacity: self.pose(time).opacity,
                start: time,
            });
        }
        self.digit = next;
        self.start = time;
    }
}

#[derive(Clone, Debug, Default)]
pub struct CodeDigitCells {
    cells: Vec<Cell>,
}

impl CodeDigitCells {
    pub fn reset(&mut self) {
        self.cells.clear();
    }

    fn is_window(start: f64, time: f64) -> bool {
        time - start < DURATION
    }

    pub fn show(&mut self, digits: &[Option<u8>], time: f64) {
        let is_new = self.cells.is_empty();
        self.cells.resize_with(digits.len(), Cell::default);
        for (cell, &next) in self.cells.iter_mut().zip(digits) {
            if is_new {
                cell.digit = next;
            } else {
                cell.show(next, time);
            }
        }
    }

    pub fn differs(&self, digits: &[Option<u8>]) -> bool {
        !self.cells.is_empty() && !self.cells.iter().map(|cell| cell.digit).eq(digits.iter().copied())
    }

    pub fn digits(&self, cell: usize, time: f64) -> Vec<CodeDigit> {
        let Some(current) = self.cells.get(cell) else {
            return Vec::new();
        };
        let mut out: Vec<CodeDigit> = current
            .leaving
            .iter()
            .map(|item| CodeDigit { digit: item.digit, pose: item.pose(time) })
            .collect();
        if let Some(digit) = current.digit {
            out.push(CodeDigit { digit, pose: current.pose(time) });
        }
        out
    }

    pub fn is_moving(&self, time: f64) -> bool {
        self.cells.iter().any(|cell| {
            !cell.leaving.is_empty()
                || (cell.digit.is_some() && Self::is_window(cell.start, time))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_and_leaving_match_swift_endpoints() {
        let start = CodeDigitMotion::entering(0.0);
        assert!((start.rise - 5.0).abs() < 1e-9);
        assert!((start.scale - 0.1).abs() < 1e-9);
        assert!((start.opacity - 0.0).abs() < 1e-9);

        let end = CodeDigitMotion::entering(0.2);
        assert_eq!(end, CodeDigitPose { rise: 0.0, scale: 1.0, opacity: 1.0 });

        let mid = CodeDigitMotion::entering(0.1);
        assert!(mid.rise > 0.0 && mid.rise < 5.0);
        assert!(mid.scale > 0.1);
        assert!(mid.opacity > 0.5 && mid.opacity < 1.0);

        let leave_mid = CodeDigitMotion::leaving(0.1, 1.0);
        assert_eq!(leave_mid.rise, 0.0);
        assert!(leave_mid.scale > 0.01 && leave_mid.scale < 1.0);
        assert!(leave_mid.opacity > 0.0 && leave_mid.opacity < 1.0);

        let leave_end = CodeDigitMotion::leaving(0.2, 0.8);
        assert!((leave_end.scale - 0.01).abs() < 1e-9);
        assert!(leave_end.opacity.abs() < 1e-9);
    }

    #[test]
    fn initial_digits_are_settled_and_changes_produce_leaving_and_entering() {
        let mut cells = CodeDigitCells::default();
        cells.show(&[Some(4), None], 0.0);
        assert!(!cells.is_moving(0.0));
        assert_eq!(
            cells.digits(0, 0.0),
            vec![CodeDigit {
                digit: 4,
                pose: CodeDigitPose { rise: 0.0, scale: 1.0, opacity: 1.0 },
            }]
        );

        cells.show(&[Some(7), None], 1.0);
        assert!(cells.is_moving(1.1));
        let shown = cells.digits(0, 1.1);
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].digit, 4);
        assert_eq!(shown[0].pose, CodeDigitMotion::leaving(1.1 - 1.0, 1.0));
        assert_eq!(shown[1].digit, 7);
        assert_eq!(shown[1].pose, CodeDigitMotion::entering(1.1 - 1.0));

        cells.show(&[Some(7), None], 1.25);
        assert!(!cells.is_moving(1.25));
        assert_eq!(cells.digits(0, 1.25).len(), 1);
    }
}
