use super::line_fit::{Cluster, Shaped};
use loom_runtime::layout::text::visual_order;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    pub width: f64,
    pub trailing: f64,
    pub start: f64,
    pub contains_rtl: bool,
    pub starts_rtl: bool,
}

pub fn settle(cs: &[Shaped], rtl: bool, levels: &mut [isize]) -> bool {
    if levels.len() != cs.len() {
        return false;
    }
    let base = isize::from(rtl);
    let mut trailing = true;
    let mut mixed = false;
    for (cluster, level) in cs.iter().zip(levels).rev() {
        trailing = cluster.tab() || trailing && cluster.whitespace();
        if trailing {
            *level = base;
        }
        mixed |= *level != base;
    }
    mixed
}

pub fn measure(cs: &[Shaped], rtl: bool, levels: &[isize], order: &mut [usize]) -> Option<Metrics> {
    if order.len() != levels.len() || !levels.is_empty() && levels.len() != cs.len() {
        return None;
    }
    let mut trailing = 0.;
    let mut hanging = 0.;
    let mut tab = false;
    for c in cs.iter().rev() {
        if !c.whitespace() {
            if c.advance == 0. {
                continue;
            }
            break;
        }
        trailing += c.advance;
        tab |= c.tab();
        if !tab {
            hanging += c.advance;
        }
    }
    let start = if rtl { -hanging } else { 0. };
    let (width, contains_rtl, starts_rtl) = if levels.is_empty() {
        let width = if rtl {
            cs.iter().rev().fold(start, |x, c| x + c.advance) - start
        } else {
            cs.iter().fold(0., |x, c| x + c.advance)
        };
        (width, rtl && !cs.is_empty(), rtl && !cs.is_empty())
    } else {
        visual_order(levels, order);
        let width = order.iter().fold(start, |x, &i| x + cs[i].advance) - start;
        (width, levels.iter().any(|n| n % 2 == 1), levels[order[0]] % 2 == 1)
    };
    Some(Metrics { width, trailing, start, contains_rtl, starts_rtl })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::line_fit::resolve_tabs;

    fn glyph(advance: f64) -> Shaped {
        Shaped { advance, ..Default::default() }
    }

    fn blank(advance: f64) -> Shaped {
        Shaped { whitespace: 1, ..glyph(advance) }
    }

    fn tab() -> Shaped {
        Shaped { tab: 1, ..blank(0.) }
    }

    #[test]
    fn trailing_spaces_hang_only_as_far_as_the_last_tab() {
        let cs = [glyph(15.), blank(2.), tab(), blank(4.), glyph(0.), blank(3.)];
        let rtl = measure(&cs, true, &[], &mut []).unwrap();
        assert_eq!((rtl.width, rtl.trailing, rtl.start), (24., 9., -7.));
        assert!(rtl.contains_rtl && rtl.starts_rtl);
        let ltr = measure(&cs, false, &[], &mut []).unwrap();
        assert_eq!((ltr.width, ltr.trailing, ltr.start), (24., 9., 0.));
        assert!(!ltr.contains_rtl && !ltr.starts_rtl);
    }

    #[test]
    fn tab_stops_anchor_short_rtl_words_and_advance_long_ones() {
        let mut cs = [glyph(10.), tab(), glyph(10.), tab(), glyph(30.)];
        let mut ltr = cs;
        resolve_tabs(&mut ltr, false);
        assert_eq!((ltr[1].advance, ltr[3].advance), (18., 18.));
        resolve_tabs(&mut cs, true);
        assert_eq!((cs[1].advance, cs[3].advance), (8., 28.));
        assert_eq!(measure(&cs, true, &[], &mut []).unwrap().width, 86.);
        let mut beyond = [glyph(350.), tab()];
        resolve_tabs(&mut beyond, true);
        assert_eq!(beyond[1].advance, 0.);
    }

    #[test]
    fn bidi_levels_settle_before_tabs_and_at_the_end_of_each_line() {
        let cs = [glyph(1.), blank(1.), tab(), glyph(1.), blank(1.)];
        let mut levels = [1, 1, 1, 2, 1];
        assert!(settle(&cs, false, &mut levels));
        assert_eq!(levels, [1, 0, 0, 2, 0]);
        assert!(!settle(&cs, true, &mut [1, 2, 2, 1, 2]));
        assert!(!settle(&cs, true, &mut [1, 2]));
    }

    #[test]
    fn mixed_runs_follow_the_same_order_as_runtime_text_rows() {
        let cs = [glyph(3.); 6];
        let mut order = [0; 6];
        let line = measure(&cs, false, &[0, 1, 2, 2, 1, 0], &mut order).unwrap();
        assert_eq!(order, [0, 4, 2, 3, 1, 5]);
        assert!(line.contains_rtl && !line.starts_rtl);
        let line = measure(&cs, false, &[1, 2, 2, 1, 0, 0], &mut order).unwrap();
        assert_eq!(order, [3, 1, 2, 0, 4, 5]);
        assert!(line.contains_rtl && line.starts_rtl);
        assert_eq!(line.width, 18.);
    }

    #[test]
    fn order_preserves_the_parity_of_missing_embedding_levels() {
        let mut order = [0; 5];
        visual_order(&[0isize, 3, 3, 3, 0], &mut order);
        assert_eq!(order, [0, 3, 2, 1, 4]);
        visual_order(&[0isize, 4, 4, 4, 0], &mut order);
        assert_eq!(order, [0, 1, 2, 3, 4]);
        visual_order(&[0, isize::MAX, isize::MAX, isize::MAX, 0], &mut order);
        assert_eq!(order, [0, 3, 2, 1, 4]);
    }

    #[test]
    fn no_direction_buffer_is_needed_for_plain_or_empty_text() {
        assert_eq!(measure(&[], true, &[], &mut []).unwrap(), Metrics::default());
        let cs = [glyph(7.), glyph(3.)];
        assert_eq!(measure(&cs, false, &[], &mut []).unwrap().width, 10.);
        assert!(measure(&cs, false, &[1], &mut [0]).is_none());
        assert!(measure(&cs, true, &[1, 0], &mut []).is_none());
    }
}
