use loom_vectors::effect_pixels;
use loom_vectors::geometry::{Point, Rect, Transform};
use loom_vectors::keyframe_mask::{MAX_VERTICES, Planar, mask_frames_with, pad_with};
use loom_vectors::number::read_number;
use loom_vectors::path::{self, ArcSegment, Path, PathSink};
use loom_vectors::table::{self, Entry, Scaling, Table};
use loom_vectors::text_path::{Cluster, Glyph, Pen, Place, TextBox, TextPath, layouts};
use loom_vectors::vector::{Clip, Gradient, Limits, Node, Paint, Picture};
use loom_vectors::vector_effect::{VectorEffect, VectorShadow};
use std::io::Write;

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let taken;
        (taken, self.0) = self.0.split_at(count);
        taken
    }

    fn array<const N: usize>(&mut self) -> [u8; N] {
        *self.take(N).first_chunk().unwrap()
    }

    fn u8(&mut self) -> u8 {
        self.array::<1>()[0]
    }

    fn flag(&mut self) -> bool {
        self.u8() != 0
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }

    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.array())
    }

    fn float(&mut self) -> f32 {
        f32::from_le_bytes(self.array())
    }

    fn double(&mut self) -> f64 {
        f64::from_le_bytes(self.array())
    }

    fn point(&mut self) -> Point {
        [self.double(), self.double()]
    }

    fn rect(&mut self) -> Rect {
        let ([x, y], [width, height]) = (self.point(), self.point());
        Rect { x, y, width, height }
    }

    fn list<Item>(&mut self, mut item: impl FnMut(&mut Self) -> Item) -> Vec<Item> {
        (0..self.u32()).map(|_| item(self)).collect()
    }

    fn limits(&mut self) -> Limits {
        [Limits::APP, Limits::UNTRUSTED, Limits::SKIN_ICON][usize::from(self.u8() % 3)]
    }

    fn paint(&mut self) -> Paint {
        match (self.u8(), self.i32()) {
            (0, _) => Paint::None,
            (1, color) => Paint::Color(color as u32),
            (2, _) => Paint::Current,
            (_, index) => Paint::Gradient(index),
        }
    }

    fn node(&mut self) -> Node {
        Node {
            is_group: self.flag(),
            is_even_odd: self.flag(),
            cap: self.u8(),
            join: self.u8(),
            end: self.i32(),
            transform: self.i32(),
            opacity: self.float(),
            clip: self.i32(),
            verb_start: self.i32(),
            verb_count: self.i32(),
            point_start: self.i32(),
            fill: self.paint(),
            fill_opacity: self.float(),
            stroke: self.paint(),
            stroke_opacity: self.float(),
            stroke_width: self.float(),
            miter: self.float(),
            dash_start: self.i32(),
            dash_count: self.i32(),
            dash_offset: self.float(),
            effect: self.i32(),
        }
    }

    fn effect(&mut self) -> VectorEffect {
        VectorEffect {
            blur: self.float(),
            is_linear: self.flag(),
            draws_source: self.flag(),
            shadows: self.list(|input| {
                let (dx, dy, blur, color) = (input.float(), input.float(), input.float(), input.u32());
                let kind = input.u8();
                VectorShadow {
                    dx,
                    dy,
                    blur,
                    color,
                    is_inner: kind & 1 != 0,
                    is_solid: kind & 2 != 0,
                    is_cut_out: kind & 4 != 0,
                }
            }),
        }
    }

    fn picture(&mut self) -> Picture<'a> {
        Picture {
            width: self.float(),
            height: self.float(),
            view_box: [self.float(), self.float(), self.float(), self.float()],
            align: self.u8(),
            is_slice: self.flag(),
            verbs: self.list(Self::u8).into(),
            points: self.list(Self::float).into_iter().collect(),
            transforms: self.list(Self::float).into_iter().collect(),
            dashes: self.list(Self::float).into_iter().collect(),
            gradients: self
                .list(|input| {
                    let mut gradient = Gradient {
                        is_radial: input.flag(),
                        is_user_space: input.flag(),
                        spread: input.u8(),
                        transform: input.i32(),
                        coordinates: [0.0; 6],
                        stops: Vec::new(),
                    };
                    for place in 0..gradient.coordinates().len() {
                        gradient.coordinates[place] = input.float();
                    }
                    gradient.stops = input.list(|input| (input.float(), input.u32()));
                    gradient
                })
                .into(),
            clips: self
                .list(|input| Clip {
                    is_user_space: input.flag(),
                    transform: input.i32(),
                    start: input.i32(),
                    end: input.i32(),
                })
                .into(),
            effects: self.list(Self::effect).into(),
            clip_nodes: self.list(Self::node).into(),
            nodes: self.list(Self::node).into(),
        }
    }
}

