use super::line_fit::Shaped;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub location: isize,
    pub length: isize,
    pub style: isize,
    pub logical: isize,
    pub x: f64,
    pub advance: f64,
    pub rtl: bool,
    pub token: bool,
    pub color: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caret {
    pub primary: f64,
    pub secondary: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extent {
    pub min: f64,
    pub max: f64,
    pub found: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub location: isize,
    pub length: isize,
    pub min: f64,
    pub max: f64,
    pub rtl: bool,
    pub token: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub location: isize,
    pub found: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub y: f64,
    pub location: isize,
    pub length: isize,
}

fn lower(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn upper(a: f64, b: f64) -> f64 {
    if b >= a { b } else { a }
}

fn holds(index: isize, location: isize, length: isize) -> bool {
    index >= location && index.wrapping_sub(location) < length
}

impl Placed {
    fn end(self) -> isize {
        self.location.wrapping_add(self.length)
    }

    fn right(self) -> f64 {
        self.x + self.advance
    }

    fn leading(self) -> f64 {
        if self.rtl { self.right() } else { self.x }
    }

    fn trailing(self) -> f64 {
        if self.rtl { self.x } else { self.right() }
    }
}

pub fn place(cs: &[Shaped], rtl: bool, levels: &[isize], order: &[usize], start: f64, out: &mut [Placed]) -> Option<usize> {
    let count = cs.len();
    if out.len() != count || !levels.is_empty() && levels.len() != count || order.len() != levels.len() {
        return None;
    }
    let source = |position: usize| if order.is_empty() { Some(if rtl { count - 1 - position } else { position }) } else { order.get(position).copied() };
    let mut x = start;
    for (position, slot) in out.iter_mut().enumerate() {
        let index = source(position)?;
        let c = cs.get(index)?;
        *slot = Placed {
            location: c.location,
            length: c.length,
            style: c.style,
            logical: -1,
            x,
            advance: c.advance,
            rtl: if levels.is_empty() { rtl } else { levels[index] % 2 == 1 },
            token: c.token != 0,
            color: c.color != 0,
        };
        x += c.advance;
    }
    for position in 0..count {
        if !out[position].token {
            out[source(position)?].logical = position as isize;
        }
    }
    let mut kept = 0;
    for index in 0..count {
        let position = out[index].logical;
        out[index].logical = -1;
        if position >= 0 {
            out[kept].logical = position;
            kept += 1;
        }
    }
    Some(kept)
}

pub fn caret(gs: &[Placed], count: usize, location: isize, length: isize, index: isize) -> Caret {
    let at = |i: usize| gs.get(i).filter(|_| i < count).and_then(|g| gs.get(usize::try_from(g.logical).ok()?)).copied();
    let both = |edge| Caret { primary: edge, secondary: edge };
    let (Some(first), Some(last)) = (at(0), count.checked_sub(1).and_then(at)) else {
        return Caret::default();
    };
    if index <= location {
        return both(if first.location == location { first.leading() } else { 0. });
    }
    let end = location.wrapping_add(length);
    if index >= last.end() {
        return both(if index == last.end() || index >= end && last.end() == end { last.trailing() } else { 0. });
    }
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        if at(middle).is_some_and(|g| g.end() <= index) { low = middle + 1 } else { high = middle }
    }
    let Some(glyph) = at(low).filter(|g| g.location <= index) else {
        return Caret::default();
    };
    let before = low.checked_sub(1).and_then(at).filter(|_| glyph.location == index);
    Caret { primary: glyph.leading(), secondary: before.map_or(glyph.leading(), Placed::trailing) }
}

pub fn character(gs: &[Placed], x: f64, fallback: isize) -> isize {
    let visible = || gs.iter().filter(|g| !g.token);
    let Some(hit) = visible().find(|g| x < g.right()).or_else(|| visible().last()) else {
        return fallback;
    };
    if (x >= hit.x + hit.advance / 2.) != hit.rtl { hit.end() } else { hit.location }
}

pub fn glyph(gs: &[Placed], x: f64) -> Hit {
    gs.iter().find(|g| !g.token && x >= g.x && x < g.right()).map_or(Hit::default(), |g| Hit { location: g.location, found: true })
}

pub fn extent(gs: &[Placed], location: isize, length: isize) -> Extent {
    gs.iter().filter(|g| !g.token && holds(g.location, location, length)).fold(Extent::default(), |all, g| {
        if all.found {
            Extent { min: lower(all.min, g.x), max: upper(all.max, g.right()), found: true }
        } else {
            Extent { min: g.x, max: g.right(), found: true }
        }
    })
}

pub fn runs(gs: &[Placed], out: &mut [Run]) -> Option<usize> {
    let mut count = 0usize;
    for g in gs {
        let run = Run { location: g.location, length: g.length, min: g.x, max: g.right(), rtl: g.rtl, token: g.token };
        let joined = count.checked_sub(1).map(|i| out[i]).filter(|last: &Run| {
            let end = last.location.wrapping_add(last.length);
            last.rtl == g.rtl && last.token == g.token && (end == g.location || g.end() == last.location)
        });
        if let Some(last) = joined {
            let location = last.location.min(g.location);
            let end = last.location.wrapping_add(last.length).max(g.end());
            out[count - 1] = Run { location, length: end.wrapping_sub(location), min: lower(last.min, run.min), max: upper(last.max, run.max), ..last };
        } else {
            *out.get_mut(count)? = run;
            count += 1;
        }
    }
    Some(count)
}

pub fn row_at(rows: &[Row], y: f64) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    Some(rows.windows(2).position(|pair| y < (pair[0].y + pair[1].y) / 2.).unwrap_or(last))
}

