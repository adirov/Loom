use loom_pixels::{
    Area, Blur, Canvas, Cap, Element, Gradient, Image, Ink, Join, Look, Outline, Pen, Place, Round, Spread, blur,
    box_blur, bytes, round_coverage,
};
use std::collections::BTreeMap;
use std::error::Error;
use std::hint::black_box;
use std::time::Instant;

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        taken
    }

    fn numbers<const COUNT: usize>(&mut self) -> [i64; COUNT] {
        let bytes = self.take(COUNT * 8).as_chunks::<8>().0;
        std::array::from_fn(|index| i64::from_le_bytes(bytes[index]))
    }

    fn count(&mut self) -> usize {
        self.numbers::<1>()[0] as usize
    }

    fn bytes(&mut self) -> &'a [u8] {
        let count = self.count();
        self.take(count)
    }

    fn doubles(&mut self) -> Vec<f64> {
        let count = self.count();
        self.take(count * 8).as_chunks::<8>().0.iter().map(|&bytes| f64::from_le_bytes(bytes)).collect()
    }

    fn images(&mut self) -> Vec<Image<'a>> {
        (0..self.count())
            .filter_map(|_| {
                let [width, height, row] = self.numbers().map(|number| number as usize);
                Image::new(self.bytes(), width, height, row)
            })
            .collect()
    }

    fn floats(&mut self) -> Vec<f32> {
        let count = self.count();
        self.take(count * 4).as_chunks::<4>().0.iter().map(|&bytes| f32::from_le_bytes(bytes)).collect()
    }
}

struct Log<'a>(&'a [f64]);

impl Log<'_> {
    fn take<const COUNT: usize>(&mut self) -> [f64; COUNT] {
        let (taken, rest) = self.0.split_first_chunk().expect("log");
        self.0 = rest;
        *taken
    }

    fn number(&mut self) -> f64 {
        self.take::<1>()[0]
    }

    fn flag(&mut self) -> bool {
        self.number() == 1.0
    }

    fn color(&mut self) -> [f32; 4] {
        self.take().map(|part: f64| part as f32)
    }

    fn area(&mut self) -> Area {
        let [left, right, top, bottom] = self.take().map(|edge: f64| edge as i64);
        Area { columns: left..right, rows: top..bottom }
    }

    fn place(&mut self) -> Place {
        let [a, b, c, d, tx, ty] = self.take();
        Place { a, b, c, d, tx, ty }
    }

    fn round(&mut self) -> Round {
        let [x, y, width, height, radius, corners, unit] = self.take();
        let corners = std::array::from_fn(|bit| corners as usize >> bit & 1 == 1);
        Round { middle: [x, y], size: [width, height], radius, corners, unit, continuous: false }
    }

    fn path(&mut self) -> Vec<Element> {
        (0..self.number() as usize)
            .map(|_| match self.number() {
                0.0 => Element::Move(self.take()),
                1.0 => Element::Line(self.take()),
                2.0 => Element::Curve(self.take(), self.take(), self.take()),
                _ => Element::Close,
            })
            .collect()
    }

    fn pen(&mut self) -> Pen {
        let [cap, join, width, miter_limit] = self.take();
        let cap = [Cap::Butt, Cap::Round, Cap::Square][cap as usize];
        Pen { width, cap, join: [Join::Miter, Join::Round, Join::Bevel][join as usize], miter_limit }
    }
}

