use crate::canvas::Area;
use crate::grid::levels;
use crate::number::{least, most, sort_by_place};
use crate::strips::{share, workers};
use std::ops::Range;

const SAMPLES: usize = 8;
const AREA_PER_EDGE_ROW: usize = 32;
const EDGE_ROWS_PER_PART: usize = 1 << 13;
const MOST_PARTS: usize = 64;
const MOST_ALIVE: usize = 1 << 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub start: i64,
    pub end: i64,
    pub value: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Runs {
    pub top: i64,
    pub runs: Vec<Run>,
    pub ends: Vec<usize>,
}

impl Runs {
    pub(crate) fn new(top: i64) -> Self {
        Self { top, ..Self::default() }
    }

    pub fn is_sound(&self) -> bool {
        self.ends.is_sorted() && self.ends.last().copied().unwrap_or(0) == self.runs.len()
    }

    pub(crate) fn rows(&self) -> Range<i64> {
        self.top..self.top + self.ends.len() as i64
    }

    pub(crate) fn area(&self) -> Area {
        Area { columns: self.columns(), rows: self.rows() }
    }

    fn columns(&self) -> Range<i64> {
        let start = self.runs.iter().map(|run| run.start).min().unwrap_or(0);
        start..self.runs.iter().map(|run| run.end).max().unwrap_or(0)
    }

    pub(crate) fn row(&self, row: i64) -> &[Run] {
        match usize::try_from(row - self.top) {
            Ok(index) if index < self.ends.len() => &self.runs[self.start(index)..self.ends[index]],
            _ => &[],
        }
    }

    fn start(&self, index: usize) -> usize {
        if index > 0 { self.ends[index - 1] } else { 0 }
    }

    pub(crate) fn add(&mut self, start: i64, end: i64, value: f32) {
        if !(value > 0.0 && start < end) {
            return;
        }
        let begin = self.ends.last().copied().unwrap_or(0);
        match self.runs[begin..].last_mut() {
            Some(last) if last.value == value && last.end == start => last.end = end,
            _ => self.runs.push(Run { start, end, value }),
        }
    }

    pub(crate) fn end_row(&mut self) {
        self.ends.push(self.runs.len());
    }

    pub(crate) fn repeat_row(&mut self) {
        if let Some(last) = self.ends.len().checked_sub(1) {
            self.runs.extend_from_within(self.start(last)..self.ends[last]);
            self.end_row();
        }
    }

    fn clear(&mut self) {
        self.runs.clear();
        self.ends.clear();
    }

    fn append(&mut self, other: &Self) {
        let count = self.runs.len();
        self.runs.extend_from_slice(&other.runs);
        self.ends.extend(other.ends.iter().map(|end| count + end));
    }

    pub(crate) fn in_levels(&self) -> Self {
        let mut result = Self::new(self.top);
        for row in self.rows() {
            for run in self.row(row) {
                result.add(run.start, run.end, f32::from(levels([run.value * 255.0; 4])[3]) / 255.0);
            }
            result.end_row();
        }
        result
    }