fn digest(bytes: &[u8]) -> u64 {
    let (words, rest) = bytes.as_chunks();
    let hash = words.iter().fold(0xcbf2_9ce4_8422_2325, |hash, word| {
        let hash = (hash ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        hash ^ hash >> 32
    });
    rest.iter().fold(hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

struct Output(Vec<u8>);

impl Output {
    fn double(&mut self, value: f64) {
        let bits = if value.is_nan() { 0x7ff8_0000_0000_0000 } else { value.to_bits() };
        self.0.extend_from_slice(&bits.to_le_bytes());
    }

    fn points(&mut self, points: &[Point]) {
        for value in points.as_flattened() {
            self.double(*value);
        }
    }

    fn place(&mut self, place: &Place) {
        self.points(&[place.point]);
        self.double(place.angle);
    }

    fn line(&mut self, text: impl std::fmt::Display) {
        writeln!(self.0, "{text}").unwrap();
    }

    fn transform(&mut self, value: Transform) {
        for part in [value.a, value.b, value.c, value.d, value.tx, value.ty] {
            self.double(part);
        }
    }

    fn picture(&mut self, bytes: &[u8], picture: &Picture) {
        let (points, dashes, effects) = (picture.point_count(), picture.dashes.len(), picture.effects.len());
        self.line(format_args!("{} {points} {dashes} {effects}", digest(bytes)));
        for index in -2..=4 {
            self.transform(picture.transform(index));
        }
        self.0.extend_from_slice(&picture.encode());
    }
}

struct Compiled {
    output: Output,
    count: usize,
}

impl Compiled {
    fn add(&mut self, verb: u8, points: &[Point]) {
        self.output.0.push(verb);
        self.output.points(points);
        self.count += points.len() * 2;
    }
}

impl PathSink for Compiled {
    const IS_RUNTIME: bool = false;

    fn coordinate_count(&self) -> usize {
        self.count
    }

    fn move_to(&mut self, to: Point) {
        self.add(path::MOVE, &[to]);
    }

    fn line_to(&mut self, to: Point) {
        self.add(path::LINE, &[to]);
    }

    fn quad_to(&mut self, control: Point, to: Point) {
        self.add(path::QUAD, &[control, to]);
    }

    fn cubic_to(&mut self, first: Point, second: Point, to: Point) {
        self.add(path::CUBIC, &[first, second, to]);
    }

    fn continue_arc(&mut self) {
        self.add(5, &[]);
    }

    fn close(&mut self) {
        self.add(path::CLOSE, &[]);
    }
}

fn answer(kind: u8, bytes: &[u8]) -> Vec<u8> {
    let (mut input, mut output) = (Input(bytes), Output(b"=".into()));
    match kind {
        b'p' => {
            let Some(path) = Path::parse(bytes) else {
                return b"!".into();
            };
            let mut points = path.points.as_slice();
            for verb in path.verbs {
                let used;
                (used, points) = points.split_at([1, 1, 2, 3, 0][usize::from(verb)]);
                output.0.push(verb);
                output.points(used);
            }
        }
        b'c' => {
            let origin = input.point();
            let limit = i64::from_le_bytes(input.array()).max(0) as usize;
            let mut sink = Compiled { output, count: input.u8().into() };
            let is_right = path::read(input.0, origin, limit, &mut sink).is_some();
            output = sink.output;
            if !is_right {
                output.0[0] = b'!';
            }
        }
        b'n' => {
            let mut at = 0;
            match read_number(bytes, &mut at) {
                Some(value) => output.double(value),
                None => return b"!".into(),
            }
            write!(output.0, "{at}").unwrap();
        }
        b'a' => {
            let (start, radii, rotation, end) = (input.point(), input.point(), input.double(), input.point());
            let flags = input.u8();
            path::arc(start, radii, rotation, flags & 1 != 0, flags & 2 != 0, end, |segment| match segment {
                ArcSegment::Line(to) => output.points(&[to]),
                ArcSegment::Cubic { first, second, to, continues } => {
                    output.points(&[first, second, to]);
                    output.0.push(if continues { b'+' } else { b'.' });
                }
            });
        }
        b'f' => {
            output.transform(Transform::fit(input.rect(), input.double(), input.double()));
        }
        b't' => {
            let mut rect = input.rect();
            if input.flag() {
                (rect.x, rect.y) = (0.0, 0.0);
            }
            let ([radius, offset], [speed, inset]) = (input.point(), input.point());
            let path = TextPath { rect, radius, offset, speed, inset, copies: input.i32().into() };
            let (is_animated, carried) = (input.flag(), input.double());
            let clusters = input.list(|input| Cluster { distance: input.double(), copy: input.i32().into() });
            let plan = path.plan(&clusters, is_animated, carried);
            output.double(plan.carried);
            plan.places.iter().for_each(|place| output.place(place));
            if let Some(animation) = plan.animation {
                output.line(animation.steps.len() - 1);
                output.double(animation.duration);
                animation.steps.iter().for_each(|place| output.place(place));
                animation.offsets.iter().for_each(|offset| output.double(*offset));
            }
        }
        b'g' => {
            let lines = input.i32().into();
            let (height, origin, is_centered) = (input.double(), input.point(), input.flag());
            let text = TextBox { lines, height, origin, is_centered };
            let (copies, tracking) = (input.i32().max(0) as usize, input.double());
            let pens = input.list(|input| Pen {
                line: input.i32().into(),
                location: input.i32().into(),
                x: input.double(),
                advance: input.double(),
                line_start: input.double(),
            });
            let glyphs = input.list(|input| Glyph {
                line: input.i32().into(),
                location: input.i32().into(),
                frame: input.rect(),
                origin: input.point(),
            });
            for layout in layouts(&text, &pens, &glyphs, copies, tracking) {
                output.line(format_args!("{} {}", layout.glyph, layout.copy));
                output.points(&[layout.center, layout.anchor]);
                output.double(layout.distance);
            }
        }
        b'x' => {
            let (width, height) = (input.u32() as usize, input.u32() as usize);
            let [[a, b], [c, d], [tx, ty]] = std::array::from_fn(|_| input.point());
            let effect = input.effect();
            output.0.resize(1 + input.0.len(), 0);
            let place = Transform { a, b, c, d, tx, ty };
            if !effect_pixels::apply(input.0, &mut output.0[1..], [width, height], &effect, &place) {
                return b"!".into();
            }
        }
        b'k' => {
            let (rect, bounds) = (input.rect(), input.rect());
            let (anchor, pivot, scale) = (input.point(), input.point(), input.point());
            let [m11, m12, m14, m21, m22, m24, m41, m42, m44] = std::array::from_fn(|_| input.double());
            let matrix = Planar { m11, m12, m14, m21, m22, m24, m41, m42, m44 };
            let turned = matrix.conjugated(pivot, scale);
            let Planar { m11, m12, m14, m21, m22, m24, m41, m42, m44 } = turned;
            [m11, m12, m14, m21, m22, m24, m41, m42, m44].iter().for_each(|value| output.double(*value));
            for matrix in [matrix, turned] {
                let (points, count) = matrix.polygon_points(&rect, &bounds, anchor);
                let polygon = &points[..count];
                output.line(polygon.len());
                output.points(polygon);
                let mut batch = [[0.0; 2]; MAX_VERTICES];
                assert!(mask_frames_with(
                    &[rect],
                    &bounds,
                    anchor,
                    &[matrix],
                    [bounds.x, bounds.y],
                    batch.len(),
                    |i, p| { batch[i] = p }
                ));
                output.points(&batch);
                let mut three = [[0.0; 2]; 3];
                pad_with(3, |i| polygon.get(i).copied(), [bounds.x, bounds.y], |i, p| three[i] = p);
                output.points(&three);
            }
        }
        b'w' => {
            let (limits, picture) = (input.limits(), input.picture());
            let encoded = picture.encode();
            output.line(format_args!("{} {}", digest(&encoded), picture.validate(&limits).err().unwrap_or("right")));
            output.0.extend_from_slice(&encoded);
        }
        b'v' => {
            let limits = input.limits();
            match Picture::decode(input.0, &limits) {
                Ok(picture) => output.picture(input.0, &picture),
                Err(error) => return format!("!{error}").into(),
            }
        }
        b'l' => match Table::open(bytes.into(), Limits::UNTRUSTED) {
            Ok(table) => {
                let names = table.names();
                output.line(format_args!("{} {names:?}", table.len()));
                for name in names.into_iter().chain(["K", "\u{212a}", "k", "", "\u{feff}a", "a\u{301}", "Å"]) {
                    let scaling = table.scaling(name).map_or("-".into(), |scaling| (scaling as u8).to_string());
                    output.line(format_args!("{name} {} {scaling}", table.contains(name)));
                    if let (Some(bytes), Some(picture)) = (table.picture_bytes(name), table.picture(name)) {
                        output.picture(bytes, &picture);
                    }
                }
            }
            Err(error) => return format!("!{error}").into(),
        },
        b'e' => {
            let pictures: Vec<_> = (0..9u8)
                .map(|size| Picture { dashes: (0..size).map(f32::from).collect(), ..Picture::default() }.encode())
                .collect();
            let entries = input.list(|input| {
                let length = input.u8().into();
                let name = std::str::from_utf8(input.take(length)).unwrap();
                let scaling = if input.u8() == 0 { Scaling::Vector } else { Scaling::Raster };
                Entry { name, scaling, picture: &pictures[usize::from(input.u8())] }
            });
            match table::encode(&entries) {
                Ok(bytes) => output.0.extend_from_slice(&bytes),
                Err(error) => return format!("!{error}").into(),
            }
        }
        _ => match table::scaling_of_svg(std::str::from_utf8(bytes).unwrap()) {
            Some(scaling) => write!(output.0, "{}", scaling as u8).unwrap(),
            None => output.0[0] = b'!',
        },
    }
    output.0
}

fn main() -> std::io::Result<()> {
    let mut files = std::env::args_os().skip(1);
    let cases = std::fs::read(files.next().unwrap())?;
    let (mut cases, mut output) = (Input(&cases), Vec::new());
    while !cases.0.is_empty() {
        let (kind, length) = (cases.u8(), cases.u32());
        let result = answer(kind, cases.take(length as usize));
        output.extend_from_slice(&(result.len() as u32).to_le_bytes());
        output.extend_from_slice(&result);
    }
    std::fs::write(files.next().unwrap(), output)
}