fn replay_layers(log: &mut Log, images: &[Image], canvas: Canvas) -> Vec<Canvas> {
    let mut stack = vec![canvas];
    while !log.0.is_empty() {
        let command = log.number() as usize;
        let group = if let 2..=4 = command { stack.pop() } else { None };
        let top = stack.last_mut().expect("stack");
        match (command, group) {
            (1, _) => {
                let group = top.empty();
                stack.push(group);
            }
            (2, Some(group)) => top.composite(&group, log.number() as f32),
            (3, Some(old)) => top.cross(&old, log.number() as f32),
            (4, Some(stencil)) => {
                log.number();
                top.keep_alpha(&stencil);
            }
            (5, _) => {
                let (inverse, round) = (log.place(), log.round());
                top.keep(&round_coverage(top.whole(), &inverse, &round, None));
            }
            (6, _) => {
                let (has_hole, color, area, inverse) = (log.flag(), log.color(), log.area(), log.place());
                let (outer, inner) = (log.round(), has_hole.then(|| log.round()));
                top.fill(color, &round_coverage(&area, &inverse, &outer, inner.as_ref()));
            }
            (7, _) => {
                let (is_nearest, has_tint, has_clip) = (log.flag(), log.flag(), log.flag());
                let (tint, [left, upper, _, _], area) = (log.color(), log.take(), log.area());
                let (inverse, frame, clip) = (log.place(), log.round(), has_clip.then(|| log.round()));
                let look = Look {
                    image: images[log.number() as usize],
                    corner: [left, upper],
                    size: frame.size,
                    is_nearest,
                    tint: has_tint.then_some(tint),
                };
                top.draw_image(&look, &area, &inverse, &frame, clip.as_ref());
            }
            (8, _) => {
                let spread = [Spread::Axial, Spread::Radial, Spread::Conic][log.number() as usize];
                let (size, start, end) = (log.take(), log.take(), log.take());
                let colors: Vec<[f32; 4]> = (0..log.number() as usize).map(|_| log.color()).collect();
                let places: Vec<f64> = (0..log.number() as usize).map(|_| log.number()).collect();
                let gradient = Gradient {
                    spread,
                    size,
                    start,
                    end,
                    colors: &colors,
                    places: (!places.is_empty()).then_some(&places),
                };
                let (area, inverse, round) = (log.area(), log.place(), log.round());
                top.draw_gradient(&gradient, &area, &inverse, &round);
            }
            (9, _) => {
                let (even_odd, has_fill, has_stroke, [from, to]) = (log.flag(), log.flag(), log.flag(), log.take());
                let (fill, stroke, pen, place) = (log.color(), log.color(), log.pen(), log.place());
                let (unit, path) = (log.number(), log.path());
                if has_fill {
                    top.fill_path(&path, fill, even_odd, &place, unit);
                }
                if has_stroke {
                    top.stroke_path(&path, stroke, &pen, from..to, &[], &place, unit);
                }
            }
            (command, _) => panic!("command {command}"),
        }
    }
    stack
}

fn replay_ink(log: &mut Log, images: &[Image], canvas: Canvas) -> Ink {
    let [left, top, right, bottom] = log.take().map(|edge: f64| edge as i64);
    let mut ink = Ink::new(canvas, &Area { columns: left..right, rows: top..bottom });
    while !log.0.is_empty() {
        match log.number() as usize {
            10 => ink.save(),
            11 => ink.restore(),
            12 => {
                let (is_clip, color) = (log.flag(), log.color());
                let edges = log.flag().then(|| log.take());
                let (place, unit, path) = (log.place(), log.number(), log.path());
                let shape = edges.map_or(Outline::Path { elements: &path, place, unit }, Outline::Rect);
                if is_clip {
                    ink.clip(&shape);
                } else {
                    ink.fill(&shape, color);
                }
            }
            13 => {
                let (pen, color) = (log.pen(), log.color());
                let dash: Vec<f64> = (0..log.number() as usize).map(|_| log.number()).collect();
                let (place, unit, path) = (log.place(), log.number(), log.path());
                ink.stroke(&path, color, &pen, &dash, &place, unit);
            }
            14 => {
                let (frame, [left, _, _, bottom]) = (log.take(), log.take());
                let (inverse, edge) = (log.place(), log.round());
                ink.clip_mask(&images[log.number() as usize], frame, [left, bottom], &edge, &inverse);
            }
            15 => {
                let [left, top] = log.take().map(|edge: f64| edge as i64);
                ink.composite(&images[log.number() as usize], left, top);
            }
            16 => {
                let (frame, [left, upper, _, _]) = (log.take(), log.take());
                let (inverse, edge) = (log.place(), log.round());
                let image = images[log.number() as usize];
                let look = Look { image, corner: [left, upper], size: edge.size, is_nearest: false, tint: None };
                ink.draw_image(&look, frame, &inverse, &edge);
            }
            command => panic!("command {command}"),
        }
    }
    ink
}

struct Watch {
    runs: usize,
    is_dry: bool,
}

