use super::{Scene, scene::Pen};
use crate::hashing::WordHasher;
use crate::model::{Frame, TableRange};
use loom_vectors::path::{CLOSE, CUBIC, LINE, MAX_BYTES, MOVE, Path, read};
use std::cell::RefCell;
use std::hash::Hasher;
use std::sync::Arc;

type Point = [f64; 2];
const FARTHEST: f64 = 1e9;
const CACHE_SETS: usize = 64;
const CACHE_MAX_BYTES: usize = 4096;

struct CachedPath {
    hash: u64,
    text: Box<str>,
    path: Path,
    whole: bool,
}

#[derive(Default)]
struct PathCache {
    sets: Vec<[Option<CachedPath>; 2]>,
    next: u64,
}

impl PathCache {
    fn get_or_parse<R>(&mut self, text: &str, f: impl FnOnce(&[u8], &[Point], bool) -> R) -> R {
        let mut hasher = WordHasher::default();
        hasher.write(text.as_bytes());
        let hash = hasher.finish();
        let set = (hash as usize) & (CACHE_SETS - 1);
        if self.sets.is_empty() {
            self.sets = (0..CACHE_SETS).map(|_| [None, None]).collect();
        }
        let pair = &mut self.sets[set];
        if let Some(entry) = pair[0].as_ref().filter(|e| e.hash == hash && e.text.as_ref() == text) {
            return f(&entry.path.verbs, &entry.path.points, entry.whole);
        }
        if let Some(entry) = pair[1].as_ref().filter(|e| e.hash == hash && e.text.as_ref() == text) {
            return f(&entry.path.verbs, &entry.path.points, entry.whole);
        }
        let room = text.len() / 4;
        let mut path = Path { verbs: Vec::with_capacity(room), points: Vec::with_capacity(room) };
        let whole = read(text.as_bytes(), [0.; 2], usize::MAX, &mut path).is_some();
        let way = if pair[0].is_none() {
            0
        } else if pair[1].is_none() {
            1
        } else {
            let pick = ((self.next >> set) & 1) as usize;
            self.next ^= 1_u64 << set;
            pick
        };
        let entry = pair[way].insert(CachedPath { hash, text: text.into(), path, whole });
        f(&entry.path.verbs, &entry.path.points, entry.whole)
    }
}

thread_local! {
    static PARSED_PATHS: RefCell<PathCache> = RefCell::new(PathCache::default());
}

#[derive(Clone, Debug, PartialEq)]
pub enum PathSource {
    Text(Arc<str>),
    Drawn { verbs: TableRange, points: TableRange, whole: bool },
}

impl PathSource {
    pub fn text(&self) -> Option<&Arc<str>> {
        match self {
            Self::Text(text) => Some(text),
            Self::Drawn { .. } => None,
        }
    }
}

impl From<&str> for PathSource {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outline<'a> {
    Text(&'a str),
    Drawn { verbs: &'a [u8], points: &'a [Point], whole: bool },
}

impl<'a> Outline<'a> {
    pub fn with_prefix<R>(self, f: impl FnOnce(&[u8], &[Point], bool) -> R) -> Option<R> {
        match self {
            Self::Text(text) => {
                if text.len() > MAX_BYTES {
                    return None;
                }
                if text.len() <= CACHE_MAX_BYTES {
                    return PARSED_PATHS.with(|cell| {
                        if let Ok(mut cache) = cell.try_borrow_mut() {
                            Some(cache.get_or_parse(text, f))
                        } else {
                            let room = text.len() / 4;
                            let mut path = Path { verbs: Vec::with_capacity(room), points: Vec::with_capacity(room) };
                            let whole = read(text.as_bytes(), [0.; 2], usize::MAX, &mut path).is_some();
                            Some(f(&path.verbs, &path.points, whole))
                        }
                    });
                }
                let room = text.len() / 4;
                let mut path = Path { verbs: Vec::with_capacity(room), points: Vec::with_capacity(room) };
                let whole = read(text.as_bytes(), [0.; 2], usize::MAX, &mut path).is_some();
                Some(f(&path.verbs, &path.points, whole))
            }
            Self::Drawn { verbs, points, whole } => Some(f(verbs, points, whole)),
        }
    }