    pub(crate) fn masked(&self, other: &Self) -> Self {
        let mut result = Self::new(self.top);
        for row in self.rows() {
            let mut theirs = other.row(row);
            for run in self.row(row) {
                while theirs.first().is_some_and(|first| first.end <= run.start) {
                    theirs = &theirs[1..];
                }
                for next in theirs.iter().take_while(|next| next.start < run.end) {
                    result.add(run.start.max(next.start), run.end.min(next.end), run.value * next.value);
                }
            }
            result.end_row();
        }
        result
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    top: f64,
    bottom: f64,
    x: f64,
    slope: f64,
    way: i32,
}

impl Edge {
    fn x(&self, y: f64) -> f64 {
        self.x + (y - self.top) * self.slope
    }
}

pub fn fill(polygons: &[Vec<[f64; 2]>], even_odd: bool, area: &Area) -> Runs {
    let Area { columns, rows } = area;
    let (left, top) = (columns.start as f64, rows.start as f64);
    let mut edges = Vec::new();
    for polygon in polygons {
        for (index, &first) in polygon.iter().enumerate() {
            let second = polygon[if index + 1 < polygon.len() { index + 1 } else { 0 }];
            if first[1] == second[1] || !first.iter().chain(&second).all(|value| value.is_finite()) {
                continue;
            }
            let (a, b, way) = if first[1] < second[1] { (first, second, 1) } else { (second, first, -1) };
            let slope = (b[0] - a[0]) / (b[1] - a[1]);
            edges.push(Edge { top: a[1] - top, bottom: b[1] - top, x: a[0] - left, slope, way });
        }
    }
    sort_by_place(&mut edges, |edge| edge.top);
    let mut result = Runs::new(rows.start);
    let height = (rows.end - rows.start).max(0);
    let Some((parts, workers)) = parts(&edges, height) else {
        fill_rows(&mut result, &edges, even_odd, columns, 0..height);
        return result;
    };
    let mut drawn = vec![Runs::default(); workers];
    for parts in parts.chunks(workers) {
        share(drawn.iter_mut().zip(parts), parts.len(), |(drawn, part)| {
            drawn.clear();
            fill_rows(drawn, &edges, even_odd, columns, part.clone());
        });
        drawn[..parts.len()].iter().for_each(|drawn| result.append(drawn));
    }
    result
}

fn parts(edges: &[Edge], height: i64) -> Option<(Vec<Range<i64>>, usize)> {
    let seen = |edge: &Edge| {
        let within = |y: f64| most(0.0, least(height as f64, y));
        within(edge.top) as i64..within(edge.bottom).ceil() as i64
    };
    let sloped = edges.iter().filter(|edge| edge.slope != 0.0);
    let touched = sloped.map(|edge| (seen(edge).end - seen(edge).start) as usize).sum::<usize>();
    let workers = workers(touched.saturating_mul(AREA_PER_EDGE_ROW), height as usize);
    if workers < 2 || !edges.iter().all(|edge| edge.slope.is_finite()) {
        return None;
    }
    let mut changes = vec![[0i32; 2]; height as usize + 1];
    for edge in edges {
        let (rows, change) = (seen(edge), [1, i32::from(edge.slope != 0.0)]);
        for (at, way) in [(rows.start, 1), (rows.end, -1)] {
            changes[at as usize].iter_mut().zip(change).for_each(|(count, change)| *count += way * change);
        }
    }
    let enough = EDGE_ROWS_PER_PART.max(touched.div_ceil(MOST_PARTS));
    let (mut parts, mut start, mut work, mut most_alive) = (Vec::new(), 0, 0, 1);
    let (mut alive, mut sloped) = (0, 0);
    for (row, change) in (0..height).zip(&changes) {
        (alive, sloped) = (alive + change[0], sloped + change[1]);
        (work, most_alive) = (work + sloped as usize, most_alive.max(alive as usize));
        if work >= enough || row + 1 == height {
            parts.push(start..row + 1);
            (start, work) = (row + 1, 0);
        }
    }
    let workers = workers.min(parts.len()).min(MOST_ALIVE / most_alive);
    (workers > 1).then_some((parts, workers))
}

fn fill_rows(result: &mut Runs, edges: &[Edge], even_odd: bool, columns: &Range<i64>, rows: Range<i64>) {
    let mut spans = Spans::new(columns);
    let start = rows.start as f64;
    let (mut next, mut repeats) = (edges.partition_point(|edge| edge.top < start), false);
    let mut active: Vec<Edge> = edges[..next].iter().filter(|edge| edge.bottom > start).copied().collect();
    sort_by_place(&mut active, |edge| edge.x(start));
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for row in rows {
        let (row, count, first) = (row as f64, active.len(), next);
        active.retain(|edge| edge.bottom > row);
        repeats = repeats && active.len() == count;
        while next < edges.len() && edges[next].top < row + 1.0 {
            if edges[next].bottom > row {
                active.push(edges[next]);
            }
            next += 1;
        }
        if active.is_empty() && next == edges.len() {
            break;
        }
        let is_steady = active.iter().all(|edge| edge.slope == 0.0 && edge.top <= row && edge.bottom >= row + 1.0);
        if is_steady && repeats && next == first {
            result.repeat_row();
            continue;
        }
        repeats = is_steady;
        if next > first {
            sort_by_place(&mut active, |edge| edge.x(row));
        }
        let steps = if active.is_empty() { 0 } else { SAMPLES };
        for step in 0..steps {
            let y = row + (step as f64 + 0.5) / SAMPLES as f64;
            crossings.clear();
            for edge in active.iter().filter(|edge| edge.top <= y && y < edge.bottom) {
                let mut place = crossings.len();
                crossings.push((edge.x(y), edge.way));
                while place > 0 && crossings[place - 1].0 > crossings[place].0 {
                    crossings.swap(place - 1, place);
                    place -= 1;
                }
            }
            let mut winding = 0;
            for pair in crossings.windows(2) {
                winding += pair[0].1;
                if if even_odd { winding & 1 != 0 } else { winding != 0 } {
                    spans.add(pair[0].0, pair[1].0);
                }
            }
        }
        spans.move_to(result);
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Column {
    place: Option<u32>,
    full: i32,
    value: f32,
}

#[derive(Clone, Copy, Debug)]
struct Span {
    from: f64,
    to: f64,
    head: usize,
    tail: usize,
}

struct Spans {
    left: i64,
    columns: Vec<Column>,
    spans: Vec<Span>,
    edges: Vec<usize>,
}

impl Spans {
    fn new(columns: &Range<i64>) -> Self {
        let width = (columns.end - columns.start).max(0) as usize;
        Self { left: columns.start, columns: vec![Column::default(); width], spans: Vec::new(), edges: Vec::new() }
    }

    fn mark(&mut self, column: usize, full: i32) {
        let entry = &mut self.columns[column];
        if entry.place.is_none() {
            entry.place = Some(0);
            self.edges.push(column);
        }
        entry.full += full;
    }

    fn add(&mut self, from: f64, to: f64) {
        let (from, to) = (most(0.0, from), least(self.columns.len() as f64, to));
        if to > from {
            let span = Span { from, to, head: from as usize, tail: (to as usize).min(self.columns.len() - 1) };
            self.mark(span.head, 1);
            self.mark(span.tail, -1);
            self.spans.push(span);
        }
    }

    fn move_to(&mut self, runs: &mut Runs) {
        self.edges.sort_unstable();
        for (place, &edge) in self.edges.iter().enumerate() {
            self.columns[edge].place = Some(place as u32);
        }
        for span in &self.spans {
            let place = |column: usize| self.columns[column].place.unwrap_or(0) as usize;
            for &column in &self.edges[place(span.head)..=place(span.tail)] {
                let at = column as f64;
                let part = least(span.to, at + 1.0) - most(span.from, at);
                if part > 0.0 {
                    self.columns[column].value += part as f32 / SAMPLES as f32;
                }
            }
        }
        let mut full = 0;
        for (place, &column) in self.edges.iter().enumerate() {
            let at = self.left + column as i64;
            runs.add(at, at + 1, least(1.0, self.columns[column].value));
            full += self.columns[column].full;
            if let (true, Some(&next)) = (full > 0, self.edges.get(place + 1)) {
                runs.add(at + 1, self.left + next as i64, full as f32 / SAMPLES as f32);
            }
            self.columns[column] = Column::default();
        }
        runs.end_row();
        self.spans.clear();
        self.edges.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_coverage_combines_adjacent_columns() {
        let rect = vec![[2.0, 1.0], [30.5, 1.0], [30.5, 17.0], [2.0, 17.0]];
        let area = Area { columns: 0..40, rows: 0..40 };
        assert_eq!(fill(&[rect], false, &area).runs.len(), 32);
    }

    #[test]
    fn coverage_joins_runs_and_multiplies_by_another() {
        let mut first = Runs::new(3);
        first.add(0, 4, 0.5);
        first.add(4, 6, 0.5);
        first.add(6, 9, 0.0);
        first.add(9, 12, 1.0);
        first.end_row();
        first.repeat_row();
        first.add(12, 14, 1.0);
        first.end_row();
        let columns = |runs: &Runs| runs.runs.iter().map(|run| run.start..run.end).collect::<Vec<_>>();
        assert_eq!(first.rows(), 3..6);
        assert_eq!(columns(&first), [0..6, 9..12, 0..6, 9..12, 12..14]);
        let mut second = Runs::new(4);
        for part in [2..5, 5..10, 11..20] {
            second.add(part.start, part.end, 0.5);
        }
        second.end_row();
        let both = first.masked(&second);
        assert_eq!(both.rows(), 3..6);
        assert_eq!([3, 4, 5, 6].map(|row| both.row(row).len()), [0, 3, 0, 0]);
        assert_eq!(columns(&both), [2..6, 9..10, 11..12]);
        assert_eq!(both.runs.iter().map(|run| run.value).collect::<Vec<_>>(), [0.25, 0.5, 0.5]);
        assert_eq!(first.runs.len(), 5);
    }

    const HEIGHT: i64 = 400;

    fn zigzag(count: usize, height: f64) -> Vec<Vec<[f64; 2]>> {
        let point = |index: usize| {
            let (x, y) = (index * 7919 % 641, index as f64 * height / count as f64);
            [x as f64 / 2.0 - 10.0, (y * 4.0).round() / 4.0 - if index.is_multiple_of(2) { 40.0 } else { 0.0 }]
        };
        vec![(0..count).map(point).collect(), vec![[30.0, 100.0], [90.0, 100.0], [90.0, 350.0], [30.0, 350.0]]]
    }

    #[test]
    fn rows_do_not_depend_on_how_they_are_shared_out() {
        for (count, height) in [(900, 440.0), (3000, 200.0), (3000, 900.0), (40, 440.0)] {
            let polygons = zigzag(count, height);
            for even_odd in [false, true] {
                let columns = 0..300;
                let whole = fill(&polygons, even_odd, &Area { columns: columns.clone(), rows: 0..HEIGHT });
                assert!(whole.is_sound());
                for row in 0..HEIGHT {
                    let line = fill(&polygons, even_odd, &Area { columns: columns.clone(), rows: row..row + 1 });
                    assert_eq!(whole.row(row), line.row(row), "{count} {row}");
                }
            }
        }
    }

    #[test]
    fn work_is_shared_out_within_limits() {
        let edge = |top: f64, bottom: f64, slope: f64| Edge { top, bottom, x: 0.0, slope, way: 1 };
        let one = |edges: &[Edge]| parts(edges, 1000).is_none();
        if let Some((shared, _)) = parts(&[edge(100.5, 900.0, 0.1); 4096], 1000) {
            assert!(shared.len() > 8 && shared.len() <= MOST_PARTS);
            assert_eq!((shared[0].start, shared[shared.len() - 1].end), (0, 1000));
            assert!(shared.windows(2).all(|pair| pair[0].start < pair[0].end && pair[0].end == pair[1].start));
        }
        assert!(one(&[]) && one(&[edge(0.0, 1000.0, 0.1); 4]) && one(&[edge(0.0, 1000.0, 0.0); 4096]));
        assert!(one(&vec![edge(0.0, 1000.0, 0.1); MOST_ALIVE / 2 + 1]));
        assert!(one(&[vec![edge(0.0, 1000.0, 0.1); 4096], vec![edge(3.0, 4.0, f64::INFINITY)]].concat()));
    }
}
