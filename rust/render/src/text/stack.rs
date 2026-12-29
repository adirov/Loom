use super::line_fit::{Cluster, Shaped};
use loom_runtime::layout::text::{BaselineFont, LineGrid};

const STANDARD: u8 = 0;
const COMPACT: u8 = 1;
const SINGLE: u8 = 3;

pub const STOP: u32 = 0;
pub const WHOLE: u32 = 1;
pub const LAST: u32 = 2;
pub const MEASURE: u32 = 3;
pub const COMPOSED: u32 = 4;
pub const FIT: u32 = 5;
pub const WRAP: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Stack {
    pub limit: isize,
    pub mode: u8,
    pub wraps: bool,
}

impl Stack {
    fn standard(self) -> bool {
        self.mode == STANDARD && !self.wraps
    }

    pub fn step(self, line: isize, remaining: isize, count: isize) -> u32 {
        if remaining <= 0 {
            return STOP;
        }
        if self.mode == SINGLE {
            return WHOLE;
        }
        let last = self.limit == line;
        if last && self.mode != COMPACT && !self.wraps {
            return LAST;
        }
        if count < 0 {
            return MEASURE;
        }
        if count == 0 {
            return if self.mode == COMPACT { STOP } else { COMPOSED };
        }
        if last && count < remaining { FIT } else { WRAP }
    }