    pub fn prefix(self) -> Option<(Path, bool)> {
        self.with_prefix(|verbs, points, whole| {
            (Path { verbs: verbs.to_vec(), points: points.to_vec() }, whole)
        })
    }
}

impl<'a> From<&'a str> for Outline<'a> {
    fn from(text: &'a str) -> Self {
        Self::Text(text)
    }
}

#[derive(Default)]
pub(super) struct Traces {
    verbs: Vec<u8>,
    points: Vec<Point>,
}

impl Traces {
    pub(super) fn clear(&mut self) {
        self.verbs.clear();
        self.points.clear();
    }

    pub(super) fn lens(&self) -> (u32, u32) {
        (self.verbs.len() as u32, self.points.len() as u32)
    }

    pub(super) fn copy_from(&mut self, other: &Self, verbs: std::ops::Range<usize>, points: std::ops::Range<usize>) {
        self.verbs.extend_from_slice(&other.verbs[verbs]);
        self.points.extend_from_slice(&other.points[points]);
    }

    pub(super) fn trace(&mut self, draw: impl FnOnce(&mut Tracer<'_>)) -> PathSource {
        let (verb, point) = (self.verbs.len(), self.points.len());
        let mut tracer = Tracer { into: self, whole: true };
        draw(&mut tracer);
        let whole = tracer.whole;
        let range = |start: usize, end: usize| TableRange { start: start as u32, count: (end - start) as u32 };
        PathSource::Drawn { verbs: range(verb, self.verbs.len()), points: range(point, self.points.len()), whole }
    }
}

pub(super) struct Tracer<'a> {
    into: &'a mut Traces,
    whole: bool,
}

impl Tracer<'_> {
    fn put<const COUNT: usize>(&mut self, verb: u8, points: [Point; COUNT]) {
        self.whole &= points.as_flattened().iter().all(|n| n.abs() <= FARTHEST);
        if self.whole {
            self.into.verbs.push(verb);
            self.into.points.extend_from_slice(&points);
        }
    }

    pub(super) fn start(&mut self, at: Point) {
        self.put(MOVE, [at]);
    }

    pub(super) fn line(&mut self, to: Point) {
        self.put(LINE, [to]);
    }

    pub(super) fn curve(&mut self, first: Point, second: Point, to: Point) {
        self.put(CUBIC, [first, second, to]);
    }

    pub(super) fn close(&mut self) {
        self.put(CLOSE, []);
    }

    pub(super) fn rect(&mut self, Frame { x, y, width, height }: Frame) {
        self.start([x, y]);
        self.line([x + width, y]);
        self.line([x + width, y + height]);
        self.line([x, y + height]);
        self.close();
    }
}

impl Pen<'_> {
    pub(super) fn trace(&mut self, draw: impl FnOnce(&mut Tracer<'_>)) -> u32 {
        let scene = self.scene();
        let path = scene.traces.trace(draw);
        scene.paths.push(path);
        scene.paths.len() as u32 - 1
    }
}