impl Watch {
    fn time<T>(&self, mut body: impl FnMut() -> T) -> T {
        if self.is_dry {
            std::process::exit(0);
        }
        let mut times: Vec<f64> = (0..self.runs)
            .map(|_| {
                let start = Instant::now();
                black_box(body());
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        if let [least, .., worst] = times[..] {
            println!("rust {least} {} {worst}", times[times.len() / 2]);
        }
        body()
    }
}

#[derive(Default)]
struct Tally {
    cases: usize,
    values: usize,
    changed: usize,
    failed: Vec<(usize, usize, f64, String)>,
}

trait Value: Copy + PartialEq {
    fn gap(self, other: Self) -> Option<f64>;
}

impl Value for u8 {
    fn gap(self, other: Self) -> Option<f64> {
        (self != other).then(|| f64::from(self.abs_diff(other)))
    }
}

impl Value for f32 {
    fn gap(self, other: Self) -> Option<f64> {
        let is_same = self.to_bits() == other.to_bits() || self.is_nan() && other.is_nan();
        (!is_same).then(|| f64::from((self - other).abs()))
    }
}

impl Tally {
    fn check<T: Value>(&mut self, index: usize, before: Option<&[T]>, ours: &[T], theirs: &[T], note: &str) {
        self.cases += 1;
        self.values += theirs.len();
        self.changed += usize::from(before != Some(theirs));
        let gaps = ours.iter().zip(theirs).filter_map(|(&a, &b)| a.gap(b));
        let (count, worst) = match ours.len() == theirs.len() {
            true => gaps.fold((0, 0.0), |(count, worst), gap| (count + 1, f64::max(worst, gap))),
            false => (usize::MAX, f64::INFINITY),
        };
        if count > 0 {
            self.failed.push((index, count, worst, note.chars().take(700).collect()));
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let data = std::fs::read(arguments.next().ok_or("file")?)?;
    let runs = arguments.next().unwrap_or_default();
    let watch = Watch { runs: runs.parse().unwrap_or(0), is_dry: runs == "dry" };
    let mut input = Input(&data);
    let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut index = 0;
    while !input.0.is_empty() {
        match input.count() {
            1 => {
                let [width, height, row, kernel, passes] = input.numbers().map(|number| number as usize);
                let (source, expected) = (input.bytes(), input.bytes());
                let pixels = watch.time(|| {
                    let mut pixels = source.to_vec();
                    box_blur(&mut pixels, width, height, row, kernel, passes);
                    pixels
                });
                let note = format!("{width}x{height} row {row} kernel {kernel} passes {passes}");
                tallies.entry("box blur").or_default().check(index, Some(source), &pixels, expected, &note);
            }
            2 => {
                let [width, height, extends, light, has_within] = input.numbers();
                let (floats, doubles) = (input.floats(), input.doubles());
                let look = Blur {
                    radius: floats[0],
                    radius_y: floats[1],
                    within: (has_within == 1).then(|| [floats[2], floats[3], floats[4], floats[5]]),
                    extends_edges: extends == 1,
                    linear_light: light == 1,
                    size: [doubles[0], doubles[1]],
                    scale: doubles[2],
                };
                let (source, expected, levels) = (input.floats(), input.floats(), input.bytes());
                let pixels = watch.time(|| {
                    let mut pixels = source.clone();
                    blur(&mut pixels, width as usize, height as usize, &look);
                    pixels
                });
                let note = format!("{width}x{height} {look:?}");
                tallies.entry("gaussian blur").or_default().check(index, Some(&source), &pixels, &expected, &note);
                tallies.entry("floats to bytes").or_default().check(index, None, &bytes(&pixels), levels, &note);
            }
            kind @ (5 | 6) => {
                let [left, top, width, height] = input.numbers();
                let (log, images, expected) = (input.doubles(), input.images(), input.bytes());
                let blank = || Canvas::new(left, top, width as usize, height as usize).expect("canvas");
                let (note, empty) = (format!("{left} {top} {width} {height} {log:?}"), vec![0; expected.len()]);
                let mut check = |name, pixels: &[u8]| {
                    tallies.entry(name).or_default().check(index, Some(&empty), pixels, expected, &note);
                };
                if kind == 5 {
                    let stack = watch.time(|| replay_layers(&mut Log(&log), &images, blank()));
                    check("layers", &stack.iter().flat_map(Canvas::bytes).copied().collect::<Vec<u8>>());
                } else {
                    check(
                        "drawing commands",
                        watch.time(|| replay_ink(&mut Log(&log), &images, blank())).canvas().bytes(),
                    );
                }
            }
            kind => return Err(format!("kind {kind}").into()),
        }
        index += 1;
    }
    let mut is_equal = true;
    for (name, Tally { cases, values, changed, failed }) in &tallies {
        println!("{name}: {cases} cases, {changed} change something, {values} values, {} differ", failed.len());
        for (index, count, worst, note) in failed.iter().take(3) {
            println!("  case {index}: {count} values, largest difference {worst}: {note}");
        }
        is_equal &= failed.is_empty();
    }
    if is_equal { Ok(()) } else { Err("the versions differ".into()) }
}