    pub fn placement(self, lines: usize, alignment: u8, height: f64, spacing: f64, lift: f64) -> Placement {
        let grid = LineGrid::new(height, spacing, if self.mode == COMPACT { 0. } else { lift });
        let (ltr, rtl) = match alignment {
            1 => (0.5, 0.5),
            2 => (1., 1.),
            3 => (0., 1.),
            4 => (1., 0.),
            _ => (0., 0.),
        };
        Placement {
            advance: grid.advance(),
            height: lines as f64 * grid.advance(),
            first: grid.baseline(0),
            ltr,
            rtl,
            contains_at: if self.standard() { self.limit } else { 0 },
            skip_leading: self.standard() && alignment != 4,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub advance: f64,
    pub height: f64,
    pub first: f64,
    pub ltr: f64,
    pub rtl: f64,
    pub contains_at: isize,
    pub skip_leading: bool,
}

pub fn lift(height: f64, spacing: f64, cap: f64, reference_height: f64, reference_cap: f64) -> f64 {
    let font = |line_height, cap_height| BaselineFont { name: "", monospaced: false, line_height, cap_height };
    font(height, cap).lift(height, spacing, Some(font(reference_height, reference_cap)))
}

pub fn cut_width(width: f64, limit: f64, measured: f64, attempt: usize) -> f64 {
    if attempt == 0 {
        return if measured > width { width } else { 0. };
    }
    let overflow = measured - width;
    if attempt <= 4 && overflow > 0. && limit - overflow > 1. {
        limit - overflow
    } else {
        0.
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Cut {
    End,
    Middle,
    Start,
}

pub fn edges<T: Cluster>(clusters: &[T], room: f64, cut: Cut) -> (usize, usize) {
    let share = if cut == Cut::Middle { room / 2. } else { room };
    let (mut head, mut tail) = (0, clusters.len());
    if cut != Cut::Start {
        let mut left = share;
        while head < tail && clusters[head].width() <= left {
            left -= clusters[head].width();
            head += 1;
        }
        while head > 0 && clusters[head - 1].whitespace() {
            head -= 1;
        }
    }
    if cut != Cut::End {
        let mut left = share;
        while tail > head && clusters[tail - 1].width() <= left {
            tail -= 1;
            left -= clusters[tail].width();
        }
        while tail < clusters.len() && clusters[tail].whitespace() {
            tail += 1;
        }
    }
    (head, tail)
}

pub const FITS: u32 = 0;
pub const CLIPPED: u32 = 1;
pub const MARK_ONLY: u32 = 2;

pub fn last_line(ink: f64, width: f64, room: f64, mark: f64) -> u32 {
    if ink > width {
        if mark > room { MARK_ONLY } else { CLIPPED }
    } else {
        FITS
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clip {
    pub head: usize,
    pub tail: usize,
    pub level: isize,
}

pub fn clip(clusters: &[Shaped], levels: &[isize], room: f64, truncation: u8, rtl: bool) -> Clip {
    let cut = match truncation {
        1 => Cut::Middle,
        2 => Cut::Start,
        _ => Cut::End,
    };
    let (head, tail) = edges(clusters, room, cut);
    if levels.is_empty() || levels.len() != clusters.len() {
        return Clip { head, tail, level: 0 };
    }
    let hidden = &clusters[head..tail];
    let adjacent = if tail == clusters.len() {
        hidden.iter().position(|c| !c.whitespace()).map(|i| head + i)
    } else if head > 0 && levels[tail] % 2 == 0 {
        Some(tail)
    } else if head > 0 && rtl && levels[head - 1] == 2 {
        Some(head - 1)
    } else {
        hidden.iter().rposition(|c| !c.whitespace()).map(|i| head + i)
    };
    let level = levels[adjacent.unwrap_or_else(|| head.saturating_sub(1))];
    Clip { head, tail, level }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(mode: u8, limit: isize, wraps: bool) -> Stack {
        Stack { mode, limit, wraps }
    }

    #[test]
    fn only_a_wrapped_last_line_that_leaves_text_needs_fitting() {
        let direct = rows(STANDARD, 2, false);
        assert_eq!(direct.step(1, 4, -1), MEASURE);
        assert_eq!(direct.step(1, 4, 0), COMPOSED);
        assert_eq!(direct.step(1, 4, 3), WRAP);
        assert_eq!(direct.step(2, 4, -1), LAST);
        for stack in [rows(COMPACT, 2, false), rows(STANDARD, 2, true)] {
            assert_eq!(stack.step(2, 4, -1), MEASURE);
            assert_eq!(stack.step(2, 4, 3), FIT);
            assert_eq!(stack.step(2, 4, 4), WRAP);
        }
        assert_eq!(rows(COMPACT, 0, false).step(1, 4, 0), STOP);
        assert_eq!(rows(SINGLE, 1, true).step(1, 4, -1), WHOLE);
        assert_eq!(direct.step(1, 0, -1), STOP);
    }

    #[test]
    fn retries_subtract_the_overflow_and_stop_at_one_point_or_four_corrections() {
        assert_eq!(cut_width(50., 50., 50., 0), 0.);
        assert_eq!(cut_width(50., 50., 85., 0), 50.);
        assert_eq!(cut_width(50., 50., 52., 1), 48.);
        assert_eq!(cut_width(50., 48., 51., 4), 47.);
        assert_eq!(cut_width(50., 47., 51., 5), 0.);
        assert_eq!(cut_width(50., 4., 53., 1), 0.);
        assert_eq!(cut_width(50., 45., 49., 2), 0.);
    }

    #[test]
    fn the_last_natural_line_uses_all_runs_unless_it_wraps_first() {
        let natural = rows(STANDARD, 3, false).placement(3, 3, 17., 2., 1.);
        assert_eq!((natural.ltr, natural.rtl, natural.contains_at), (0., 1., 3));
        assert!(natural.skip_leading);
        let trailing = rows(STANDARD, 3, false).placement(3, 4, 17., 2., 1.);
        assert_eq!((trailing.ltr, trailing.rtl), (1., 0.));
        assert!(!trailing.skip_leading);
        let wrapped = rows(STANDARD, 3, true).placement(3, 3, 17., 2., 1.);
        assert_eq!(wrapped.contains_at, 0);
        assert!(!wrapped.skip_leading);
    }

    #[test]
    fn a_label_uses_the_page_grid_and_matching_cap_heights() {
        let aligned = rows(STANDARD, 0, false).placement(4, 1, 17., 2., 1.);
        assert_eq!((aligned.ltr, aligned.rtl), (0.5, 0.5));
        assert_eq!((aligned.first, aligned.advance, aligned.height), (14., 19., 76.));
        let compact = rows(COMPACT, 0, false).placement(4, 2, 17., 2., 1.);
        assert_eq!(compact.first, 13.);
        assert_eq!((compact.ltr, compact.rtl), (1., 1.));
        assert_eq!(lift(17., 2., 10., 17., 10.), 0.);
        assert_eq!(lift(17., 2., 12., 17., 10.), 1.);
        assert_eq!(lift(17., 1., 8., 17., 10.), -1.);
    }

    fn glyphs(advances: &[f64]) -> Vec<Shaped> {
        advances.iter().map(|&advance| Shaped { advance, ..Default::default() }).collect()
    }

    #[test]
    fn the_mark_drops_spaces_on_both_sides_without_reordering_the_clusters() {
        let mut cs = glyphs(&[6., 2., 8., 2., 6.]);
        cs[1].whitespace = 1;
        cs[3].whitespace = 1;
        assert_eq!(edges(&cs, 8., Cut::End), (1, 5));
        assert_eq!(edges(&cs, 16., Cut::Middle), (1, 4));
        assert_eq!(edges(&cs, 8., Cut::Start), (0, 4));
        assert_eq!(edges(&cs, -1., Cut::Middle), (0, 5));
        assert_eq!(edges(&cs, 100., Cut::Middle), (5, 5));
    }

    #[test]
    fn the_ellipsis_takes_the_adjacent_direction_in_mixed_text() {
        let cs = glyphs(&[5.; 5]);
        assert_eq!(clip(&cs, &[0, 1, 1, 1, 0], 10., 1, true), Clip { head: 1, tail: 4, level: 0 });
        assert_eq!(clip(&cs, &[2, 1, 1, 1, 1], 10., 1, true).level, 2);
        assert_eq!(clip(&cs, &[2, 1, 1, 1, 1], 10., 1, false).level, 1);
        assert_eq!(clip(&cs, &[0, 1, 2, 3, 4], 5., 0, false).level, 1);
        assert_eq!(clip(&cs, &[0, 1, 2, 3, 4], 5., 2, false).level, 3);
    }

    #[test]
    fn a_last_line_is_cut_only_when_its_ink_is_wider_than_its_box() {
        assert_eq!(last_line(80., 80., 80., 10.), FITS);
        assert_eq!(last_line(79.75, 80., 80., 10.), FITS);
        assert_eq!(last_line(80.25, 80., 80., 10.), CLIPPED);
        assert_eq!(last_line(80. + f64::EPSILON * 64., 80., 80., 10.), CLIPPED);
        assert_eq!(last_line(60., 70., 70., 10.), FITS);
        assert_eq!(last_line(0., 0., 0., 10.), FITS);
        assert_eq!(last_line(f64::NAN, 80., 80., 10.), FITS);
        assert_eq!(last_line(80., f64::NAN, 80., 10.), FITS);
    }

    #[test]
    fn a_mark_wider_than_the_room_stands_alone() {
        assert_eq!(last_line(80., 5., 5., 10.), MARK_ONLY);
        assert_eq!(last_line(80., 10., 10., 10.), CLIPPED);
        assert_eq!(last_line(80., 50., 30., 30.), CLIPPED);
        assert_eq!(last_line(80., 50., 30., 30.25), MARK_ONLY);
        assert_eq!(last_line(80., 50., -1., 0.), MARK_ONLY);
        assert_eq!(last_line(40., 50., 5., 10.), FITS);
        assert_eq!(last_line(80., 50., 50., f64::NAN), CLIPPED);
        assert_eq!(last_line(80., 50., 50., 0.), CLIPPED);
    }

    #[test]
    fn zero_width_and_negative_advances_stay_in_logical_order() {
        let cs = glyphs(&[6., 0., -2., 2., 8.]);
        assert_eq!(edges(&cs, 6., Cut::End), (4, 5));
        assert_eq!(edges(&cs, 10., Cut::Start), (0, 1));
        assert_eq!(edges(&cs, 10., Cut::Middle), (0, 5));
        assert_eq!(clip(&[], &[], 10., 1, true), Clip::default());
    }
}