pub fn row_of(rows: &[Row], index: isize, length: isize) -> Option<usize> {
    if index < 0 || index > length {
        return None;
    }
    rows.iter().position(|row| holds(index, row.location, row.length))
        .or_else(|| rows.iter().rposition(|row| row.location.wrapping_add(row.length) == index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::line_metrics::measure;

    fn cluster(location: isize, length: isize, advance: f64) -> Shaped {
        Shaped { location, length, advance, ..Default::default() }
    }

    fn line(cs: &[Shaped], rtl: bool, levels: &[isize]) -> (Vec<Placed>, usize) {
        let mut order = vec![0; levels.len()];
        let start = measure(cs, rtl, levels, &mut order).unwrap().start;
        let mut out = vec![Placed::default(); cs.len()];
        let count = place(cs, rtl, levels, &order, start, &mut out).unwrap();
        (out, count)
    }

    fn word(advances: &[f64]) -> Vec<Shaped> {
        advances.iter().enumerate().map(|(i, &advance)| cluster(i as isize, 1, advance)).collect()
    }

    fn primary(gs: &[Placed], count: usize, length: isize, index: isize) -> (f64, f64) {
        let c = caret(gs, count, 0, length, index);
        (c.primary, c.secondary)
    }

    #[test]
    fn one_direction_lines_place_clusters_from_their_own_side() {
        let cs = word(&[4., 6., 10.]);
        let (ltr, count) = line(&cs, false, &[]);
        assert_eq!(ltr.iter().map(|g| (g.location, g.x, g.rtl)).collect::<Vec<_>>(), [(0, 0., false), (1, 4., false), (2, 10., false)]);
        assert_eq!((count, ltr[0].logical, ltr[2].logical), (3, 0, 2));
        let (rtl, count) = line(&cs, true, &[]);
        assert_eq!(rtl.iter().map(|g| (g.location, g.x, g.rtl)).collect::<Vec<_>>(), [(2, 0., true), (1, 10., true), (0, 16., true)]);
        assert_eq!((count, rtl[0].logical, rtl[1].logical, rtl[2].logical), (3, 2, 1, 0));
        assert_eq!(primary(&rtl, 3, 3, 0), (20., 20.));
        assert_eq!(primary(&rtl, 3, 3, 1), (16., 16.));
        assert_eq!(primary(&rtl, 3, 3, 3), (0., 0.));
    }

    #[test]
    fn hanging_blanks_of_a_right_to_left_line_start_left_of_zero() {
        let mut cs = word(&[5., 5., 3.]);
        cs[2].whitespace = 1;
        cs[2].blank = 1;
        let (gs, _) = line(&cs, true, &[]);
        assert_eq!(gs.iter().map(|g| g.x).collect::<Vec<_>>(), [-3., 0., 5.]);
    }

    #[test]
    fn a_boundary_between_directions_has_two_carets() {
        let cs = word(&[2., 2., 3., 3., 2.]);
        let (gs, count) = line(&cs, false, &[0, 0, 1, 1, 0]);
        assert_eq!(gs.iter().map(|g| (g.location, g.x)).collect::<Vec<_>>(), [(0, 0.), (1, 2.), (3, 4.), (2, 7.), (4, 10.)]);
        assert_eq!(primary(&gs, count, 5, 2), (10., 4.));
        assert_eq!(primary(&gs, count, 5, 3), (7., 7.));
        assert_eq!(primary(&gs, count, 5, 4), (10., 4.));
        assert_eq!(primary(&gs, count, 5, 5), (12., 12.));
        assert_eq!(primary(&gs, count, 5, 9), (12., 12.));
        assert_eq!(primary(&gs, count, 5, -4), (0., 0.));
    }

    #[test]
    fn a_point_snaps_at_the_middle_of_a_cluster_and_mirrors_for_right_to_left() {
        let cs = word(&[2., 2., 4., 4., 2.]);
        let (gs, _) = line(&cs, false, &[0, 0, 1, 1, 0]);
        assert_eq!(character(&gs, 0.99, -1), 0);
        assert_eq!(character(&gs, 1., -1), 1);
        assert_eq!(character(&gs, 5.99, -1), 4);
        assert_eq!(character(&gs, 6., -1), 3);
        assert_eq!(character(&gs, 9.99, -1), 3);
        assert_eq!(character(&gs, 10., -1), 2);
        assert_eq!(character(&gs, -50., -1), 0);
        assert_eq!(character(&gs, 50., -1), 5);
        assert_eq!(character(&[], 3., 7), 7);
        assert_eq!(glyph(&gs, 4.), Hit { location: 3, found: true });
        assert_eq!(glyph(&gs, 14.), Hit::default());
        assert_eq!(glyph(&gs, -0.1), Hit::default());
    }

    #[test]
    fn tokens_take_room_but_no_carets_hits_or_extents() {
        let mut cs = vec![cluster(0, 1, 4.), cluster(1, 1, 4.), cluster(0, 1, 6.), cluster(7, 1, 4.)];
        cs[2].token = 1;
        let (gs, count) = line(&cs, false, &[]);
        assert_eq!((count, gs[0].logical, gs[1].logical, gs[2].logical, gs[3].logical), (3, 0, 1, 3, -1));
        assert_eq!(character(&gs, 10., -1), 7);
        assert_eq!(glyph(&gs, 10.), Hit::default());
        assert_eq!(extent(&gs, 0, 8), Extent { min: 0., max: 18., found: true });
        assert_eq!(extent(&gs, 0, 1), Extent { min: 0., max: 4., found: true });
        assert_eq!(extent(&gs, 2, 5), Extent::default());
        assert_eq!(primary(&gs, count, 8, 1), (4., 4.));
        assert_eq!(primary(&gs, count, 8, 2), (0., 0.));
        assert_eq!(primary(&gs, count, 8, 4), (0., 0.));
        assert_eq!(primary(&gs, count, 8, 7), (14., 8.));
        assert_eq!(primary(&gs, count, 8, 8), (18., 18.));
        let mut all = word(&[3., 3.]);
        all.iter_mut().for_each(|c| c.token = 1);
        let (gs, count) = line(&all, false, &[]);
        assert_eq!((count, caret(&gs, count, 0, 2, 1), character(&gs, 1., 9)), (0, Caret::default(), 9));
    }

    #[test]
    fn a_line_cut_at_its_start_has_no_caret_before_the_kept_text() {
        let mut cs = vec![cluster(0, 1, 6.), cluster(5, 1, 4.), cluster(6, 1, 4.)];
        cs[0].token = 1;
        let (gs, count) = line(&cs, false, &[]);
        assert_eq!(primary(&gs, count, 7, 0), (0., 0.));
        assert_eq!(primary(&gs, count, 7, 5), (6., 6.));
        assert_eq!(primary(&gs, count, 7, 7), (14., 14.));
        let end = vec![cluster(0, 1, 4.), cluster(1, 1, 4.)];
        let (gs, count) = line(&end, false, &[]);
        assert_eq!(primary(&gs, count, 7, 2), (8., 8.));
        assert_eq!(primary(&gs, count, 7, 5), (0., 0.));
        assert_eq!(primary(&gs, count, 7, 7), (0., 0.));
    }

    #[test]
    fn surrogate_pairs_and_marks_of_no_width_keep_their_whole_range() {
        let cs = [cluster(0, 2, 10.), cluster(2, 3, 0.), cluster(5, 1, 4.)];
        let (gs, count) = line(&cs, false, &[]);
        assert_eq!(primary(&gs, count, 6, 1), (0., 0.));
        assert_eq!(primary(&gs, count, 6, 2), (10., 10.));
        assert_eq!(primary(&gs, count, 6, 4), (10., 10.));
        assert_eq!(primary(&gs, count, 6, 5), (10., 10.));
        assert_eq!(character(&gs, 4.99, -1), 0);
        assert_eq!(character(&gs, 5., -1), 2);
        assert_eq!(character(&gs, 10., -1), 5);
        assert_eq!(glyph(&gs, 10.), Hit { location: 5, found: true });
        assert_eq!(extent(&gs, 2, 3), Extent { min: 10., max: 10., found: true });
    }

    #[test]
    fn runs_join_neighbours_of_one_direction_read_either_way() {
        let cs = word(&[2., 2., 3., 3., 2.]);
        let (gs, _) = line(&cs, false, &[0, 0, 1, 1, 0]);
        let mut out = [Run::default(); 5];
        assert_eq!(runs(&gs, &mut out), Some(3));
        assert_eq!(out[0], Run { location: 0, length: 2, min: 0., max: 4., rtl: false, token: false });
        assert_eq!(out[1], Run { location: 2, length: 2, min: 4., max: 10., rtl: true, token: false });
        assert_eq!(out[2], Run { location: 4, length: 1, min: 10., max: 12., rtl: false, token: false });
        let mut cut = vec![cluster(0, 1, 4.), cluster(0, 1, 6.), cluster(1, 1, 4.)];
        cut[1].token = 1;
        let (gs, _) = line(&cut, false, &[]);
        assert_eq!(runs(&gs, &mut out), Some(3));
        assert!(out[1].token && !out[2].token);
        assert_eq!(runs(&gs, &mut out[..2]), None);
        assert_eq!(runs(&[], &mut []), Some(0));
    }

    #[test]
    fn moved_lines_answer_in_their_own_offsets() {
        let cs = [cluster(40, 1, 4.), cluster(41, 1, 6.)];
        let (gs, count) = line(&cs, false, &[]);
        let c = caret(&gs, count, 40, 2, 41);
        assert_eq!((c.primary, c.secondary), (4., 4.));
        assert_eq!(caret(&gs, count, 40, 2, 40), Caret::default());
        assert_eq!(character(&gs, 9., -1), 42);
        assert_eq!(extent(&gs, 41, 1), Extent { min: 4., max: 10., found: true });
    }

    #[test]
    fn wrong_sizes_place_nothing() {
        let cs = word(&[1., 1.]);
        let mut out = [Placed::default(); 2];
        assert_eq!(place(&cs, false, &[], &[], 0., &mut out[..1]), None);
        assert_eq!(place(&cs, false, &[0, 1], &[0], 0., &mut out), None);
        assert_eq!(place(&cs, false, &[0, 1], &[0, 5], 0., &mut out), None);
        assert_eq!(place(&[], false, &[], &[], 0., &mut []), Some(0));
        assert_eq!(caret(&out, 9, 0, 2, 1), Caret::default());
    }

    #[test]
    fn a_point_halfway_between_two_rows_belongs_to_the_lower_one() {
        let rows = [Row { y: 0., location: 0, length: 4 }, Row { y: 20., location: 4, length: 0 }, Row { y: 40., location: 4, length: 3 }];
        assert_eq!(row_at(&rows, 9.99), Some(0));
        assert_eq!(row_at(&rows, 10.), Some(1));
        assert_eq!(row_at(&rows, -5.), Some(0));
        assert_eq!(row_at(&rows, 500.), Some(2));
        assert_eq!(row_at(&[], 0.), None);
        assert_eq!(row_of(&rows, 3, 7), Some(0));
        assert_eq!(row_of(&rows, 4, 7), Some(2));
        assert_eq!(row_of(&rows, 7, 7), Some(2));
        assert_eq!(row_of(&rows[..2], 4, 7), Some(1));
        assert_eq!(row_of(&rows, 8, 7), None);
        assert_eq!(row_of(&rows, -1, 7), None);
        assert_eq!(row_of(&rows[..1], 6, 7), None);
    }
}
