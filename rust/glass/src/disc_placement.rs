use crate::{swift_max, swift_min};
use std::sync::OnceLock;

pub const CELL_LIMIT: usize = 20_000;
pub const OBSTACLE_LIMIT: usize = 64;
pub const WORK_LIMIT: usize = 2_000_000;
pub const TERM_LIMIT: usize = 16;

const SLACK: f64 = 1e-9;
const SMALLEST: f64 = 1e-280;
const BOUND_SLACK: f64 = 1e-7;
const GAP_SLACK: f64 = 1e-6;
const MAX_TILES: usize = 289;
const MAX_TILE_ROWS: usize = 18;
const TILE_WORDS: usize = 5;
const GRID_TILE_ROWS: usize = 12;
const GRID_TILE_COLS: usize = 16;
const MAX_GRID_TILES: usize = GRID_TILE_ROWS * GRID_TILE_COLS;
const BOUND_COORD_LIMIT: f64 = 1e12;
const TILE_UNIT_MIN: f64 = 1e-12;
const TILE_UNIT_MAX: f64 = 1e12;
const SEED_SAMPLES: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Term {
    Size,
    Distance(f64, f64),
    Room(f64),
    Gap {
        spacing: f64,
        overlap: f64,
        cap: f64,
    },
    Balance(f64, f64),
    Align(f64),
    Noise(i64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weighted {
    pub term: Term,
    pub weight: f64,
    pub times: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ease {
    pub base: f64,
    pub more: f64,
    pub range: f64,
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

#[derive(Clone, Copy, Debug)]
struct Circle {
    x: f64,
    y: f64,
    radius: f64,
    size: f64,
}

pub fn within_work_limit(cells: usize, rects: usize, discs: usize, terms: usize) -> bool {
    cells.saturating_mul(rects.saturating_add(discs.saturating_mul(2 + terms))) <= WORK_LIMIT
}

pub fn grid(width: f64, height: f64, step: f64, margin: f64) -> Option<(Vec<f64>, Vec<f64>)> {
    if !(step > 0.0
        && step.is_finite()
        && margin.is_finite()
        && width.is_finite()
        && height.is_finite())
    {
        return None;
    }
    let columns = ((width - 2.0 * margin) / step).floor() + 1.0;
    let rows = ((height - 2.0 * margin) / step).floor() + 1.0;
    if !(columns >= 1.0 && rows >= 1.0) {
        return Some((Vec::new(), Vec::new()));
    }
    if !(columns * rows <= CELL_LIMIT as f64
        && margin + step > margin
        && height - margin + step > height - margin
        && width - margin + step > width - margin)
    {
        return None;
    }
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let mut rows_left = rows as i64 + 1;
    let mut y = margin;
    while y <= height - margin {
        rows_left -= 1;
        if rows_left < 0 {
            return None;
        }
        let mut x = margin;
        while x <= width - margin {
            if xs.len() >= CELL_LIMIT {
                return None;
            }
            xs.push(x);
            ys.push(y);
            x += step;
        }
        y += step;
    }
    Some((xs, ys))
}

pub fn noise(seed: i64) -> f64 {
    let mut state = (seed as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((state ^ (state >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

#[inline(always)]
fn axis_hypot(dx: f64, dy: f64) -> f64 {
    if dx == 0.0 {
        dy.abs()
    } else if dy == 0.0 {
        dx.abs()
    } else {
        dx.hypot(dy)
    }
}

#[inline(always)]
fn full_mask(len: usize) -> u64 {
    if len >= 64 {
        u64::MAX
    } else {
        (1u64 << len) - 1
    }
}

#[inline(always)]
fn is_farther(square: f64, limit: f64) -> bool {
    square > SMALLEST && square > limit * limit * (1.0 + SLACK)
}

#[inline(always)]
fn is_nearer(dx: f64, dy: f64, limit: f64) -> bool {
    let square = dx * dx + dy * dy;
    if limit.is_nan() || limit <= 0.0 || is_farther(square, limit) {
        return false;
    }
    if square > SMALLEST && square < limit * limit * (1.0 - SLACK) {
        return true;
    }
    axis_hypot(dx, dy) < limit
}

#[inline(always)]
fn is_nearer_precomputed(dx: f64, dy: f64, limit: f64, hi_sq: f64, lo_sq: f64) -> bool {
    let square = dx * dx + dy * dy;
    if square > SMALLEST {
        if square > hi_sq {
            return false;
        }
        if square < lo_sq {
            return true;
        }
    }
    axis_hypot(dx, dy) < limit
}

#[inline(always)]
fn offset(x: f64, y: f64, edge: &Edge) -> (f64, f64) {
    (
        swift_min(swift_max(x, edge.left), edge.right) - x,
        swift_min(swift_max(y, edge.top), edge.bottom) - y,
    )
}

fn max_align_window(sorted: &[(f64, u32)], w: f64) -> usize {
    if sorted.is_empty() {
        return 0;
    }
    let diameter = 2.0 * w;
    if !diameter.is_finite() {
        return sorted.len();
    }
    let span = diameter * (1.0 + SLACK) + SLACK;
    if !span.is_finite() {
        return sorted.len();
    }
    let mut best = 0usize;
    let mut right = 0usize;
    for (left, &(lo, _)) in sorted.iter().enumerate() {
        while right < sorted.len() && sorted[right].0 - lo <= span {
            right += 1;
        }
        best = best.max(right - left);
    }
    best
}

fn largest_gain(t: &Weighted, size: f64, place: &Placement) -> f64 {
    let largest = match t.term {
        Term::Distance(..) | Term::Balance(..) => {
            return if t.weight.is_sign_negative() == t.times.is_sign_negative() {
                f64::INFINITY
            } else {
                0.0
            };
        }
        Term::Align(w) => {
            if t.weight.is_sign_negative() != t.times.is_sign_negative() {
                return 0.0;
            }
            if !(place.is_regular && t.weight.is_finite() && t.times.is_finite()) {
                return f64::INFINITY;
            }
            if !(w > 0.0) {
                return 0.0;
            }
            (max_align_window(&place.by_x, w) + max_align_window(&place.by_y, w)) as f64
        }
        Term::Noise(_) => 1.0,
        Term::Size => size,
        Term::Room(cap) => cap,
        Term::Gap { overlap, cap, .. } => {
            if overlap >= 0.0 {
                cap
            } else {
                f64::INFINITY
            }
        }
    };
    if largest.is_nan()
        || largest < 0.0
        || t.weight.is_sign_negative() != t.times.is_sign_negative()
    {
        return f64::INFINITY;
    }
    t.weight * largest * t.times
}

struct Spot {
    x: f64,
    y: f64,
    scale: f64,
    index: usize,
    edge_room: f64,
    obstacle_room: f64,
}

#[derive(Default)]
struct AlignCache {
    w: f64,
    y: f64,
    y_mask: u64,
    valid: bool,
}

fn band_mask(list: &[(f64, u32)], at: f64, w: f64) -> u64 {
    let reach = w + (w + at.abs()) * 1e-12 + 1e-12;
    let from = list.partition_point(|&(v, _)| v < at - reach);
    let rest = &list[from..];
    let len = rest.partition_point(|&(v, _)| v <= at + reach);
    let mut mask = 0u64;
    for &(_, i) in &rest[..len] {
        mask |= 1u64 << i;
    }
    mask
}

#[allow(clippy::too_many_arguments)]
fn gap_feature(
    x: f64,
    y: f64,
    sc: f64,
    spacing: f64,
    overlap: f64,
    cap: f64,
    place: &Placement,
    tile_disc_mask: u64,
    weight: f64,
    times: f64,
    score: f64,
    gain: f64,
    floor: f64,
) -> Option<f64> {
    let k = weight * times;
    let min_gap = if place.is_regular
        && k.is_finite()
        && k > 0.0
        && overlap.is_finite()
        && overlap >= 0.0
        && cap.is_finite()
        && gain.is_finite()
        && floor.is_finite()
        && floor > -f64::MAX
        && score.is_finite()
    {
        let slack = (score.abs() + gain.abs() + floor.abs() + 1.0) * GAP_SLACK;
        let min_gval = (floor - score - gain - slack) / k;
        if cap >= 0.0 && min_gval > cap {
            return None;
        }
        if min_gval > 0.0 {
            min_gval
        } else if min_gval < 0.0 && overlap > 0.0 {
            (min_gval / overlap) * (1.0 + GAP_SLACK)
        } else {
            f64::NEG_INFINITY
        }
    } else {
        f64::NEG_INFINITY
    };
    let circles = &place.circles[..];
    if min_gap > f64::NEG_INFINITY && tile_disc_mask != 0 {
        let mut mask = tile_disc_mask;
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let disc = &circles[i];
            let (dx, dy) = (disc.x - x, disc.y - y);
            let around = spacing * (disc.radius + sc);
            let reject_r = min_gap + around;
            let sq = dx * dx + dy * dy;
            if reject_r > 0.0 {
                if sq > SMALLEST && sq < reject_r * reject_r * (1.0 - SLACK) {
                    return None;
                }
                if is_farther(sq, reject_r) {
                    continue;
                }
            }
            if axis_hypot(dx, dy) - around < min_gap {
                return None;
            }
        }
    }
    let lanes = &place.circle_lanes;
    let mut gap = if cap > 0.0 { cap } else { f64::MAX };
    let mut at = 0;
    while at < circles.len() {
        let end = (at + LANES).min(circles.len());
        if end - at == LANES {
            let far = (at..end).fold(true, |far, i| {
                let (dx, dy) = (lanes.a[i] - x, lanes.b[i] - y);
                let around = spacing * (lanes.c[i] + sc);
                let reach = gap + around + (gap.abs() + around.abs()) * SLACK;
                far & (reach > 0.0 && is_farther(dx * dx + dy * dy, reach))
            });
            if far {
                at = end;
                continue;
            }
        }
        for disc in &circles[at..end] {
            let (dx, dy) = (disc.x - x, disc.y - y);
            let around = spacing * (disc.radius + sc);
            let sq = dx * dx + dy * dy;
            let reach = gap + around + (gap.abs() + around.abs()) * SLACK;
            if reach > 0.0 && is_farther(sq, reach) {
                continue;
            }
            if min_gap > f64::NEG_INFINITY {
                let reject_r = min_gap + around;
                if reject_r > 0.0 && sq > SMALLEST && sq < reject_r * reject_r * (1.0 - SLACK) {
                    return None;
                }
            }
            gap = swift_min(gap, axis_hypot(dx, dy) - around);
            if gap < min_gap {
                return None;
            }
        }
        at = end;
    }
    Some(if gap < 0.0 {
        gap * overlap
    } else {
        swift_min(gap, cap)
    })
}

fn balance_feature(x: f64, y: f64, sc: f64, bx: f64, by: f64, terms: &[[f64; 3]]) -> f64 {
    let mut sum = [x * sc * sc, y * sc * sc, sc * sc];
    for term in terms {
        sum[0] += term[0];
        sum[1] += term[1];
        sum[2] += term[2];
    }
    (sum[0] / sum[2] - bx).hypot(sum[1] / sum[2] - by)
}

fn align_feature(x: f64, y: f64, w: f64, place: &Placement, cache: &mut AlignCache) -> f64 {
    let circles = &place.circles[..];
    if place.is_regular && !(w > 0.0) {
        return 0.0;
    }
    let mut aligned = 0.0;
    let mut add = |disc: &Circle| {
        let (dx, dy) = ((disc.x - x).abs(), (disc.y - y).abs());
        if dy < w {
            aligned += 1.0 - dy / w;
        }
        if dx < w {
            aligned += 1.0 - dx / w;
        }
    };
    if place.is_regular
        && circles.len() <= OBSTACLE_LIMIT
        && w.is_finite()
        && w > 0.0
        && w < 1e9
        && x.abs() < 1e9
        && y.abs() < 1e9
    {
        let y_mask = if cache.valid && cache.w == w && cache.y == y {
            cache.y_mask
        } else {
            let mask = band_mask(&place.by_y, y, w);
            cache.w = w;
            cache.y = y;
            cache.y_mask = mask;
            cache.valid = true;
            mask
        };
        let mut mask = band_mask(&place.by_x, x, w) | y_mask;
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            add(&circles[i]);
        }
    } else {
        circles.iter().for_each(add);
    }
    aligned
}

#[derive(Clone, Copy)]
struct GapBound {
    k: f64,
    spacing: f64,
    overlap: f64,
    cap: f64,
}

#[derive(Clone, Copy, Default)]
struct TileSummary {
    edge_max_obs: f64,
    edge_min_near_sq: f64,
    edge_mask: u64,
    disc_overlap_mask: u64,
    witness_count: u8,
    witnesses: [(f64, f64); 3],
}

struct GridIndex {
    t_rows: usize,
    t_cols: usize,
    tiles: [TileSummary; MAX_GRID_TILES],
}

#[derive(Clone, Copy)]
struct CellTileContext {
    edge_mask: u64,
    disc_mask: u64,
    align_ub: f64,
    bal_ub: f64,
    after_gap_align_ub: f64,
    after_gap_bal_ub: f64,
}

fn band_align_upper(sorted: &[(f64, u32)], lo: f64, hi: f64, w: f64) -> f64 {
    let reach = w + (w + lo.abs().max(hi.abs())) * 1e-12 + 1e-12;
    let from = sorted.partition_point(|&(v, _)| v < lo - reach);
    let rest = &sorted[from..];
    let len = rest.partition_point(|&(v, _)| v <= hi + reach);
    let mut sum = 0.0;
    for &(v, _) in &rest[..len] {
        let dist = (v - hi).max(lo - v).max(0.0);
        if dist < w {
            sum += 1.0 - dist / w;
        }
    }
    sum
}

struct TightBound {
    active: bool,
    size_coeff: f64,
    fixed_gain: f64,
    fixed_without_gap: f64,
    base_fixed: f64,
    gap_gain: f64,
    gap_index: usize,
    gap: Option<GapBound>,
    room_count: usize,
    rooms: [(f64, f64); TERM_LIMIT],
    dist_count: usize,
    dists: [(f64, f64, f64); TERM_LIMIT],
    align_count: usize,
    aligns: [(f64, f64, f64, f64); TERM_LIMIT],
    balance_count: usize,
    balances: [(f64, f64, f64); TERM_LIMIT],
    bal_w0: f64,
    bal_cx0: f64,
    bal_cy0: f64,
    bal_eps: f64,
    after_gap_base: f64,
    after_gap_dists: u32,
    after_gap_bals: u32,
    after_gap_aligns: u32,
}

impl TightBound {
    fn new(
        place: &Placement,
        terms: &[Weighted],
        term_gains: &[f64],
        limit: f64,
        minimum: f64,
        room_units: [f64; 3],
        ease: Ease,
        is_bounded: bool,
    ) -> Self {
        let mut bound = Self {
            active: false,
            size_coeff: 0.0,
            fixed_gain: 0.0,
            fixed_without_gap: 0.0,
            base_fixed: 0.0,
            gap_gain: 0.0,
            gap_index: usize::MAX,
            gap: None,
            room_count: 0,
            rooms: [(0.0, 0.0); TERM_LIMIT],
            dist_count: 0,
            dists: [(0.0, 0.0, 0.0); TERM_LIMIT],
            align_count: 0,
            aligns: [(0.0, 0.0, 0.0, 0.0); TERM_LIMIT],
            balance_count: 0,
            balances: [(0.0, 0.0, 0.0); TERM_LIMIT],
            bal_w0: 0.0,
            bal_cx0: 0.0,
            bal_cy0: 0.0,
            bal_eps: 0.0,
            after_gap_base: 0.0,
            after_gap_dists: 0,
            after_gap_bals: 0,
            after_gap_aligns: 0,
        };
        let [edge_unit, rect_unit, disc_unit] = room_units;
        let largest = ease.base + ease.more;
        let Some((left, right, top, bottom)) = place.bounds else {
            return bound;
        };
        if !(is_bounded
            && limit.is_finite()
            && limit > 0.0
            && minimum.is_finite()
            && ease.base.is_finite()
            && ease.more.is_finite()
            && ease.range.is_finite()
            && largest.is_finite()
            && largest > 0.0
            && edge_unit.is_finite()
            && edge_unit > 0.0
            && rect_unit.is_finite()
            && rect_unit > 0.0
            && disc_unit.is_finite()
            && disc_unit > 0.0)
        {
            return bound;
        }
        let align_coords_ok = left.abs() < 1e9
            && right.abs() < 1e9
            && top.abs() < 1e9
            && bottom.abs() < 1e9;
        let mut bal_ok = false;
        if terms.iter().any(|t| matches!(t.term, Term::Balance(..))) {
            let mut bx0 = 0.0;
            let mut by0 = 0.0;
            let mut w0 = 0.0;
            let mut abs_sum = 0.0;
            for c in &place.circles {
                let w = c.radius * c.radius;
                bx0 += c.x * w;
                by0 += c.y * w;
                w0 += w;
                abs_sum += (c.x.abs() + c.y.abs()) * w;
            }
            let max_sc = limit * largest;
            if bx0.is_finite()
                && by0.is_finite()
                && w0.is_finite()
                && w0 >= 0.0
                && abs_sum.is_finite()
                && (max_sc * max_sc).is_finite()
            {
                if w0 == 0.0 {
                    bound.bal_w0 = 0.0;
                    bound.bal_cx0 = 0.0;
                    bound.bal_cy0 = 0.0;
                    bound.bal_eps = 0.0;
                    bal_ok = true;
                } else {
                    let cx0 = bx0 / w0;
                    let cy0 = by0 / w0;
                    let eps = (abs_sum / w0 + 1.0) * 1e-10;
                    if cx0.is_finite() && cy0.is_finite() && eps.is_finite() {
                        bound.bal_w0 = w0;
                        bound.bal_cx0 = cx0;
                        bound.bal_cy0 = cy0;
                        bound.bal_eps = eps;
                        bal_ok = true;
                    }
                }
            }
        }
        let mut dist_term_idx = [0usize; TERM_LIMIT];
        let mut bal_term_idx = [0usize; TERM_LIMIT];
        let mut align_term_idx = [0usize; TERM_LIMIT];
        let mut tracked_align_mask = 0u32;
        for (term_idx, (t, &tg)) in terms.iter().zip(term_gains).enumerate() {
            if !(t.weight.is_finite() && t.times.is_finite()) {
                return bound;
            }
            let k = t.weight * t.times;
            if !k.is_finite() {
                return bound;
            }
            match t.term {
                Term::Size => {
                    if k > 0.0 {
                        bound.size_coeff += k;
                    }
                }
                Term::Room(cap) => {
                    if k > 0.0 && cap.is_finite() && cap >= 0.0 {
                        bound.rooms[bound.room_count] = (cap, k);
                        bound.room_count += 1;
                    } else if tg.is_finite() {
                        bound.fixed_gain += tg;
                        bound.fixed_without_gap += tg;
                        bound.base_fixed += tg;
                    } else {
                        return bound;
                    }
                }
                Term::Distance(px, py) => {
                    if k < 0.0
                        && px.is_finite()
                        && py.is_finite()
                        && px.abs() < BOUND_COORD_LIMIT
                        && py.abs() < BOUND_COORD_LIMIT
                    {
                        dist_term_idx[bound.dist_count] = term_idx;
                        bound.dists[bound.dist_count] = (px, py, k);
                        bound.dist_count += 1;
                    } else if tg.is_finite() {
                        bound.fixed_gain += tg;
                        bound.fixed_without_gap += tg;
                        bound.base_fixed += tg;
                    } else {
                        return bound;
                    }
                }
                Term::Balance(bx, by) => {
                    if k < 0.0
                        && bal_ok
                        && bx.is_finite()
                        && by.is_finite()
                        && bx.abs() < BOUND_COORD_LIMIT
                        && by.abs() < BOUND_COORD_LIMIT
                    {
                        bal_term_idx[bound.balance_count] = term_idx;
                        bound.balances[bound.balance_count] = (bx, by, k);
                        bound.balance_count += 1;
                    } else if tg.is_finite() {
                        bound.fixed_gain += tg;
                        bound.fixed_without_gap += tg;
                        bound.base_fixed += tg;
                    } else {
                        return bound;
                    }
                }
                Term::Align(w) => {
                    if !tg.is_finite() {
                        return bound;
                    }
                    bound.fixed_gain += tg;
                    bound.fixed_without_gap += tg;
                    if k > 0.0 && w.is_finite() && w > 0.0 && w < 1e9 && align_coords_ok {
                        let max_x = max_align_window(&place.by_x, w) as f64;
                        let max_y = max_align_window(&place.by_y, w) as f64;
                        align_term_idx[bound.align_count] = term_idx;
                        bound.aligns[bound.align_count] = (w, k, max_x, max_y);
                        bound.align_count += 1;
                        tracked_align_mask |= 1u32 << term_idx;
                    } else {
                        bound.base_fixed += tg;
                    }
                }
                Term::Gap {
                    spacing,
                    overlap,
                    cap,
                } => {
                    if !tg.is_finite() {
                        return bound;
                    }
                    bound.fixed_gain += tg;
                    if bound.gap.is_none()
                        && !place.circles.is_empty()
                        && k > 0.0
                        && spacing.is_finite()
                        && spacing > 0.0
                        && overlap.is_finite()
                        && overlap >= 0.0
                        && cap.is_finite()
                        && cap >= 0.0
                    {
                        bound.gap = Some(GapBound {
                            k,
                            spacing,
                            overlap,
                            cap,
                        });
                        bound.gap_gain = tg;
                        bound.gap_index = term_idx;
                    } else {
                        bound.fixed_without_gap += tg;
                        bound.base_fixed += tg;
                    }
                }
                _ => {
                    if tg.is_finite() {
                        bound.fixed_gain += tg;
                        bound.fixed_without_gap += tg;
                        bound.base_fixed += tg;
                    } else {
                        return bound;
                    }
                }
            }
        }
        if bound.gap_index < terms.len() {
            for (term_idx, &tg) in term_gains.iter().enumerate().skip(bound.gap_index + 1) {
                if (tracked_align_mask & (1u32 << term_idx)) == 0 {
                    bound.after_gap_base += tg;
                }
            }
            for (i, &tidx) in dist_term_idx[..bound.dist_count].iter().enumerate() {
                if tidx > bound.gap_index {
                    bound.after_gap_dists |= 1u32 << i;
                }
            }
            for (i, &tidx) in bal_term_idx[..bound.balance_count].iter().enumerate() {
                if tidx > bound.gap_index {
                    bound.after_gap_bals |= 1u32 << i;
                }
            }
            for (i, &tidx) in align_term_idx[..bound.align_count].iter().enumerate() {
                if tidx > bound.gap_index {
                    bound.after_gap_aligns |= 1u32 << i;
                }
            }
        }
        bound.active = bound.size_coeff.is_finite()
            && bound.fixed_gain.is_finite()
            && bound.fixed_without_gap.is_finite()
            && bound.base_fixed.is_finite()
            && bound.after_gap_base.is_finite();
        bound
    }

    #[inline(always)]
    fn dist_for(&self, x: f64, y: f64) -> (f64, f64) {
        let mut total = 0.0;
        let mut after_gap = 0.0;
        for (i, &(px, py, k)) in self.dists[..self.dist_count].iter().enumerate() {
            let (dx, dy) = (x - px, y - py);
            let contrib = k * (dx * dx + dy * dy).sqrt();
            total += contrib;
            if (self.after_gap_dists & (1u32 << i)) != 0 {
                after_gap += contrib;
            }
        }
        (total, after_gap)
    }

    #[inline(always)]
    fn tile_dist_upper(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
        let mut total = 0.0;
        for &(px, py, k) in &self.dists[..self.dist_count] {
            let nx = (px - x1).max(x0 - px).max(0.0);
            let ny = (py - y1).max(y0 - py).max(0.0);
            total += k * (nx * nx + ny * ny).sqrt();
        }
        total
    }

    #[inline(always)]
    fn tile_balance_upper(
        &self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        sc_min: f64,
        sc_max: f64,
    ) -> (f64, f64) {
        if self.balance_count == 0 {
            return (0.0, 0.0);
        }
        let (mx0, mx1, my0, my1) = if self.bal_w0 == 0.0 {
            (x0, x1, y0, y1)
        } else {
            let s_lo = sc_min * sc_min;
            let s_hi = sc_max * sc_max;
            let u_lo = s_lo / (self.bal_w0 + s_lo);
            let u_hi = s_hi / (self.bal_w0 + s_hi);
            let cx0 = self.bal_cx0;
            let cy0 = self.bal_cy0;
            let xa = cx0 + u_lo * (x0 - cx0);
            let xb = cx0 + u_hi * (x0 - cx0);
            let xc = cx0 + u_lo * (x1 - cx0);
            let xd = cx0 + u_hi * (x1 - cx0);
            let ya = cy0 + u_lo * (y0 - cy0);
            let yb = cy0 + u_hi * (y0 - cy0);
            let yc = cy0 + u_lo * (y1 - cy0);
            let yd = cy0 + u_hi * (y1 - cy0);
            (
                xa.min(xb) - self.bal_eps,
                xc.max(xd) + self.bal_eps,
                ya.min(yb) - self.bal_eps,
                yc.max(yd) + self.bal_eps,
            )
        };
        let mut total = 0.0;
        let mut after_gap = 0.0;
        for (i, &(bx, by, k)) in self.balances[..self.balance_count].iter().enumerate() {
            let nx = (bx - mx1).max(mx0 - bx).max(0.0);
            let ny = (by - my1).max(my0 - by).max(0.0);
            let d = (nx * nx + ny * ny).sqrt() * (1.0 - BOUND_SLACK);
            let contrib = k * d;
            total += contrib;
            if (self.after_gap_bals & (1u32 << i)) != 0 {
                after_gap += contrib;
            }
        }
        (total, after_gap)
    }

    #[inline(always)]
    fn room_upper(&self, edge_room: f64) -> f64 {
        let mut total = 0.0;
        for &(cap, k) in &self.rooms[..self.room_count] {
            total += k * swift_min(edge_room, cap);
        }
        total
    }

    #[inline(always)]
    fn room_exact(&self, edge_room: f64, obstacle_room: f64) -> f64 {
        let room = swift_min(edge_room, obstacle_room);
        let mut total = 0.0;
        for &(cap, k) in &self.rooms[..self.room_count] {
            total += k * swift_min(room, cap);
        }
        total
    }

    #[inline(always)]
    fn eval_size_plus_gap(&self, sc: f64, min_d_sr: f64) -> f64 {
        let Some(g) = self.gap else {
            return self.size_coeff * sc;
        };
        if !min_d_sr.is_finite() {
            return self.size_coeff * sc + g.k * g.cap;
        }
        let u = min_d_sr - g.spacing * sc;
        let gv = if u < 0.0 {
            u * g.overlap
        } else {
            swift_min(u, g.cap)
        };
        self.size_coeff * sc + g.k * gv
    }

    #[inline(always)]
    fn max_size_plus_gap(&self, min_d_sr: f64, sc_min: f64, sc_max: f64) -> f64 {
        let Some(g) = self.gap else {
            return self.size_coeff * sc_max;
        };
        if !min_d_sr.is_finite() {
            return self.size_coeff * sc_max + g.k * g.cap;
        }
        let mut best = self
            .eval_size_plus_gap(sc_min, min_d_sr)
            .max(self.eval_size_plus_gap(sc_max, min_d_sr));
        let s0 = (min_d_sr - g.cap) / g.spacing;
        if s0 > sc_min && s0 < sc_max {
            best = best.max(self.eval_size_plus_gap(s0, min_d_sr));
        }
        let s1 = min_d_sr / g.spacing;
        if s1 > sc_min && s1 < sc_max {
            best = best.max(self.eval_size_plus_gap(s1, min_d_sr));
        }
        best
    }
}

#[derive(Default)]
struct Lanes {
    a: Vec<f64>,
    b: Vec<f64>,
    c: Vec<f64>,
    d: Vec<f64>,
}

const LANES: usize = 8;

struct Tiles {
    origin: (f64, f64),
    size: f64,
    pad: f64,
    columns: usize,
    rows: usize,
    unit: f64,
    limit: f64,
    edge_masks: [u64; MAX_TILES],
    disc_masks: [u64; MAX_TILES],
    edge_ready: [u64; TILE_WORDS],
    disc_ready: [u64; TILE_WORDS],
}

impl Tiles {
    const SIDE: f64 = 16.0;

    fn new(place: &Placement, unit: f64, limit: f64) -> Option<Self> {
        let (left, right, top, bottom) = place.bounds?;
        if !(unit >= TILE_UNIT_MIN
            && unit <= TILE_UNIT_MAX
            && place.edges.len() <= OBSTACLE_LIMIT
            && place.circles.len() <= OBSTACLE_LIMIT)
        {
            return None;
        }
        let size = ((right - left).max(bottom - top) / Self::SIDE).max(1e-6);
        let columns = ((right - left) / size) as usize + 1;
        let rows = ((bottom - top) / size) as usize + 1;
        if columns * rows > MAX_TILES {
            return None;
        }
        let pad = (size + left.abs().max(top.abs())) * 1e-9;
        Some(Self {
            origin: (left, top),
            size,
            pad,
            columns,
            rows,
            unit,
            limit,
            edge_masks: [0; MAX_TILES],
            disc_masks: [0; MAX_TILES],
            edge_ready: [0; TILE_WORDS],
            disc_ready: [0; TILE_WORDS],
        })
    }

    #[inline(always)]
    fn col_of(&self, x: f64) -> usize {
        (((x - self.origin.0) / self.size) as usize).min(self.columns - 1)
    }

    #[inline(always)]
    fn row_of(&self, y: f64) -> usize {
        (((y - self.origin.1) / self.size) as usize).min(self.rows - 1)
    }

    #[inline(always)]
    fn at(&self, x: f64, y: f64) -> usize {
        self.row_of(y) * self.columns + self.col_of(x)
    }

    #[inline(always)]
    fn edges(&mut self, tile: usize, place: &Placement) -> u64 {
        let word = tile >> 6;
        let bit = 1u64 << (tile & 63);
        if self.edge_ready[word] & bit == 0 {
            self.compute_edges(tile, place);
            self.edge_ready[word] |= bit;
        }
        self.edge_masks[tile]
    }

    #[inline(never)]
    fn compute_edges(&mut self, tile: usize, place: &Placement) {
        if place.edges.is_empty() {
            self.edge_masks[tile] = 0;
            return;
        }
        let col = tile % self.columns;
        let row = tile / self.columns;
        let x0 = self.origin.0 + col as f64 * self.size - self.pad;
        let y0 = self.origin.1 + row as f64 * self.size - self.pad;
        let x1 = x0 + self.size + 2.0 * self.pad;
        let y1 = y0 + self.size + 2.0 * self.pad;
        let mut near_sq = [0.0f64; OBSTACLE_LIMIT];
        let mut nearest_far_sq = f64::INFINITY;
        for (i, e) in place.edges.iter().enumerate() {
            let nx = (e.left - x1).max(x0 - e.right).max(0.0);
            let ny = (e.top - y1).max(y0 - e.bottom).max(0.0);
            near_sq[i] = nx * nx + ny * ny;
            let fx = (e.left - x0).max(x1 - e.right).max(0.0);
            let fy = (e.top - y0).max(y1 - e.bottom).max(0.0);
            nearest_far_sq = nearest_far_sq.min(fx * fx + fy * fy);
        }
        let allowed = nearest_far_sq * (1.0 + 4.0 * SLACK) + SLACK;
        let mut mask = 0u64;
        if allowed.is_finite() {
            for (i, &near) in near_sq[..place.edges.len()].iter().enumerate() {
                if near <= allowed {
                    mask |= 1u64 << i;
                }
            }
        } else {
            mask = full_mask(place.edges.len());
        }
        self.edge_masks[tile] = mask;
    }

    #[inline(always)]
    fn discs(&mut self, tile: usize, place: &Placement) -> u64 {
        let word = tile >> 6;
        let bit = 1u64 << (tile & 63);
        if self.disc_ready[word] & bit == 0 {
            self.compute_discs(tile, place);
            self.disc_ready[word] |= bit;
        }
        self.disc_masks[tile]
    }

    #[inline(never)]
    fn compute_discs(&mut self, tile: usize, place: &Placement) {
        if place.circles.is_empty() {
            self.disc_masks[tile] = 0;
            return;
        }
        let col = tile % self.columns;
        let row = tile / self.columns;
        let x0 = self.origin.0 + col as f64 * self.size - self.pad;
        let y0 = self.origin.1 + row as f64 * self.size - self.pad;
        let x1 = x0 + self.size + 2.0 * self.pad;
        let y1 = y0 + self.size + 2.0 * self.pad;
        let mut near_sc = [0.0f64; OBSTACLE_LIMIT];
        let mut lowest_far = if self.limit.is_finite() {
            self.limit
        } else {
            f64::INFINITY
        };
        for (i, c) in place.circles.iter().enumerate() {
            let nx = (c.x - x1).max(x0 - c.x).max(0.0);
            let ny = (c.y - y1).max(y0 - c.y).max(0.0);
            let near = (nx * nx + ny * ny).sqrt();
            let fx = (c.x - x0).abs().max((c.x - x1).abs());
            let fy = (c.y - y0).abs().max((c.y - y1).abs());
            let far = (fx * fx + fy * fy).sqrt();
            lowest_far = lowest_far.min(far / self.unit - c.radius);
            near_sc[i] = near / self.unit - c.radius;
        }
        let allowed = lowest_far + (lowest_far.abs() + 1.0) * (4.0 * SLACK);
        let mut mask = 0u64;
        if allowed.is_finite() {
            for (i, &near) in near_sc[..place.circles.len()].iter().enumerate() {
                if near <= allowed {
                    mask |= 1u64 << i;
                }
            }
        } else {
            mask = full_mask(place.circles.len());
        }
        self.disc_masks[tile] = mask;
    }
}

pub struct Placement<'a> {
    width: f64,
    height: f64,
    xs: &'a [f64],
    ys: &'a [f64],
    edges: Vec<Edge>,
    circles: Vec<Circle>,
    edge_lanes: Lanes,
    circle_lanes: Lanes,
    is_regular: bool,
    ys_sorted: bool,
    grid_cols: usize,
    grid_rows: usize,
    grid_index: OnceLock<Box<GridIndex>>,
    bounds: Option<(f64, f64, f64, f64)>,
    cells: usize,
    by_x: Vec<(f64, u32)>,
    by_y: Vec<(f64, u32)>,
}

impl<'a> Placement<'a> {
    pub fn new(
        width: f64,
        height: f64,
        xs: &'a [f64],
        ys: &'a [f64],
        rects: &[f64],
        discs: &[f64],
    ) -> Self {
        let edges: Vec<Edge> = rects
            .as_chunks::<4>()
            .0
            .iter()
            .map(|r| Edge {
                left: r[0],
                top: r[1],
                right: r[0] + r[2],
                bottom: r[1] + r[3],
            })
            .collect();
        let circles: Vec<Circle> = discs
            .as_chunks::<3>()
            .0
            .iter()
            .map(|d| Circle {
                x: d[0],
                y: d[1],
                radius: d[2],
                size: d[2].abs(),
            })
            .collect();
        let edge_lanes = Lanes {
            a: edges.iter().map(|e| e.left).collect(),
            b: edges.iter().map(|e| e.top).collect(),
            c: edges.iter().map(|e| e.right).collect(),
            d: edges.iter().map(|e| e.bottom).collect(),
        };
        let circle_lanes = Lanes {
            a: circles.iter().map(|c| c.x).collect(),
            b: circles.iter().map(|c| c.y).collect(),
            c: circles.iter().map(|c| c.radius).collect(),
            d: circles.iter().map(|c| c.size).collect(),
        };
        let mut xs_finite = true;
        let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
        for &v in xs {
            if !v.is_finite() {
                xs_finite = false;
                break;
            }
            if v < left {
                left = v;
            }
            if v > right {
                right = v;
            }
        }
        let mut ys_finite = true;
        let mut ys_sorted = xs.len() == ys.len();
        let (mut top, mut bottom) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut prev_y = f64::NEG_INFINITY;
        for &v in ys {
            if !v.is_finite() {
                ys_finite = false;
                ys_sorted = false;
                break;
            }
            if v < prev_y {
                ys_sorted = false;
            }
            prev_y = v;
            if v < top {
                top = v;
            }
            if v > bottom {
                bottom = v;
            }
        }
        let mut edges_regular = true;
        let mut edges_bounded = true;
        for e in &edges {
            if !([e.left, e.top, e.right, e.bottom]
                .iter()
                .all(|v| v.is_finite())
                && e.left <= e.right
                && e.top <= e.bottom)
            {
                edges_regular = false;
                edges_bounded = false;
                break;
            }
            if !(e.left.abs() < BOUND_COORD_LIMIT
                && e.top.abs() < BOUND_COORD_LIMIT
                && e.right.abs() < BOUND_COORD_LIMIT
                && e.bottom.abs() < BOUND_COORD_LIMIT)
            {
                edges_bounded = false;
            }
        }
        let mut circles_regular = true;
        let mut circles_bounded = true;
        for c in &circles {
            if ![c.x, c.y, c.radius, c.size].iter().all(|v| v.is_finite()) {
                circles_regular = false;
                circles_bounded = false;
                break;
            }
            if !(c.x.abs() < BOUND_COORD_LIMIT
                && c.y.abs() < BOUND_COORD_LIMIT
                && c.size < BOUND_COORD_LIMIT)
            {
                circles_bounded = false;
            }
        }
        let is_regular = width.is_finite()
            && height.is_finite()
            && xs_finite
            && ys_finite
            && edges_regular
            && circles_regular;
        ys_sorted &= is_regular;
        let (grid_cols, grid_rows) = if ys_sorted && xs.len() >= 4 {
            let cols = ys.partition_point(|&y| y == ys[0]);
            if cols >= 2 && xs.len() % cols == 0 {
                let rows = xs.len() / cols;
                if rows >= 2 {
                    let x_row = &xs[..cols];
                    let mut ok = x_row.windows(2).all(|w| w[0] <= w[1]);
                    if ok {
                        let mut prev_y = ys[0];
                        for r in 1..rows {
                            let base = r * cols;
                            let y = ys[base];
                            if !(y > prev_y) {
                                ok = false;
                                break;
                            }
                            prev_y = y;
                            if xs[base..base + cols] != *x_row
                                || !ys[base..base + cols].iter().all(|&v| v == y)
                            {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok { (cols, rows) } else { (0, 0) }
                } else {
                    (0, 0)
                }
            } else {
                (0, 0)
            }
        } else {
            (0, 0)
        };
        let bounds = if is_regular
            && !xs.is_empty()
            && !ys.is_empty()
            && edges_bounded
            && circles_bounded
            && left.abs() < BOUND_COORD_LIMIT
            && right.abs() < BOUND_COORD_LIMIT
            && top.abs() < BOUND_COORD_LIMIT
            && bottom.abs() < BOUND_COORD_LIMIT
        {
            Some((left, right, top, bottom))
        } else {
            None
        };
        let sorted = |value: fn(&Circle) -> f64| {
            let mut list: Vec<(f64, u32)> = circles
                .iter()
                .enumerate()
                .map(|(i, c)| (value(c), i as u32))
                .collect();
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            list
        };
        let (by_x, by_y) = if is_regular {
            (sorted(|c| c.x), sorted(|c| c.y))
        } else {
            (Vec::new(), Vec::new())
        };
        Self {
            width,
            height,
            xs,
            ys,
            edges,
            circles,
            edge_lanes,
            circle_lanes,
            is_regular,
            ys_sorted,
            grid_cols,
            grid_rows,
            grid_index: OnceLock::new(),
            bounds,
            cells: xs.len(),
            by_x,
            by_y,
        }
    }

    fn get_or_build_grid_index(&self) -> &GridIndex {
        self.grid_index
            .get_or_init(|| {
                let cols = self.grid_cols;
                let rows = self.grid_rows;
                let t_rows = rows.min(GRID_TILE_ROWS);
                let t_cols = cols.min(GRID_TILE_COLS);
                let edge_count = self.edges.len();
                let circle_count = self.circles.len();
                let el = &self.edge_lanes;
                let cl = &self.circle_lanes;
                let mut max_r = 0.0f64;
                let mut circle_ov_sq = [0.0f64; OBSTACLE_LIMIT];
                for (i, c) in self.circles.iter().enumerate() {
                    if c.radius > max_r {
                        max_r = c.radius;
                    }
                    circle_ov_sq[i] = if c.radius > 0.0 {
                        c.radius * c.radius * (1.0 + 4.0 * SLACK) + SLACK
                    } else {
                        -1.0
                    };
                }
                let mid_r = max_r * 0.5;
                let big_r = max_r * 0.78;
                let mut mid_idx = [0usize; OBSTACLE_LIMIT];
                let mut mid_len = 0usize;
                let mut big_idx = [0usize; OBSTACLE_LIMIT];
                let mut big_len = 0usize;
                for (i, c) in self.circles.iter().enumerate() {
                    if c.radius >= mid_r {
                        mid_idx[mid_len] = i;
                        mid_len += 1;
                    }
                    if c.radius >= big_r {
                        big_idx[big_len] = i;
                        big_len += 1;
                    }
                }
                let mut col_x0 = [0.0f64; GRID_TILE_COLS];
                let mut col_x1 = [0.0f64; GRID_TILE_COLS];
                for tc in 0..t_cols {
                    let c0 = (tc * cols) / t_cols;
                    let c1 = ((tc + 1) * cols) / t_cols;
                    if c0 < c1 {
                        col_x0[tc] = self.xs[c0];
                        col_x1[tc] = self.xs[c1 - 1];
                    }
                }
                let mut edge_ny_sq = [0.0f64; OBSTACLE_LIMIT];
                let mut edge_fy_sq = [0.0f64; OBSTACLE_LIMIT];
                let mut edge_near_sq = [0.0f64; OBSTACLE_LIMIT];
                let mut circle_ny_sq = [0.0f64; OBSTACLE_LIMIT];
                let mut circle_fy_sq = [0.0f64; OBSTACLE_LIMIT];
                let mut circle_fsq = [0.0f64; OBSTACLE_LIMIT];
                let mut index = Box::new(GridIndex {
                    t_rows,
                    t_cols,
                    tiles: [TileSummary::default(); MAX_GRID_TILES],
                });
                for tr in 0..t_rows {
                    let r0 = (tr * rows) / t_rows;
                    let r1 = ((tr + 1) * rows) / t_rows;
                    if r0 >= r1 {
                        continue;
                    }
                    let y0 = self.ys[r0 * cols];
                    let y1 = self.ys[(r1 - 1) * cols];
                    let mid_y = 0.5 * (y0 + y1);
                    let half_h = 0.5 * (y1 - y0);
                    for i in 0..edge_count {
                        let ny = (el.b[i] - y1).max(y0 - el.d[i]).max(0.0);
                        edge_ny_sq[i] = ny * ny;
                        let fy = (el.b[i] - y0).max(y1 - el.d[i]).max(0.0);
                        edge_fy_sq[i] = fy * fy;
                    }
                    for i in 0..circle_count {
                        let ny = (cl.b[i] - y1).max(y0 - cl.b[i]).max(0.0);
                        circle_ny_sq[i] = ny * ny;
                        let fy = (cl.b[i] - mid_y).abs() + half_h;
                        circle_fy_sq[i] = fy * fy;
                    }
                    for tc in 0..t_cols {
                        let x0 = col_x0[tc];
                        let x1 = col_x1[tc];
                        let mid_x = 0.5 * (x0 + x1);
                        let half_w = 0.5 * (x1 - x0);
                        let (edge_max_obs, edge_min_near_sq, edge_mask) = if edge_count == 0 {
                            (f64::MAX, f64::INFINITY, 0u64)
                        } else {
                            let mut nf_sq = f64::INFINITY;
                            let mut mn_sq = f64::INFINITY;
                            for i in 0..edge_count {
                                let nx = (el.a[i] - x1).max(x0 - el.c[i]).max(0.0);
                                let nsq = nx * nx + edge_ny_sq[i];
                                edge_near_sq[i] = nsq;
                                mn_sq = mn_sq.min(nsq);
                                let fx = (el.a[i] - x0).max(x1 - el.c[i]).max(0.0);
                                nf_sq = nf_sq.min(fx * fx + edge_fy_sq[i]);
                            }
                            let allowed = nf_sq * (1.0 + 4.0 * SLACK) + SLACK;
                            let mut mask = 0u64;
                            if allowed.is_finite() {
                                for (i, &nsq) in edge_near_sq[..edge_count].iter().enumerate() {
                                    mask |= u64::from(nsq <= allowed) << i;
                                }
                            } else {
                                mask = full_mask(edge_count);
                            }
                            (nf_sq.sqrt(), mn_sq, mask)
                        };
                        let mut disc_overlap_mask = 0u64;
                        let mut w0_key = u64::MAX;
                        for i in 0..circle_count {
                            let nx = (cl.a[i] - x1).max(x0 - cl.a[i]).max(0.0);
                            let nsq = nx * nx + circle_ny_sq[i];
                            disc_overlap_mask |= u64::from(nsq <= circle_ov_sq[i]) << i;
                            let fx = (cl.a[i] - mid_x).abs() + half_w;
                            let fsq = fx * fx + circle_fy_sq[i];
                            circle_fsq[i] = fsq;
                            let key = (fsq.to_bits() & !63u64) | (i as u64);
                            w0_key = w0_key.min(key);
                        }
                        let mut w1_key = u64::MAX;
                        for &i in &mid_idx[..mid_len] {
                            let key = (circle_fsq[i].to_bits() & !63u64) | (i as u64);
                            w1_key = w1_key.min(key);
                        }
                        let mut w2_key = u64::MAX;
                        for &i in &big_idx[..big_len] {
                            let key = (circle_fsq[i].to_bits() & !63u64) | (i as u64);
                            w2_key = w2_key.min(key);
                        }
                        let mut witnesses = [(0.0f64, 0.0f64); 3];
                        let mut witness_count = 0u8;
                        let w0_idx = if w0_key != u64::MAX {
                            let idx = (w0_key & 63) as usize;
                            witnesses[0] = (circle_fsq[idx].sqrt(), cl.c[idx]);
                            witness_count = 1;
                            idx
                        } else {
                            usize::MAX
                        };
                        let w1_idx = if w1_key != u64::MAX {
                            let idx = (w1_key & 63) as usize;
                            if idx != w0_idx {
                                witnesses[witness_count as usize] =
                                    (circle_fsq[idx].sqrt(), cl.c[idx]);
                                witness_count += 1;
                            }
                            idx
                        } else {
                            usize::MAX
                        };
                        if w2_key != u64::MAX {
                            let idx = (w2_key & 63) as usize;
                            if idx != w0_idx && idx != w1_idx {
                                witnesses[witness_count as usize] =
                                    (circle_fsq[idx].sqrt(), cl.c[idx]);
                                witness_count += 1;
                            }
                        }
                        index.tiles[tr * t_cols + tc] = TileSummary {
                            edge_max_obs,
                            edge_min_near_sq,
                            edge_mask,
                            disc_overlap_mask,
                            witness_count,
                            witnesses,
                        };
                    }
                }
                index
            })
            .as_ref()
    }

    fn is_within_limits(&self, terms: usize) -> bool {
        self.edges.len() <= OBSTACLE_LIMIT
            && self.circles.len() <= OBSTACLE_LIMIT
            && terms <= TERM_LIMIT
            && within_work_limit(self.cells, self.edges.len(), self.circles.len(), terms)
    }

    #[inline(always)]
    fn is_clear_of_obstacles(
        &self,
        x: f64,
        y: f64,
        check_edges: bool,
        clearance: f64,
        clear_hi: f64,
        clear_lo: f64,
    ) -> bool {
        if check_edges {
            let lanes = &self.edge_lanes;
            let mut at = 0;
            while at < self.edges.len() {
                let end = (at + LANES).min(self.edges.len());
                if end - at == LANES {
                    let mut all_far = true;
                    let mut any_near = false;
                    for i in at..end {
                        let dx = swift_min(swift_max(x, lanes.a[i]), lanes.c[i]) - x;
                        let dy = swift_min(swift_max(y, lanes.b[i]), lanes.d[i]) - y;
                        let sq = dx * dx + dy * dy;
                        all_far &= sq > SMALLEST && sq > clear_hi;
                        any_near |= sq > SMALLEST && sq < clear_lo;
                    }
                    if any_near {
                        return false;
                    }
                    if all_far {
                        at = end;
                        continue;
                    }
                }
                for edge in &self.edges[at..end] {
                    let (ex, ey) = offset(x, y, edge);
                    if is_nearer_precomputed(ex, ey, clearance, clear_hi, clear_lo) {
                        return false;
                    }
                }
                at = end;
            }
        }
        let lanes = &self.circle_lanes;
        let mut at = 0;
        while at < self.circles.len() {
            let end = (at + LANES).min(self.circles.len());
            if end - at == LANES {
                let mut all_far = true;
                let mut any_near = false;
                for i in at..end {
                    let r = lanes.c[i];
                    let dx = lanes.a[i] - x;
                    let dy = lanes.b[i] - y;
                    let sq = dx * dx + dy * dy;
                    let rr = r * r;
                    let ok = !(r > 0.0) || (sq > SMALLEST && sq > rr * (1.0 + SLACK));
                    all_far &= ok;
                    any_near |= r > 0.0 && sq > SMALLEST && sq < rr * (1.0 - SLACK);
                }
                if any_near {
                    return false;
                }
                if all_far {
                    at = end;
                    continue;
                }
            }
            for disc in &self.circles[at..end] {
                if is_nearer(disc.x - x, disc.y - y, disc.radius) {
                    return false;
                }
            }
            at = end;
        }
        true
    }

    pub fn nearest(
        &self,
        tx: f64,
        ty: f64,
        reach: Option<f64>,
        inset: f64,
        clearance: f64,
    ) -> Option<(f64, f64)> {
        if !self.is_within_limits(0) {
            return None;
        }
        let inner_width = self.width - 2.0 * inset;
        let inner_height = self.height - 2.0 * inset;
        if !(inner_width >= 0.0 && inner_height >= 0.0) {
            return None;
        }
        if let Some(limit) = reach
            && !(limit >= 0.0)
        {
            return None;
        }
        let max_x = inset + inner_width;
        let max_y = inset + inner_height;
        let check_edges = clearance > 0.0;
        let clear_sq = clearance * clearance;
        let clear_hi = clear_sq * (1.0 + SLACK);
        let clear_lo = clear_sq * (1.0 - SLACK);
        if self.grid_cols > 0 && tx.is_finite() && ty.is_finite() && inset.is_finite() {
            let cols = self.grid_cols;
            let rows = self.grid_rows;
            let x_row = &self.xs[..cols];
            let c_lo = if x_row[0] >= inset {
                0
            } else {
                x_row.partition_point(|&x| x < inset)
            };
            let c_hi = if x_row[cols - 1] < max_x {
                cols
            } else {
                c_lo + x_row[c_lo..].partition_point(|&x| x < max_x)
            };
            if c_lo >= c_hi {
                return None;
            }
            let r_lo = if self.ys[0] >= inset {
                0
            } else {
                let mut lo = 0usize;
                let mut hi = rows;
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    if self.ys[mid * cols] < inset {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                lo
            };
            let r_hi = if self.ys[(rows - 1) * cols] < max_y {
                rows
            } else {
                let mut lo = r_lo;
                let mut hi = rows;
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    if self.ys[mid * cols] < max_y {
                        lo = mid + 1;
                    } else {
                        hi = mid;
                    }
                }
                lo
            };
            if r_lo >= r_hi {
                return None;
            }
            let c_mid = c_lo + x_row[c_lo..c_hi].partition_point(|&x| x < tx);
            let mut r_mid = r_lo;
            let mut r_end = r_hi;
            while r_mid < r_end {
                let mid = r_mid + (r_end - r_mid) / 2;
                if self.ys[mid * cols] < ty {
                    r_mid = mid + 1;
                } else {
                    r_end = mid;
                }
            }
            let mut r_left = r_mid;
            let mut r_right = r_mid;
            let mut best: Option<(usize, f64, f64)> = None;
            let mut distance = f64::MAX;
            let mut bound = match reach {
                Some(r) if r < distance => r,
                _ => distance,
            };
            let mut bound_sq = bound * bound * (1.0 + SLACK);
            while r_left > r_lo || r_right < r_hi {
                let use_r_right = if r_right >= r_hi {
                    false
                } else if r_left == r_lo {
                    true
                } else {
                    (self.ys[r_right * cols] - ty).abs()
                        <= (ty - self.ys[(r_left - 1) * cols]).abs()
                };
                let r = if use_r_right {
                    let y = self.ys[r_right * cols];
                    let dy = y - ty;
                    if dy * dy > SMALLEST && dy * dy > bound_sq {
                        r_right = r_hi;
                        continue;
                    }
                    let cur = r_right;
                    r_right += 1;
                    cur
                } else {
                    let y = self.ys[(r_left - 1) * cols];
                    let dy = y - ty;
                    if dy * dy > SMALLEST && dy * dy > bound_sq {
                        r_left = r_lo;
                        continue;
                    }
                    r_left -= 1;
                    r_left
                };
                let row_base = r * cols;
                let y = self.ys[row_base];
                let dy = y - ty;
                let dy_sq = dy * dy;
                let mut c_left = c_mid;
                let mut c_right = c_mid;
                while c_left > c_lo || c_right < c_hi {
                    let use_c_right = if c_right >= c_hi {
                        false
                    } else if c_left == c_lo {
                        true
                    } else {
                        (x_row[c_right] - tx).abs() <= (tx - x_row[c_left - 1]).abs()
                    };
                    let c = if use_c_right {
                        let dx = x_row[c_right] - tx;
                        let sq = dx * dx + dy_sq;
                        if sq > SMALLEST && sq > bound_sq {
                            c_right = c_hi;
                            continue;
                        }
                        let cur = c_right;
                        c_right += 1;
                        cur
                    } else {
                        let dx = x_row[c_left - 1] - tx;
                        let sq = dx * dx + dy_sq;
                        if sq > SMALLEST && sq > bound_sq {
                            c_left = c_lo;
                            continue;
                        }
                        c_left -= 1;
                        c_left
                    };
                    let idx = row_base + c;
                    let x = self.xs[idx];
                    let dx = x - tx;
                    let d = axis_hypot(dx, dy);
                    let better = d < distance
                        || (d == distance && best.is_some_and(|(bi, _, _)| idx < bi));
                    if !(better && reach.is_none_or(|limit| d <= limit)) {
                        continue;
                    }
                    let clear = if let Some(gi) = self.grid_index.get().map(|b| b.as_ref()) {
                        let tr = ((r + 1) * gi.t_rows - 1) / rows;
                        let tc = ((c + 1) * gi.t_cols - 1) / cols;
                        let summary = &gi.tiles[tr * gi.t_cols + tc];
                        let edges_clear = if !check_edges
                            || (summary.edge_min_near_sq > SMALLEST
                                && summary.edge_min_near_sq > clear_hi)
                        {
                            true
                        } else {
                            let mut ok = true;
                            for edge in &self.edges {
                                let (ex, ey) = offset(x, y, edge);
                                if is_nearer_precomputed(ex, ey, clearance, clear_hi, clear_lo) {
                                    ok = false;
                                    break;
                                }
                            }
                            ok
                        };
                        if !edges_clear {
                            false
                        } else {
                            let mut mask = summary.disc_overlap_mask;
                            let mut ok = true;
                            while mask != 0 {
                                let i = mask.trailing_zeros() as usize;
                                mask &= mask - 1;
                                let disc = &self.circles[i];
                                if is_nearer(disc.x - x, disc.y - y, disc.radius) {
                                    ok = false;
                                    break;
                                }
                            }
                            ok
                        }
                    } else {
                        self.is_clear_of_obstacles(x, y, check_edges, clearance, clear_hi, clear_lo)
                    };
                    if !clear {
                        continue;
                    }
                    best = Some((idx, x, y));
                    distance = d;
                    bound = match reach {
                        Some(r) if r < distance => r,
                        _ => distance,
                    };
                    bound_sq = bound * bound * (1.0 + SLACK);
                }
            }
            return best.map(|(_, x, y)| (x, y));
        }
        if self.ys_sorted && tx.is_finite() && ty.is_finite() && inset.is_finite() {
            let n = self.ys.len();
            if n == 0 {
                return None;
            }
            let mid = self.ys.partition_point(|&y| y < ty);
            let mut left = mid;
            let mut right = mid;
            let mut best: Option<(usize, f64, f64)> = None;
            let mut distance = f64::MAX;
            let mut bound = match reach {
                Some(r) if r < distance => r,
                _ => distance,
            };
            let mut bound_sq = bound * bound * (1.0 + SLACK);
            while left > 0 || right < n {
                let use_right = if right >= n {
                    false
                } else if left == 0 {
                    true
                } else {
                    (self.ys[right] - ty).abs() <= (ty - self.ys[left - 1]).abs()
                };
                let (start, end, y) = if use_right {
                    let y = self.ys[right];
                    let dy = y - ty;
                    if dy * dy > SMALLEST && dy * dy > bound_sq {
                        right = n;
                        continue;
                    }
                    let start = right;
                    let mut end = right + 1;
                    while end < n && self.ys[end] == y {
                        end += 1;
                    }
                    right = end;
                    (start, end, y)
                } else {
                    let y = self.ys[left - 1];
                    let dy = y - ty;
                    if dy * dy > SMALLEST && dy * dy > bound_sq {
                        left = 0;
                        continue;
                    }
                    let end = left;
                    let mut start = left - 1;
                    while start > 0 && self.ys[start - 1] == y {
                        start -= 1;
                    }
                    left = start;
                    (start, end, y)
                };
                if !(y >= inset && y < max_y) {
                    continue;
                }
                let dy = y - ty;
                let dy_sq = dy * dy;
                for (i, &x) in self.xs[start..end].iter().enumerate() {
                    if !(x >= inset && x < max_x) {
                        continue;
                    }
                    let dx = x - tx;
                    let sq = dx * dx + dy_sq;
                    if sq > SMALLEST && sq > bound_sq {
                        continue;
                    }
                    let idx = start + i;
                    let d = axis_hypot(dx, dy);
                    let better = d < distance
                        || (d == distance && best.is_some_and(|(bi, _, _)| idx < bi));
                    if !(better && reach.is_none_or(|limit| d <= limit)) {
                        continue;
                    }
                    if !self.is_clear_of_obstacles(x, y, check_edges, clearance, clear_hi, clear_lo)
                    {
                        continue;
                    }
                    best = Some((idx, x, y));
                    distance = d;
                    bound = match reach {
                        Some(r) if r < distance => r,
                        _ => distance,
                    };
                    bound_sq = bound * bound * (1.0 + SLACK);
                }
            }
            return best.map(|(_, x, y)| (x, y));
        }
        let mut best = None;
        let mut distance = f64::MAX;
        let mut bound = match reach {
            Some(r) if r < distance => r,
            _ => distance,
        };
        let mut bound_sq = bound * bound * (1.0 + SLACK);
        for (&x, &y) in self.xs.iter().zip(self.ys) {
            if !(x >= inset && x < max_x && y >= inset && y < max_y) {
                continue;
            }
            let (dx, dy) = (x - tx, y - ty);
            let sq = dx * dx + dy * dy;
            if sq > SMALLEST && sq > bound_sq {
                continue;
            }
            let d = axis_hypot(dx, dy);
            if !(d < distance && reach.is_none_or(|limit| d <= limit)) {
                continue;
            }
            if !self.is_clear_of_obstacles(x, y, check_edges, clearance, clear_hi, clear_lo) {
                continue;
            }
            best = Some((x, y));
            distance = d;
            bound = match reach {
                Some(r) if r < distance => r,
                _ => distance,
            };
            bound_sq = bound * bound * (1.0 + SLACK);
        }
        best
    }

    fn obstacle_room_mask_min(&self, x: f64, y: f64, mut mask: u64, min_obs: f64) -> Option<f64> {
        let mut room = f64::MAX;
        let has_min = min_obs > 0.0;
        let min_lo_sq = if has_min {
            min_obs * min_obs * (1.0 - SLACK)
        } else {
            0.0
        };
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let (dx, dy) = offset(x, y, &self.edges[i]);
            let sq = dx * dx + dy * dy;
            if sq == 0.0 {
                return if has_min { None } else { Some(0.0) };
            }
            if has_min && sq > SMALLEST && sq < min_lo_sq {
                return None;
            }
            if !is_farther(sq, room) {
                room = swift_min(room, axis_hypot(dx, dy));
                if has_min && room < min_obs {
                    return None;
                }
            }
        }
        Some(room)
    }

    #[allow(clippy::too_many_arguments)]
    fn scale_mask(
        &self,
        x: f64,
        y: f64,
        mut sc: f64,
        unit: f64,
        mut mask: u64,
        is_bounded: bool,
        largest: f64,
        min_sc: f64,
        gap_spacing: f64,
    ) -> Option<(f64, f64)> {
        let fast_reject = is_bounded && unit > 0.0 && largest > 0.0 && min_sc > 0.0;
        let min_pre_safe = if fast_reject {
            (min_sc / largest) * (1.0 - SLACK)
        } else {
            0.0
        };
        let mut min_d_sr = f64::INFINITY;
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let disc = &self.circles[i];
            let (dx, dy) = (disc.x - x, disc.y - y);
            let sq = dx * dx + dy * dy;
            if fast_reject {
                let reject_r = (min_pre_safe + disc.radius) * unit;
                if reject_r > 0.0 && sq > SMALLEST && sq < reject_r * reject_r * (1.0 - SLACK) {
                    return None;
                }
            }
            let reach = (sc + disc.radius) * unit + (sc.abs() + disc.size) * unit * SLACK;
            if unit > 0.0 && reach > 0.0 && is_farther(sq, reach) {
                continue;
            }
            let dist = axis_hypot(dx, dy);
            if gap_spacing > 0.0 {
                let d_sr = dist - gap_spacing * disc.radius;
                if d_sr < min_d_sr {
                    min_d_sr = d_sr;
                }
            }
            sc = swift_min(sc, dist / unit - disc.radius);
            if is_bounded && sc * largest < min_sc {
                return None;
            }
        }
        Some((sc, min_d_sr))
    }

    fn obstacle_room(&self, x: f64, y: f64) -> f64 {
        let mut room = f64::MAX;
        let lanes = &self.edge_lanes;
        let mut at = 0;
        while at < self.edges.len() {
            let end = (at + LANES).min(self.edges.len());
            if end - at == LANES {
                let limit = room * room * (1.0 + SLACK);
                let far = (at..end).fold(true, |far, i| {
                    let dx = swift_min(swift_max(x, lanes.a[i]), lanes.c[i]) - x;
                    let dy = swift_min(swift_max(y, lanes.b[i]), lanes.d[i]) - y;
                    let square = dx * dx + dy * dy;
                    far & (square > SMALLEST && square > limit)
                });
                if far {
                    at = end;
                    continue;
                }
            }
            for edge in &self.edges[at..end] {
                let (dx, dy) = offset(x, y, edge);
                if dx == 0.0 && dy == 0.0 {
                    return 0.0;
                }
                if !is_farther(dx * dx + dy * dy, room) {
                    room = swift_min(room, axis_hypot(dx, dy));
                }
            }
            at = end;
        }
        room
    }

    fn scale_among_discs(
        &self,
        x: f64,
        y: f64,
        mut sc: f64,
        unit: f64,
        rejects: impl Fn(f64) -> bool,
    ) -> Option<f64> {
        let lanes = &self.circle_lanes;
        let mut at = 0;
        while at < self.circles.len() {
            let end = (at + LANES).min(self.circles.len());
            if end - at == LANES && unit > 0.0 {
                let far = (at..end).fold(true, |far, i| {
                    let (dx, dy) = (lanes.a[i] - x, lanes.b[i] - y);
                    let reach = (sc + lanes.c[i]) * unit + (sc.abs() + lanes.d[i]) * unit * SLACK;
                    far & (reach > 0.0 && is_farther(dx * dx + dy * dy, reach))
                });
                if far {
                    at = end;
                    continue;
                }
            }
            for disc in &self.circles[at..end] {
                let (dx, dy) = (disc.x - x, disc.y - y);
                let reach = (sc + disc.radius) * unit + (sc.abs() + disc.size) * unit * SLACK;
                if unit > 0.0 && reach > 0.0 && is_farther(dx * dx + dy * dy, reach) {
                    continue;
                }
                sc = swift_min(sc, axis_hypot(dx, dy) / unit - disc.radius);
                if rejects(sc) {
                    return None;
                }
            }
            at = end;
        }
        Some(sc)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn evaluate_cell(
        &self,
        index: usize,
        x: f64,
        y: f64,
        known_tile: Option<usize>,
        known_ctx: Option<CellTileContext>,
        limit: f64,
        minimum: f64,
        room_units: [f64; 3],
        ease: Ease,
        largest: f64,
        is_bounded: bool,
        terms: &[Weighted],
        gains: &[f64],
        bound: &TightBound,
        balance_terms: &[[f64; 3]],
        tiles: &mut Option<Tiles>,
        align_cache: &mut AlignCache,
        floor: f64,
    ) -> Option<(f64, f64)> {
        let [edge_unit, rect_unit, disc_unit] = room_units;
        let edge_room = swift_min(swift_min(x, self.width - x), swift_min(y, self.height - y));
        let mut sc = swift_min(limit, edge_room / edge_unit);
        if is_bounded && sc * largest < minimum {
            return None;
        }
        let use_bound = bound.active && floor > -f64::MAX;
        let (cell_base_gain, cell_no_gap_gain, extra_margin_scale) = if let Some(ctx) = known_ctx {
            (
                bound.base_fixed + bound.gap_gain + ctx.align_ub + ctx.bal_ub,
                bound.base_fixed + ctx.align_ub + ctx.bal_ub,
                ctx.align_ub.abs() + ctx.bal_ub.abs(),
            )
        } else {
            (bound.fixed_gain, bound.fixed_without_gap, 0.0)
        };
        let mut cell_fixed = 0.0;
        let mut dist_val = 0.0;
        let mut after_gap_dist_val = 0.0;
        let mut min_obs = if is_bounded
            && rect_unit > 0.0
            && rect_unit.is_finite()
            && largest > 0.0
            && largest.is_finite()
            && minimum > 0.0
            && minimum.is_finite()
        {
            (minimum / largest) * rect_unit * (1.0 - GAP_SLACK)
        } else {
            0.0
        };
        if use_bound {
            let (dv, ag_dv) = bound.dist_for(x, y);
            dist_val = dv;
            after_gap_dist_val = ag_dv;
            cell_fixed = cell_base_gain + dist_val;
            let room_upper = bound.room_upper(edge_room);
            let sc_upper = sc * largest;
            let upper = bound.size_coeff * sc_upper + room_upper + cell_fixed;
            let margin = (bound.size_coeff * sc_upper
                + room_upper.abs()
                + bound.fixed_gain.abs()
                + extra_margin_scale
                + cell_fixed.abs()
                + floor.abs()
                + 1.0)
                * BOUND_SLACK;
            if upper + margin < floor {
                return None;
            }
            if bound.size_coeff > 0.0 {
                let req = (floor - room_upper - cell_fixed - margin) / bound.size_coeff;
                if req.is_finite() && req > minimum {
                    let candidate_obs = (req / largest) * rect_unit * (1.0 - GAP_SLACK);
                    if candidate_obs.is_finite() && candidate_obs > min_obs {
                        min_obs = candidate_obs;
                    }
                }
            }
        }
        let tile = if known_ctx.is_some() {
            None
        } else {
            known_tile.or_else(|| tiles.as_ref().map(|t| t.at(x, y)))
        };
        let obstacle_room = if let Some(ctx) = known_ctx {
            self.obstacle_room_mask_min(x, y, ctx.edge_mask, min_obs)?
        } else {
            match (tiles.as_mut(), tile) {
                (Some(t), Some(at)) => {
                    let mask = t.edges(at, self);
                    self.obstacle_room_mask_min(x, y, mask, min_obs)?
                }
                _ => self.obstacle_room(x, y),
            }
        };
        sc = swift_min(sc, obstacle_room / rect_unit);
        if is_bounded && sc * largest < minimum {
            return None;
        }
        let mut room_exact = 0.0;
        let mut base_upper = 0.0;
        let mut stage_margin = 0.0;
        let mut min_sc = minimum;
        if use_bound {
            room_exact = bound.room_exact(edge_room, obstacle_room);
            base_upper = room_exact + cell_fixed;
            let sc_upper = sc * largest;
            let upper = bound.size_coeff * sc_upper + base_upper;
            stage_margin = (bound.size_coeff * sc_upper
                + room_exact.abs()
                + bound.fixed_gain.abs()
                + extra_margin_scale
                + cell_fixed.abs()
                + floor.abs()
                + 1.0)
                * BOUND_SLACK;
            if upper + stage_margin < floor {
                return None;
            }
            if bound.size_coeff > 0.0 {
                let req = (floor - base_upper - stage_margin) / bound.size_coeff;
                if req.is_finite() {
                    min_sc = minimum.max(req);
                }
            }
        }
        let gap_spacing = if use_bound {
            bound.gap.map_or(0.0, |g| g.spacing)
        } else {
            0.0
        };
        let mut tile_disc_mask = 0u64;
        let mut min_d_sr = f64::INFINITY;
        if let Some(ctx) = known_ctx {
            tile_disc_mask = ctx.disc_mask;
            let (scaled, tracked) = self.scale_mask(
                x,
                y,
                sc,
                disc_unit,
                ctx.disc_mask,
                is_bounded,
                largest,
                min_sc,
                gap_spacing,
            )?;
            sc = scaled;
            min_d_sr = tracked;
        } else {
            match (tiles.as_mut(), tile) {
                (Some(t), Some(at)) => {
                    let mask = t.discs(at, self);
                    tile_disc_mask = mask;
                    let (scaled, tracked) = self.scale_mask(
                        x,
                        y,
                        sc,
                        disc_unit,
                        mask,
                        is_bounded,
                        largest,
                        min_sc,
                        gap_spacing,
                    )?;
                    sc = scaled;
                    min_d_sr = tracked;
                }
                _ => {
                    let rejects = |sc: f64| is_bounded && sc * largest < min_sc;
                    sc = self.scale_among_discs(x, y, sc, disc_unit, rejects)?;
                }
            }
        }
        let edge_gap = edge_room - edge_unit * sc;
        sc *= ease.base + ease.more * swift_min(1.0, swift_max(0.0, edge_gap / ease.range));
        if sc.partial_cmp(&minimum).is_none_or(|order| order.is_lt()) {
            return None;
        }
        if use_bound {
            if bound.size_coeff * sc + base_upper + stage_margin < floor {
                return None;
            }
            if min_d_sr.is_finite() && bound.gap.is_some() {
                let sg = bound.eval_size_plus_gap(sc, min_d_sr);
                let upper = sg + room_exact + dist_val + cell_no_gap_gain;
                let gap_margin = (sg.abs()
                    + room_exact.abs()
                    + dist_val.abs()
                    + bound.fixed_gain.abs()
                    + extra_margin_scale
                    + floor.abs()
                    + 1.0)
                    * GAP_SLACK;
                if upper + gap_margin < floor {
                    return None;
                }
            }
        }
        let mut score = 0.0;
        let spot = Spot {
            x,
            y,
            scale: sc,
            index,
            edge_room,
            obstacle_room,
        };
        for (term_idx, (t, &gain)) in terms.iter().zip(gains).enumerate() {
            let value = match t.term {
                Term::Size => spot.scale,
                Term::Distance(px, py) => axis_hypot(spot.x - px, spot.y - py),
                Term::Room(cap) => swift_min(swift_min(spot.edge_room, spot.obstacle_room), cap),
                Term::Gap {
                    spacing,
                    overlap,
                    cap,
                } => {
                    let gap_gain = if use_bound && term_idx == bound.gap_index {
                        if let Some(ctx) = known_ctx {
                            let tight = bound.after_gap_base
                                + after_gap_dist_val
                                + ctx.after_gap_align_ub
                                + ctx.after_gap_bal_ub;
                            if tight.is_finite() {
                                tight.min(gain)
                            } else {
                                gain
                            }
                        } else {
                            let tight = gain + after_gap_dist_val;
                            if tight.is_finite() {
                                tight.min(gain)
                            } else {
                                gain
                            }
                        }
                    } else {
                        gain
                    };
                    gap_feature(
                        spot.x,
                        spot.y,
                        spot.scale,
                        spacing,
                        overlap,
                        cap,
                        self,
                        tile_disc_mask,
                        t.weight,
                        t.times,
                        score,
                        gap_gain,
                        floor,
                    )?
                }
                Term::Balance(bx, by) => {
                    balance_feature(spot.x, spot.y, spot.scale, bx, by, balance_terms)
                }
                Term::Align(w) => align_feature(spot.x, spot.y, w, self, align_cache),
                Term::Noise(seed) => noise(seed.wrapping_add(spot.index as i64)),
            };
            score += t.weight * value * t.times;
            if score + gain + (score.abs() + gain) * SLACK < floor {
                return None;
            }
        }
        Some((score, sc))
    }

    pub fn best(
        &self,
        limit: f64,
        minimum: f64,
        room_units: [f64; 3],
        ease: Ease,
        terms: &[Weighted],
    ) -> Option<(f64, f64, f64)> {
        if terms.is_empty() || !self.is_within_limits(terms.len()) {
            return None;
        }
        let largest = ease.base + ease.more;
        let is_bounded = minimum > 0.0 && ease.base >= 0.0 && ease.more >= 0.0 && ease.range > 0.0;
        let mut term_gains = [0.0f64; TERM_LIMIT];
        for (slot, t) in term_gains.iter_mut().zip(terms) {
            *slot = if is_bounded {
                largest_gain(t, limit * largest, self)
            } else {
                f64::INFINITY
            };
        }
        let mut gains = [0.0f64; TERM_LIMIT];
        for i in (0..terms.len().saturating_sub(1)).rev() {
            gains[i] = gains[i + 1] + term_gains[i + 1];
        }
        let gains = &gains[..terms.len()];
        let bound = TightBound::new(
            self,
            terms,
            &term_gains[..terms.len()],
            limit,
            minimum,
            room_units,
            ease,
            is_bounded,
        );
        let mut balance_buf = [[0.0f64; 3]; OBSTACLE_LIMIT];
        let has_balance = terms.iter().any(|t| matches!(t.term, Term::Balance(..)));
        if has_balance {
            for (slot, disc) in balance_buf.iter_mut().zip(&self.circles) {
                let weight = disc.radius * disc.radius;
                *slot = [disc.x * weight, disc.y * weight, weight];
            }
        }
        let balance_terms = &balance_buf[..self.circles.len()];
        let mut align_cache = AlignCache::default();
        let n = self.xs.len().min(self.ys.len());
        if self.grid_cols > 0 && bound.active && n >= 64 {
            let [edge_unit, rect_unit, disc_unit] = room_units;
            if disc_unit >= TILE_UNIT_MIN && disc_unit <= TILE_UNIT_MAX {
                let gi = self.get_or_build_grid_index();
                let cols = self.grid_cols;
                let rows = self.grid_rows;
                let t_rows = gi.t_rows;
                let t_cols = gi.t_cols;
                let cl = &self.circle_lanes;
                let circle_count = self.circles.len();
                let gap_bound = bound.gap;
                let inv_disc_unit = 1.0 / disc_unit;
                let mut col_r = [(0usize, 0usize); GRID_TILE_COLS];
                let mut col_x0 = [0.0f64; GRID_TILE_COLS];
                let mut col_x1 = [0.0f64; GRID_TILE_COLS];
                let mut col_align = [0.0f64; GRID_TILE_COLS];
                let mut col_ag_align = [0.0f64; GRID_TILE_COLS];
                for tc in 0..t_cols {
                    let c0 = (tc * cols) / t_cols;
                    let c1 = ((tc + 1) * cols) / t_cols;
                    col_r[tc] = (c0, c1);
                    if c0 < c1 {
                        let x0 = self.xs[c0];
                        let x1 = self.xs[c1 - 1];
                        col_x0[tc] = x0;
                        col_x1[tc] = x1;
                        let mut a = 0.0;
                        let mut aga = 0.0;
                        for (i, &(w, k, max_x, _)) in
                            bound.aligns[..bound.align_count].iter().enumerate()
                        {
                            let contrib = k * band_align_upper(&self.by_x, x0, x1, w).min(max_x);
                            a += contrib;
                            if (bound.after_gap_aligns & (1u32 << i)) != 0 {
                                aga += contrib;
                            }
                        }
                        col_align[tc] = a;
                        col_ag_align[tc] = aga;
                    }
                }
                let mut row_r = [(0usize, 0usize); GRID_TILE_ROWS];
                let mut row_y0 = [0.0f64; GRID_TILE_ROWS];
                let mut row_y1 = [0.0f64; GRID_TILE_ROWS];
                let mut row_aligns = [0.0f64; GRID_TILE_ROWS];
                let mut row_ag_aligns = [0.0f64; GRID_TILE_ROWS];
                let mut order = [(0.0f64, 0u16); MAX_GRID_TILES];
                let mut tile_sc_pre = [0.0f64; MAX_GRID_TILES];
                let mut tile_len = 0usize;
                let mut top_pos = 0usize;
                let mut top_key = f64::NEG_INFINITY;
                for tr in 0..t_rows {
                    let r0 = (tr * rows) / t_rows;
                    let r1 = ((tr + 1) * rows) / t_rows;
                    row_r[tr] = (r0, r1);
                    if r0 >= r1 {
                        continue;
                    }
                    let y0 = self.ys[r0 * cols];
                    let y1 = self.ys[(r1 - 1) * cols];
                    row_y0[tr] = y0;
                    row_y1[tr] = y1;
                    let max_ey = swift_min(y1, self.height - y0);
                    let mut row_align = 0.0;
                    let mut row_ag_align = 0.0;
                    for (i, &(w, k, _, max_y)) in
                        bound.aligns[..bound.align_count].iter().enumerate()
                    {
                        let contrib = k * band_align_upper(&self.by_y, y0, y1, w).min(max_y);
                        row_align += contrib;
                        if (bound.after_gap_aligns & (1u32 << i)) != 0 {
                            row_ag_align += contrib;
                        }
                    }
                    row_aligns[tr] = row_align;
                    row_ag_aligns[tr] = row_ag_align;
                    let row_tile_base = tr * t_cols;
                    for tc in 0..t_cols {
                        let (c0, c1) = col_r[tc];
                        if c0 >= c1 {
                            continue;
                        }
                        let x0 = col_x0[tc];
                        let x1 = col_x1[tc];
                        let max_edge_room = swift_min(swift_min(x1, self.width - x0), max_ey);
                        let mut sc_pre = swift_min(limit, max_edge_room / edge_unit);
                        if sc_pre * largest * (1.0 + BOUND_SLACK) + 1e-12 < minimum {
                            continue;
                        }
                        let tile_idx = row_tile_base + tc;
                        let summary = &gi.tiles[tile_idx];
                        let max_obs = summary.edge_max_obs;
                        if max_obs < f64::MAX {
                            sc_pre = swift_min(sc_pre, max_obs / rect_unit);
                            if sc_pre * largest * (1.0 + BOUND_SLACK) + 1e-12 < minimum {
                                continue;
                            }
                        }
                        let mut min_far_minus_sr = f64::INFINITY;
                        let wc = summary.witness_count as usize;
                        if wc > 0 {
                            let mut lf = sc_pre;
                            if let Some(g) = gap_bound {
                                for &(far, r) in &summary.witnesses[..wc] {
                                    lf = lf.min(far * inv_disc_unit - r);
                                    min_far_minus_sr = min_far_minus_sr.min(far - g.spacing * r);
                                }
                            } else {
                                for &(far, r) in &summary.witnesses[..wc] {
                                    lf = lf.min(far * inv_disc_unit - r);
                                }
                            }
                            sc_pre = lf;
                            if sc_pre * largest * (1.0 + BOUND_SLACK) + 1e-12 < minimum {
                                continue;
                            }
                        }
                        let sc_ub = (sc_pre * largest * (1.0 + BOUND_SLACK))
                            .min(limit * largest)
                            .max(minimum);
                        if min_far_minus_sr.is_finite() {
                            min_far_minus_sr += (min_far_minus_sr.abs() + 1.0) * BOUND_SLACK;
                        }
                        let sg_ub = bound.max_size_plus_gap(min_far_minus_sr, minimum, sc_ub);
                        let room_ub = bound.room_exact(max_edge_room, max_obs);
                        let dist_ub = bound.tile_dist_upper(x0, y0, x1, y1);
                        let align_ub = col_align[tc] + row_align;
                        let (bal_ub, _) =
                            bound.tile_balance_upper(x0, y0, x1, y1, minimum, sc_ub);
                        let tile_ub =
                            sg_ub + room_ub + dist_ub + align_ub + bal_ub + bound.base_fixed;
                        let margin = (sg_ub.abs()
                            + room_ub.abs()
                            + dist_ub.abs()
                            + align_ub.abs()
                            + bal_ub.abs()
                            + bound.fixed_gain.abs()
                            + 1.0)
                            * GAP_SLACK;
                        let key = tile_ub + margin;
                        tile_sc_pre[tile_idx] = sc_pre;
                        order[tile_len] = (key, tile_idx as u16);
                        if key > top_key {
                            top_key = key;
                            top_pos = tile_len;
                        }
                        tile_len += 1;
                    }
                }
                if tile_len == 0 {
                    return None;
                }
                let mut best = -f64::MAX;
                let mut best_index = usize::MAX;
                let mut has_best = false;
                let mut result = None;
                let mut no_tiles = None;
                let mut eval_tile = |tile_idx: usize,
                                     best: &mut f64,
                                     best_index: &mut usize,
                                     has_best: &mut bool,
                                     result: &mut Option<(f64, f64, f64)>| {
                    let tr = tile_idx / t_cols;
                    let tc = tile_idx % t_cols;
                    let (r0, r1) = row_r[tr];
                    let (c0, c1) = col_r[tc];
                    let x0 = col_x0[tc];
                    let x1 = col_x1[tc];
                    let y0 = row_y0[tr];
                    let y1 = row_y1[tr];
                    let summary = &gi.tiles[tile_idx];
                    let sc_pre = tile_sc_pre[tile_idx];
                    let disc_mask = if circle_count == 0 {
                        0u64
                    } else {
                        let allowed = sc_pre + (sc_pre.abs() + 1.0) * (4.0 * SLACK);
                        let mut mask = 0u64;
                        if allowed.is_finite() {
                            for i in 0..circle_count {
                                let lim = (allowed + cl.c[i]) * disc_unit;
                                if lim >= 0.0 {
                                    let nx = (cl.a[i] - x1).max(x0 - cl.a[i]).max(0.0);
                                    let ny = (cl.b[i] - y1).max(y0 - cl.b[i]).max(0.0);
                                    let lim_sq = lim * lim * (1.0 + 4.0 * SLACK) + SLACK;
                                    if nx * nx + ny * ny <= lim_sq {
                                        mask |= 1u64 << i;
                                    }
                                }
                            }
                        } else {
                            mask = full_mask(circle_count);
                        }
                        mask
                    };
                    let sc_ub = (sc_pre * largest * (1.0 + BOUND_SLACK))
                        .min(limit * largest)
                        .max(minimum);
                    let align_ub = col_align[tc] + row_aligns[tr];
                    let after_gap_align_ub = col_ag_align[tc] + row_ag_aligns[tr];
                    let (bal_ub, after_gap_bal_ub) =
                        bound.tile_balance_upper(x0, y0, x1, y1, minimum, sc_ub);
                    let ctx = CellTileContext {
                        edge_mask: summary.edge_mask,
                        disc_mask,
                        align_ub,
                        bal_ub,
                        after_gap_align_ub,
                        after_gap_bal_ub,
                    };
                    for r in r0..r1 {
                        let row_base = r * cols;
                        let y = self.ys[row_base];
                        for c in c0..c1 {
                            let index = row_base + c;
                            let x = self.xs[index];
                            if let Some((score, sc)) = self.evaluate_cell(
                                index,
                                x,
                                y,
                                None,
                                Some(ctx),
                                limit,
                                minimum,
                                room_units,
                                ease,
                                largest,
                                is_bounded,
                                terms,
                                gains,
                                &bound,
                                balance_terms,
                                &mut no_tiles,
                                &mut align_cache,
                                *best,
                            ) && (score > *best
                                || (*has_best && score == *best && index < *best_index))
                            {
                                *best = score;
                                *best_index = index;
                                *has_best = true;
                                *result = Some((x, y, sc));
                            }
                        }
                    }
                };
                let (_, first_tile) = order[top_pos];
                order.swap(top_pos, tile_len - 1);
                tile_len -= 1;
                eval_tile(
                    first_tile as usize,
                    &mut best,
                    &mut best_index,
                    &mut has_best,
                    &mut result,
                );
                let mut keep = 0usize;
                if has_best {
                    let cutoff = best - best.abs() * GAP_SLACK;
                    for i in 0..tile_len {
                        if order[i].0 >= cutoff {
                            order[keep] = order[i];
                            keep += 1;
                        }
                    }
                } else {
                    keep = tile_len;
                }
                order[..keep].sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
                for &(key, tile_idx) in &order[..keep] {
                    if has_best && key + best.abs() * GAP_SLACK < best {
                        break;
                    }
                    eval_tile(
                        tile_idx as usize,
                        &mut best,
                        &mut best_index,
                        &mut has_best,
                        &mut result,
                    );
                }
                return result;
            }
        }
        let mut tiles = Tiles::new(self, room_units[2], limit);
        if self.ys_sorted
            && bound.active
            && n >= 64
            && let Some(t) = tiles.as_ref()
        {
            let [edge_unit, rect_unit, disc_unit] = room_units;
            let mut row_bounds = [0usize; MAX_TILE_ROWS];
            let mut cursor = 0usize;
            for r in 0..t.rows {
                if r > 0 {
                    cursor += self.ys[cursor..].partition_point(|&y| t.row_of(y) < r);
                }
                row_bounds[r] = cursor;
            }
            row_bounds[t.rows] = n;
            let mut order = [(0.0f64, 0u16); MAX_TILES];
            let mut order_len = 0usize;
            let el = &self.edge_lanes;
            let cl = &self.circle_lanes;
            let edge_count = self.edges.len();
            let circle_count = self.circles.len();
            let gap_bound = bound.gap;
            let mut edge_fy_sq = [0.0f64; OBSTACLE_LIMIT];
            let mut circle_fy_sq = [0.0f64; OBSTACLE_LIMIT];
            let mut circle_sr = [0.0f64; OBSTACLE_LIMIT];
            if let Some(g) = gap_bound {
                for i in 0..circle_count {
                    circle_sr[i] = g.spacing * cl.c[i];
                }
            }
            let inv_disc_unit = 1.0 / disc_unit;
            let half_w = 0.5 * (t.size + 2.0 * t.pad);
            for row in 0..t.rows {
                if row_bounds[row] == row_bounds[row + 1] {
                    continue;
                }
                let y0 = t.origin.1 + row as f64 * t.size - t.pad;
                let y1 = y0 + t.size + 2.0 * t.pad;
                let mid_y = 0.5 * (y0 + y1);
                let max_ey = swift_min(y1, self.height - y0);
                for i in 0..edge_count {
                    let fy = (el.b[i] - y0).max(y1 - el.d[i]).max(0.0);
                    edge_fy_sq[i] = fy * fy;
                }
                for i in 0..circle_count {
                    let fy = (cl.b[i] - mid_y).abs() + half_w;
                    circle_fy_sq[i] = fy * fy;
                }
                for col in 0..t.columns {
                    let x0 = t.origin.0 + col as f64 * t.size - t.pad;
                    let x1 = x0 + t.size + 2.0 * t.pad;
                    let mid_x = 0.5 * (x0 + x1);
                    let max_edge_room = swift_min(swift_min(x1, self.width - x0), max_ey);
                    let mut sc_pre = swift_min(limit, max_edge_room / edge_unit);
                    if sc_pre * largest * (1.0 + BOUND_SLACK) + 1e-12 < minimum {
                        continue;
                    }
                    let max_obs = if edge_count == 0 {
                        f64::MAX
                    } else {
                        let mut nf_sq = f64::INFINITY;
                        for i in 0..edge_count {
                            let fx = (el.a[i] - x0).max(x1 - el.c[i]).max(0.0);
                            nf_sq = nf_sq.min(fx * fx + edge_fy_sq[i]);
                        }
                        nf_sq.sqrt()
                    };
                    if max_obs < f64::MAX {
                        sc_pre = swift_min(sc_pre, max_obs / rect_unit);
                        if sc_pre * largest * (1.0 + BOUND_SLACK) + 1e-12 < minimum {
                            continue;
                        }
                    }
                    let mut min_far_minus_sr = f64::INFINITY;
                    if circle_count > 0 {
                        let mut lf = sc_pre;
                        if gap_bound.is_some() {
                            for i in 0..circle_count {
                                let fx = (cl.a[i] - mid_x).abs() + half_w;
                                let far = (fx * fx + circle_fy_sq[i]).sqrt();
                                lf = lf.min(far * inv_disc_unit - cl.c[i]);
                                min_far_minus_sr = min_far_minus_sr.min(far - circle_sr[i]);
                            }
                        } else {
                            for i in 0..circle_count {
                                let fx = (cl.a[i] - mid_x).abs() + half_w;
                                let far = (fx * fx + circle_fy_sq[i]).sqrt();
                                lf = lf.min(far * inv_disc_unit - cl.c[i]);
                            }
                        }
                        sc_pre = lf;
                        if sc_pre * largest * (1.0 + BOUND_SLACK) + 1e-12 < minimum {
                            continue;
                        }
                    }
                    let sc_ub = (sc_pre * largest * (1.0 + BOUND_SLACK))
                        .min(limit * largest)
                        .max(minimum);
                    if min_far_minus_sr.is_finite() {
                        min_far_minus_sr += (min_far_minus_sr.abs() + 1.0) * BOUND_SLACK;
                    }
                    let sg_ub = bound.max_size_plus_gap(min_far_minus_sr, minimum, sc_ub);
                    let room_ub = bound.room_exact(max_edge_room, max_obs);
                    let dist_ub = bound.tile_dist_upper(x0, y0, x1, y1);
                    let tile_ub = sg_ub + room_ub + dist_ub + bound.fixed_without_gap;
                    let margin = (sg_ub.abs()
                        + room_ub.abs()
                        + dist_ub.abs()
                        + bound.fixed_gain.abs()
                        + 1.0)
                        * GAP_SLACK;
                    order[order_len] = (tile_ub + margin, (row * t.columns + col) as u16);
                    order_len += 1;
                }
            }
            order[..order_len].sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            let cols = t.columns;
            let origin_x = t.origin.0;
            let size = t.size;
            let mut best = -f64::MAX;
            let mut best_index = usize::MAX;
            let mut has_best = false;
            let mut result = None;
            for &(sort_key, tile_id) in &order[..order_len] {
                if has_best && sort_key + best.abs() * GAP_SLACK < best {
                    break;
                }
                let tile = tile_id as usize;
                let row = tile / cols;
                let col = tile % cols;
                let start = row_bounds[row];
                let end = row_bounds[row + 1];
                for index in start..end {
                    let x = self.xs[index];
                    let c = (((x - origin_x) / size) as usize).min(cols - 1);
                    if c != col {
                        continue;
                    }
                    let y = self.ys[index];
                    if let Some((score, sc)) = self.evaluate_cell(
                        index,
                        x,
                        y,
                        Some(tile),
                        None,
                        limit,
                        minimum,
                        room_units,
                        ease,
                        largest,
                        is_bounded,
                        terms,
                        gains,
                        &bound,
                        balance_terms,
                        &mut tiles,
                        &mut align_cache,
                        best,
                    ) && (score > best || (has_best && score == best && index < best_index))
                    {
                        best = score;
                        best_index = index;
                        has_best = true;
                        result = Some((x, y, sc));
                    }
                }
            }
            return result;
        }
        let mut floor = -f64::MAX;
        if bound.active && n >= SEED_SAMPLES * 2 {
            let step = n / SEED_SAMPLES;
            let mut idx = step / 2;
            while idx < n {
                if let Some((score, _)) = self.evaluate_cell(
                    idx,
                    self.xs[idx],
                    self.ys[idx],
                    None,
                    None,
                    limit,
                    minimum,
                    room_units,
                    ease,
                    largest,
                    is_bounded,
                    terms,
                    gains,
                    &bound,
                    balance_terms,
                    &mut tiles,
                    &mut align_cache,
                    floor,
                ) && score > floor
                {
                    floor = score;
                }
                idx += step;
            }
        }
        let mut best = -f64::MAX;
        let mut result = None;
        for (index, (&x, &y)) in self.xs.iter().zip(self.ys).enumerate() {
            if let Some((score, sc)) = self.evaluate_cell(
                index,
                x,
                y,
                None,
                None,
                limit,
                minimum,
                room_units,
                ease,
                largest,
                is_bounded,
                terms,
                gains,
                &bound,
                balance_terms,
                &mut tiles,
                &mut align_cache,
                floor,
            ) && score > best
            {
                best = score;
                if score > floor {
                    floor = score;
                }
                result = Some((x, y, sc));
            }
        }
        result
    }
}