impl Scene {
    pub fn outline(&self, path: u32) -> Option<Outline<'_>> {
        Some(match self.paths.get(path as usize)? {
            PathSource::Text(text) => Outline::Text(text),
            &PathSource::Drawn { verbs, points, whole } => Outline::Drawn {
                verbs: verbs.slice(&self.traces.verbs)?,
                points: points.slice(&self.traces.points)?,
                whole,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    enum Mark {
        Line(Point),
        Curve([Point; 3]),
        Close,
    }

    fn agrees(at: Point, marks: &[Mark], traces: &mut Traces) {
        let mut text = String::new();
        let mut write = |letter: char, points: &[Point]| {
            let numbers = points.as_flattened().iter().map(f64::to_string).collect::<Vec<_>>();
            let _ = write!(text, "{letter}{}", numbers.join(" "));
        };
        write('M', &[at]);
        for mark in marks {
            match mark {
                Mark::Line(to) => write('L', &[*to]),
                Mark::Curve(points) => write('C', points),
                Mark::Close => write('Z', &[]),
            }
        }
        let PathSource::Drawn { verbs, points, whole } = traces.trace(|tracer| {
            tracer.start(at);
            for mark in marks {
                match *mark {
                    Mark::Line(to) => tracer.line(to),
                    Mark::Curve([first, second, to]) => tracer.curve(first, second, to),
                    Mark::Close => tracer.close(),
                }
            }
        }) else {
            panic!()
        };
        let (prefix, read) = Outline::Text(&text).prefix().unwrap();
        let bits = |points: &[Point]| points.as_flattened().iter().map(|n| n.to_bits()).collect::<Vec<_>>();
        assert_eq!(whole, read, "{text}");
        assert_eq!(whole, Path::parse(text.as_bytes()).is_some());
        assert_eq!(verbs.slice(&traces.verbs).unwrap(), prefix.verbs, "{text}");
        assert_eq!(bits(points.slice(&traces.points).unwrap()), bits(&prefix.points), "{text}");
    }

    #[test]
    fn traced_numbers_are_the_numbers_read_back_from_their_text() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut traces = Traces::default();
        for round in 0..20_000 {
            let mut number = || match next() % 16 {
                0 => 0.,
                1 => -0.,
                2 => f64::from(next() as i32 % 1000),
                3 => f64::from(next() as i32 % 100_000) / 64.,
                4 if round % 7 == 0 => f64::from_bits(next()),
                5 if round % 5 == 0 => [1e9, -1e9, 1e9 + 1., f64::NAN, f64::INFINITY, f64::NEG_INFINITY][next() as usize % 6],
                6 => f64::from_bits(next() >> 12 | 0x3e00_0000_0000_0000),
                _ => (next() >> 11) as f64 / (1_u64 << 53) as f64 * 700. - 200.,
            };
            let at = [number(), number()];
            let mut marks = Vec::new();
            for step in 0..round % 9 {
                let points = std::array::from_fn(|_| [number(), number()]);
                marks.push(if step % 3 == 2 { Mark::Line(points[0]) } else { Mark::Curve(points) });
            }
            if round % 2 == 0 {
                marks.push(Mark::Close);
            }
            agrees(at, &marks, &mut traces);
        }
    }

    #[test]
    fn cached_text_prefix_matches_uncached_parse_across_hits_evictions_and_limits() {
        let mut samples = Vec::new();
        for i in 0..200 {
            let r = 10 + i % 40;
            samples.push(format!("M{r} 1A{r} {r} 0 1 1 {r} {}A{r} {r} 0 1 1 {r} 1", r * 2 + 1));
        }
        samples.push("M0 0 H V H0 Z".into());
        samples.push(String::new());
        let long = format!("M0 0{}Z", "L1 1".repeat(1200));
        assert!(long.len() > CACHE_MAX_BYTES && long.len() <= MAX_BYTES);
        samples.push(long);
        for round in 0..3 {
            for text in &samples {
                let mut direct = Path { verbs: Vec::new(), points: Vec::new() };
                let whole = read(text.as_bytes(), [0.; 2], usize::MAX, &mut direct).is_some();
                let cached = Outline::Text(text).prefix().unwrap();
                assert_eq!(cached.1, whole, "round {round} {text}");
                assert_eq!(cached.0.verbs, direct.verbs, "round {round} {text}");
                assert_eq!(cached.0.points, direct.points, "round {round} {text}");
            }
        }
        let too_big = " ".repeat(MAX_BYTES + 1);
        assert!(Outline::Text(&too_big).prefix().is_none());
    }
}
