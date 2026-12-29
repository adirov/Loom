use crate::geometry::Transform;
use crate::path::CLOSE;
use crate::vector_effect::{self, VectorEffect};
use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_nodes: usize,
    pub max_points: usize,
    pub max_stops: usize,
    pub max_depth: usize,
    pub max_gradients: usize,
    pub max_clips: usize,
    pub max_dash: usize,
    pub max_source_bytes: usize,
    pub max_use_depth: usize,
}

impl Limits {
    pub const APP: Self = Self {
        max_nodes: 50_000,
        max_points: 1_000_000,
        max_stops: 256,
        max_depth: 48,
        max_gradients: 4_096,
        max_clips: 4_096,
        max_dash: 32,
        max_source_bytes: 8 << 20,
        max_use_depth: 8,
    };
    pub const UNTRUSTED: Self = Self {
        max_nodes: 2_000,
        max_points: 40_000,
        max_stops: 32,
        max_depth: 24,
        max_gradients: 256,
        max_clips: 128,
        max_dash: 16,
        max_source_bytes: 256 << 10,
        max_use_depth: 4,
    };
    pub const SKIN_ICON: Self = Self {
        max_nodes: 256,
        max_points: 8_192,
        max_stops: 16,
        max_depth: 12,
        max_gradients: 16,
        max_clips: 16,
        max_dash: 8,
        max_source_bytes: 32 << 10,
        max_use_depth: 2,
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub message: Cow<'static, str>,
    pub offset: usize,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "loom decode error at {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, Default)]
pub struct Floats<'a>(Cow<'a, [[u8; 4]]>);

impl<'a> Floats<'a> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = f32> + ExactSizeIterator + Clone {
        self.0.iter().map(|bytes| f32::from_le_bytes(*bytes))
    }

    pub fn range(&self, start: usize, count: usize) -> Option<impl ExactSizeIterator<Item = f32> + Clone> {
        Some(self.0.get(start..start.checked_add(count)?)?.iter().map(|bytes| f32::from_le_bytes(*bytes)))
    }

    pub fn get(&self, index: usize) -> Option<f32> {
        self.0.get(index).map(|bytes| f32::from_le_bytes(*bytes))
    }

    pub fn bytes(&self) -> &[u8] {
        self.0.as_flattened()
    }

    pub fn from_values(values: &[[u8; 4]]) -> Floats<'_> {
        Floats(Cow::Borrowed(values))
    }

    pub fn push(&mut self, value: f32) {
        self.0.to_mut().push(value.to_le_bytes());
    }

    pub(crate) fn truncate(&mut self, count: usize) {
        match &mut self.0 {
            Cow::Borrowed(values) => *values = &values[..count],
            Cow::Owned(values) => values.truncate(count),
        }
    }
}

impl FromIterator<f32> for Floats<'_> {
    fn from_iter<Values: IntoIterator<Item = f32>>(values: Values) -> Self {
        Self(values.into_iter().map(f32::to_le_bytes).collect())
    }
}

impl PartialEq for Floats<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    None,
    Color(u32),
    Current,
    Gradient(i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub is_group: bool,
    pub is_even_odd: bool,
    pub cap: u8,
    pub join: u8,
    pub end: i32,
    pub transform: i32,
    pub opacity: f32,
    pub clip: i32,
    pub verb_start: i32,
    pub verb_count: i32,
    pub point_start: i32,
    pub fill: Paint,
    pub fill_opacity: f32,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    pub stroke_width: f32,
    pub miter: f32,
    pub dash_start: i32,
    pub dash_count: i32,
    pub dash_offset: f32,
    pub effect: i32,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            is_group: false,
            is_even_odd: false,
            cap: 0,
            join: 0,
            end: 0,
            transform: -1,
            opacity: 1.0,
            clip: -1,
            verb_start: 0,
            verb_count: 0,
            point_start: 0,
            fill: Paint::Color(0x0000_00ff),
            fill_opacity: 1.0,
            stroke: Paint::None,
            stroke_opacity: 1.0,
            stroke_width: 1.0,
            miter: 4.0,
            dash_start: 0,
            dash_count: 0,
            dash_offset: 0.0,
            effect: -1,
        }
    }
}

impl Node {
    pub fn is_stroked(&self) -> bool {
        self.stroke != Paint::None && self.stroke_width > 0.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub is_radial: bool,
    pub is_user_space: bool,
    pub spread: u8,
    pub transform: i32,
    pub coordinates: [f32; 6],
    pub stops: Vec<(f32, u32)>,
}

impl Gradient {
    pub fn coordinates(&self) -> &[f32] {
        &self.coordinates[..if self.is_radial { 6 } else { 4 }]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clip {
    pub is_user_space: bool,
    pub transform: i32,
    pub start: i32,
    pub end: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture<'a> {
    pub width: f32,
    pub height: f32,
    pub view_box: [f32; 4],
    pub align: u8,
    pub is_slice: bool,
    pub nodes: Cow<'a, [Node]>,
    pub clip_nodes: Cow<'a, [Node]>,
    pub verbs: Cow<'a, [u8]>,
    pub points: Floats<'a>,
    pub transforms: Floats<'a>,
    pub dashes: Floats<'a>,
    pub gradients: Cow<'a, [Gradient]>,
    pub clips: Cow<'a, [Clip]>,
    pub effects: Cow<'a, [VectorEffect]>,
}

impl Picture<'_> {
    pub fn into_owned(self) -> Picture<'static> {
        Picture {
            width: self.width,
            height: self.height,
            view_box: self.view_box,
            align: self.align,
            is_slice: self.is_slice,
            nodes: Cow::Owned(self.nodes.into_owned()),
            clip_nodes: Cow::Owned(self.clip_nodes.into_owned()),
            verbs: Cow::Owned(self.verbs.into_owned()),
            gradients: Cow::Owned(self.gradients.into_owned()),
            clips: Cow::Owned(self.clips.into_owned()),
            effects: Cow::Owned(self.effects.into_owned()),
            points: Floats(Cow::Owned(self.points.0.into_owned())),
            transforms: Floats(Cow::Owned(self.transforms.0.into_owned())),
            dashes: Floats(Cow::Owned(self.dashes.0.into_owned())),
        }
    }
}

impl Default for Picture<'_> {
    fn default() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
            view_box: [0.0; 4],
            align: 5,
            is_slice: false,
            nodes: Cow::default(),
            clip_nodes: Cow::default(),
            verbs: Cow::default(),
            points: Floats::default(),
            transforms: Floats::default(),
            dashes: Floats::default(),
            gradients: Cow::default(),
            clips: Cow::default(),
            effects: Cow::default(),
        }
    }
}

pub fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

pub fn word_digest(bytes: &[u8]) -> u64 {
    let (words, rest) = bytes.split_at(bytes.len() / 8 * 8);
    let step = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    rest.iter().fold(mixed(0xcbf2_9ce4_8422_2325, words), step)
}

fn is_place(value: f32) -> bool {
    value.abs() < 1e7
}

fn are_places(values: &Floats) -> bool {
    let (blocks, rest) = values.0.as_chunks::<64>();
    let is_block = |block: &[[u8; 4]]| block.iter().fold(true, |all, bytes| all & is_place(f32::from_le_bytes(*bytes)));
    blocks.iter().all(|block| is_block(block)) && is_block(rest)
}

fn check(is_right: bool, problem: &'static str) -> Result<(), &'static str> {
    if is_right { Ok(()) } else { Err(problem) }
}

impl<'a> Picture<'a> {
    pub fn point_count(&self) -> usize {
        self.points.len() / 2
    }

    pub fn transform(&self, index: i32) -> Transform {
        let start = usize::try_from(index).ok().and_then(|index| index.checked_mul(6));
        let Some(mut values) = start.and_then(|start| self.transforms.range(start, 6)) else {
            return Transform::IDENTITY;
        };
        let mut next = || values.next().map_or(0.0, f64::from);
        Transform { a: next(), b: next(), c: next(), d: next(), tx: next(), ty: next() }
    }

    pub fn validate(&self, limits: &Limits) -> Result<(), &'static str> {
        let transform_count = (self.transforms.len() / 6) as i32;
        check(
            self.view_box.iter().all(|value| is_place(*value)) && self.view_box[2] > 0.0 && self.view_box[3] > 0.0,
            "bad viewBox",
        )?;
        check([self.width, self.height].iter().all(|side| (0.0..=100_000.0).contains(side)), "bad size")?;
        check(self.align <= 9, "bad alignment")?;
        check(self.nodes.len() + self.clip_nodes.len() <= limits.max_nodes, "too many elements")?;
        check(
            self.point_count() <= limits.max_points
                && self.points.len().is_multiple_of(2)
                && self.verbs.len() <= limits.max_points * 2,
            "too many path points",
        )?;
        check(
            self.gradients.len() <= limits.max_gradients && self.clips.len() <= limits.max_clips,
            "too many paint servers",
        )?;
        check(
            self.transforms.len().is_multiple_of(6)
                && self.transforms.len() / 6 <= limits.max_nodes + limits.max_gradients + limits.max_clips,
            "bad transforms",
        )?;
        check(are_places(&self.points), "bad coordinate")?;
        check(are_places(&self.transforms), "bad transform")?;
        check(self.dashes.iter().all(|dash| (0.0..1e7).contains(&dash)), "bad dash")?;
        check(self.verbs.iter().fold(0, |most, verb| most.max(*verb)) <= CLOSE, "bad path verb")?;
        for gradient in self.gradients.iter() {
            check(gradient.coordinates().iter().all(|value| is_place(*value)), "bad gradient")?;
            check((2..=limits.max_stops).contains(&gradient.stops.len()), "bad gradient stops")?;
            let mut last = 0.0;
            for (offset, _) in &gradient.stops {
                check(*offset >= last && *offset <= 1.0, "bad gradient offset")?;
                last = *offset;
            }
            check(gradient.spread <= 2 && gradient.transform < transform_count, "bad gradient")?;
        }
        for clip in self.clips.iter() {
            check(
                clip.start >= 0
                    && clip.start <= clip.end
                    && clip.end as usize <= self.clip_nodes.len()
                    && clip.transform < transform_count,
                "bad clip",
            )?;
        }
        check(self.effects.len() <= limits.max_clips && self.effects.iter().all(VectorEffect::is_valid), "bad effect")?;
        let mut verb_budget = limits.max_points * 2;
        self.check_nodes(&self.clip_nodes, false, limits, &mut verb_budget)?;
        self.check_nodes(&self.nodes, true, limits, &mut verb_budget)
    }

    fn check_nodes(
        &self,
        list: &[Node],
        is_nested: bool,
        limits: &Limits,
        verb_budget: &mut usize,
    ) -> Result<(), &'static str> {
        let transform_count = (self.transforms.len() / 6) as i32;
        let is_paint =
            |paint| !matches!(paint, Paint::Gradient(index) if !(0..self.gradients.len() as i32).contains(&index));
        let mut ends = Vec::new();
        for (index, node) in (0i32..).zip(list) {
            while ends.last().is_some_and(|last| *last <= index) {
                ends.pop();
            }
            check(node.transform < transform_count && (0.0..=1.0).contains(&node.opacity), "bad node")?;
            check(node.clip < self.clips.len() as i32 && (is_nested || node.clip < 0), "bad clip reference")?;
            check(
                node.effect < self.effects.len() as i32 && (node.is_group || node.effect < 0),
                "bad effect reference",
            )?;
            if node.is_group {
                let outer = ends.last().copied().unwrap_or(list.len() as i32);
                check(is_nested && node.end > index && node.end <= outer, "bad group")?;
                ends.push(node.end);
                check(ends.len() <= limits.max_depth, "drawing nested too deeply")?;
                continue;
            }
            check(node.end == index + 1, "bad shape")?;
            let is_range = node.verb_start >= 0 && node.verb_count >= 0 && node.point_start >= 0;
            let verbs = is_range
                .then(|| self.verbs.get(node.verb_start as usize..node.verb_start as usize + node.verb_count as usize))
                .flatten()
                .ok_or("bad path range")?;
            *verb_budget = verb_budget.checked_sub(verbs.len()).ok_or("too many path references")?;
            check(matches!(verbs.first(), None | Some(&crate::path::MOVE)), "path must start with a move")?;
            let need: usize = verbs
                .chunks(64)
                .map(|block| {
                    usize::from(block.iter().map(|verb| if *verb >= CLOSE { 0 } else { (*verb).max(1) }).sum::<u8>())
                })
                .sum();
            check(node.point_start as usize + need * 2 <= self.points.len(), "path past its points")?;
            check(is_paint(node.fill) && is_paint(node.stroke), "bad paint reference")?;
            check(
                node.fill_opacity.is_finite()
                    && node.stroke_opacity.is_finite()
                    && (0.0..1e6).contains(&node.stroke_width)
                    && (1.0..1e4).contains(&node.miter)
                    && is_place(node.dash_offset),
                "bad stroke",
            )?;
            check(node.cap <= 2 && node.join <= 2, "bad stroke style")?;
            check(
                node.dash_start >= 0
                    && node.dash_count >= 0
                    && node.dash_count as usize <= limits.max_dash
                    && node.dash_start as usize + node.dash_count as usize <= self.dashes.len(),
                "bad dash range",
            )?;
        }
        Ok(())
    }

    pub fn encode(&self) -> Vec<u8> {
        let floats = self.points.len() + self.transforms.len() + self.dashes.len();
        let nodes = self.nodes.len() + self.clip_nodes.len();
        let output = Vec::with_capacity(64 + self.verbs.len() + floats * 4 + nodes * 32);
        self.write(self.clip_nodes.iter().copied(), self.nodes.iter().copied(), output)
    }

    pub fn encode_nodes<Nodes>(&self, clip_nodes: Nodes, nodes: Nodes, output: &mut [u8]) -> usize
    where
        Nodes: ExactSizeIterator<Item = Node> + Clone,
    {
        self.write(clip_nodes, nodes, Filled { output, at: 0 }).at
    }

    pub fn measure_nodes<Nodes>(&self, clip_nodes: Nodes, nodes: Nodes) -> (usize, u64)
    where
        Nodes: ExactSizeIterator<Item = Node> + Clone,
    {
        self.write(clip_nodes, nodes, Digest::default()).finish()
    }

    fn write<Nodes, Output>(&self, clip_nodes: Nodes, nodes: Nodes, output: Output) -> Output
    where
        Nodes: ExactSizeIterator<Item = Node> + Clone,
        Output: Sink,
    {
        let mut writer = Writer(output);
        writer.byte(0);
        for value in [self.width, self.height].iter().chain(&self.view_box) {
            writer.float(*value);
        }
        writer.byte(self.align);
        writer.byte(self.is_slice.into());
        writer.count(self.verbs.len());
        writer.0.put(&self.verbs);
        writer.floats(&self.points);
        writer.floats(&self.transforms);
        if self.effects.is_empty() {
            writer.floats(&self.dashes);
        } else {
            writer.floats(&self.dashes.iter().chain(vector_effect::pack(&self.effects, nodes.clone())).collect());
        }
        writer.count(self.gradients.len());
        for gradient in self.gradients.iter() {
            let flags = u8::from(gradient.is_radial) | u8::from(gradient.is_user_space) << 1;
            writer.byte(flags | gradient.spread << 2);
            writer.reference(gradient.transform);
            for value in gradient.coordinates() {
                writer.float(*value);
            }
            writer.count(gradient.stops.len());
            for (offset, color) in &gradient.stops {
                writer.float(*offset);
                writer.0.put(&color.to_be_bytes());
            }
        }
        writer.count(self.clips.len());
        for clip in self.clips.iter() {
            writer.byte(clip.is_user_space.into());
            writer.reference(clip.transform);
            writer.index(clip.start);
            writer.index(clip.end);
        }
        writer.nodes(clip_nodes);
        writer.nodes(nodes);
        writer.0
    }

    pub fn decode(bytes: &'a [u8], limits: &Limits) -> Result<Self, Error> {
        let mut at = 0;
        let picture = Self::read(bytes, &mut at, limits)?;
        if at == bytes.len() { Ok(picture) } else { Err(Error { message: "trailing bytes".into(), offset: at }) }
    }

    pub fn read(bytes: &'a [u8], at: &mut usize, limits: &Limits) -> Result<Self, Error> {
        let picture = Self::read_unchecked(bytes, at, limits)?;
        match picture.validate(limits) {
            Ok(()) => Ok(picture),
            Err(problem) => Err(Error { message: format!("vector: {problem}").into(), offset: *at }),
        }
    }

    pub fn read_unchecked(bytes: &'a [u8], at: &mut usize, limits: &Limits) -> Result<Self, Error> {
        let mut reader = Reader { bytes, at: *at };
        let picture = reader.picture(limits)?;
        *at = reader.at;
        Ok(picture)
    }

    pub fn paint_server_words(bytes: &[u8], at: usize, limits: &Limits, mut put: impl FnMut(u32)) -> Result<(), Error> {
        let mut reader = Reader { bytes, at };
        reader.floats(limits.max_nodes * limits.max_dash)?;
        for _ in 0..reader.count(limits.max_gradients)? {
            let gradient = reader.gradient()?;
            let count = reader.count(limits.max_stops)?;
            let flags = u32::from(gradient.is_radial) | u32::from(gradient.is_user_space) << 1;
            put(flags | u32::from(gradient.spread) << 2);
            put(gradient.transform as u32);
            put(count as u32);
            for value in gradient.coordinates() {
                put(value.to_bits());
            }
            for _ in 0..count {
                let (offset, color) = reader.stop()?;
                put(offset.to_bits());
                put(color);
            }
        }
        for _ in 0..reader.count(limits.max_clips)? {
            let clip = reader.clip(limits)?;
            put(clip.is_user_space.into());
            put(clip.transform as u32);
            put(clip.start as u32);
            put(clip.end as u32);
        }
        Ok(())
    }
}

pub(crate) struct Kept {
    sides: [f32; 2],
    view_box: [f32; 4],
    align: u8,
    is_slice: bool,
    lists: [Range<u32>; 4],
    nodes: Box<[Node]>,
    clip_nodes: Box<[Node]>,
    gradients: Box<[Gradient]>,
    clips: Box<[Clip]>,
    effects: Box<[VectorEffect]>,
}

impl Kept {
    pub(crate) fn new(picture: Picture, bytes: &[u8]) -> Self {
        let place = |list: &[u8]| {
            let start = list.as_ptr().addr() - bytes.as_ptr().addr();
            start as u32..(start + list.len()) as u32
        };
        Self {
            sides: [picture.width, picture.height],
            view_box: picture.view_box,
            align: picture.align,
            is_slice: picture.is_slice,
            lists: [
                place(&picture.verbs),
                place(picture.points.bytes()),
                place(picture.transforms.bytes()),
                place(picture.dashes.bytes()),
            ],
            nodes: picture.nodes.into(),
            clip_nodes: picture.clip_nodes.into(),
            gradients: picture.gradients.into(),
            clips: picture.clips.into(),
            effects: picture.effects.into(),
        }
    }

    pub(crate) fn picture<'a>(&'a self, bytes: &'a [u8]) -> Picture<'a> {
        let list = |place: usize| &bytes[self.lists[place].start as usize..self.lists[place].end as usize];
        let floats = |place| Floats(Cow::Borrowed(list(place).as_chunks().0));
        Picture {
            width: self.sides[0],
            height: self.sides[1],
            view_box: self.view_box,
            align: self.align,
            is_slice: self.is_slice,
            nodes: Cow::Borrowed(&self.nodes),
            clip_nodes: Cow::Borrowed(&self.clip_nodes),
            verbs: Cow::Borrowed(list(0)),
            points: floats(1),
            transforms: floats(2),
            dashes: floats(3),
            gradients: Cow::Borrowed(&self.gradients),
            clips: Cow::Borrowed(&self.clips),
            effects: Cow::Borrowed(&self.effects),
        }
    }
}

trait Sink {
    fn put(&mut self, bytes: &[u8]);
}

impl Sink for Vec<u8> {
    #[inline]
    fn put(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}

struct Filled<'a> {
    output: &'a mut [u8],
    at: usize,
}

impl Sink for Filled<'_> {
    #[inline]
    fn put(&mut self, bytes: &[u8]) {
        let end = self.at + bytes.len();
        if let Some(place) = self.output.get_mut(self.at..end) {
            place.copy_from_slice(bytes);
        }
        self.at = end;
    }
}

struct Digest {
    length: usize,
    hash: u64,
    kept: [u8; 256],
    at: usize,
}

impl Default for Digest {
    fn default() -> Self {
        Self { length: 0, hash: 0xcbf2_9ce4_8422_2325, kept: [0; 256], at: 0 }
    }
}

impl Digest {
    fn finish(mut self) -> (usize, u64) {
        self.flush();
        let step = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        (self.length, self.kept[..self.at].iter().fold(self.hash, step))
    }

    fn flush(&mut self) {
        let end = self.at / 8 * 8;
        self.hash = mixed(self.hash, &self.kept[..end]);
        self.kept.copy_within(end..self.at, 0);
        self.at -= end;
    }

    #[cold]
    fn long<'a>(&mut self, bytes: &'a [u8]) -> &'a [u8] {
        self.flush();
        let (first, bytes) = bytes.split_at(((8 - self.at) % 8).min(bytes.len()));
        self.put(first);
        self.flush();
        let (words, rest) = bytes.split_at(bytes.len() / 8 * 8);
        self.hash = mixed(self.hash, words);
        self.length += words.len();
        rest
    }
}

fn mixed(hash: u64, bytes: &[u8]) -> u64 {
    bytes.as_chunks().0.iter().fold(hash, |hash, word| {
        let hash = (hash ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        hash ^ hash >> 32
    })
}

impl Sink for Digest {
    #[inline]
    fn put(&mut self, bytes: &[u8]) {
        let bytes = if self.at + bytes.len() > self.kept.len() { self.long(bytes) } else { bytes };
        self.kept[self.at..][..bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
        self.length += bytes.len();
    }
}

struct Writer<Output>(Output);

impl<Output: Sink> Writer<Output> {
    fn byte(&mut self, value: u8) {
        self.0.put(&[value]);
    }

    fn count(&mut self, value: usize) {
        let mut value = value;
        while value >= 0x80 {
            self.byte(value as u8 | 0x80);
            value >>= 7;
        }
        self.byte(value as u8);
    }

    fn index(&mut self, value: i32) {
        self.count(value.max(0) as usize);
    }

    fn reference(&mut self, value: i32) {
        self.count((i64::from(value) + 1).max(0) as usize);
    }

    fn float(&mut self, value: f32) {
        self.0.put(&value.to_le_bytes());
    }

    fn floats(&mut self, values: &Floats) {
        self.count(values.len());
        self.0.put(values.bytes());
    }

    fn paint(&mut self, paint: Paint) {
        match paint {
            Paint::None => self.byte(0),
            Paint::Color(color) => {
                self.byte(1);
                self.0.put(&color.to_be_bytes());
            }
            Paint::Current => self.byte(2),
            Paint::Gradient(index) => {
                self.byte(3);
                self.index(index);
            }
        }
    }

    fn nodes(&mut self, nodes: impl ExactSizeIterator<Item = Node>) {
        self.count(nodes.len());
        for (index, node) in (0i64..).zip(nodes) {
            self.byte(u8::from(node.is_group) | u8::from(node.is_even_odd) << 1);
            self.reference(node.transform);
            self.float(node.opacity);
            self.reference(node.clip);
            if node.is_group {
                self.count((i64::from(node.end) - index).max(0) as usize);
                continue;
            }
            self.index(node.verb_start);
            self.index(node.verb_count);
            self.index(node.point_start);
            self.paint(node.fill);
            self.float(node.fill_opacity);
            self.paint(node.stroke);
            if node.stroke == Paint::None {
                continue;
            }
            self.float(node.stroke_opacity);
            self.float(node.stroke_width);
            self.byte(node.cap | node.join << 4);
            self.float(node.miter);
            self.index(node.dash_start);
            self.index(node.dash_count);
            self.float(node.dash_offset);
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    #[cold]
    fn fail<Value>(&self, message: impl Into<Cow<'static, str>>) -> Result<Value, Error> {
        Err(Error { message: message.into(), offset: self.at })
    }

    #[inline(always)]
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        match self.bytes.get(self.at..).and_then(|rest| rest.first_chunk()) {
            Some(bytes) => {
                self.at += N;
                Ok(*bytes)
            }
            None => self.fail("unexpected end"),
        }
    }

    #[inline(always)]
    fn byte(&mut self) -> Result<u8, Error> {
        self.array().map(|[byte]| byte)
    }

    #[inline(always)]
    fn float(&mut self) -> Result<f32, Error> {
        self.array().map(f32::from_le_bytes)
    }

    #[inline(always)]
    fn color(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_be_bytes)
    }

    #[inline(always)]
    fn count(&mut self, max: usize) -> Result<usize, Error> {
        let value = match self.bytes.get(self.at) {
            Some(byte) if *byte < 0x80 => {
                self.at += 1;
                u64::from(*byte)
            }
            _ => self.long_count()?,
        };
        if value <= max as u64 { Ok(value as usize) } else { self.fail(format!("value {value} over limit {max}")) }
    }

    #[inline(never)]
    fn long_count(&mut self) -> Result<u64, Error> {
        let (mut result, mut shift) = (0, 0);
        loop {
            let byte = self.byte()?;
            if shift == 63 && byte > 1 {
                return self.fail("varint overflow");
            }
            result |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
            if shift > 63 {
                return self.fail("varint too long");
            }
        }
    }

    #[inline(always)]
    fn index(&mut self) -> Result<i32, Error> {
        self.count(i32::MAX as usize).map(|value| value as i32)
    }

    #[inline(always)]
    fn reference(&mut self) -> Result<i32, Error> {
        self.index().map(|value| value - 1)
    }

    fn floats(&mut self, max: usize) -> Result<Floats<'a>, Error> {
        let count = self.count(max)?;
        match self.bytes[self.at..].as_chunks().0.get(..count) {
            Some(values) => {
                self.at += count * 4;
                Ok(Floats(Cow::Borrowed(values)))
            }
            None => self.fail("floats past end"),
        }
    }

    fn picture(&mut self, limits: &Limits) -> Result<Picture<'a>, Error> {
        if self.byte()? != 0 {
            return self.fail("unknown vector format");
        }
        let mut picture = Picture {
            width: self.float()?,
            height: self.float()?,
            view_box: [self.float()?, self.float()?, self.float()?, self.float()?],
            align: self.byte()?,
            is_slice: self.byte()? != 0,
            ..Picture::default()
        };
        let count = self.count(limits.max_points * 2)?;
        let Some(verbs) = self.bytes[self.at..].get(..count) else {
            return self.fail("verbs past end");
        };
        self.at += count;
        picture.verbs = Cow::Borrowed(verbs);
        picture.points = self.floats(limits.max_points * 2)?;
        picture.transforms = self.floats((limits.max_nodes + limits.max_gradients + limits.max_clips) * 6)?;
        picture.dashes = self.floats(limits.max_nodes * limits.max_dash)?;
        self.paint_servers(&mut picture, limits)?;
        picture.clip_nodes = self.nodes(limits)?.into();
        picture.nodes = self.nodes(limits)?.into();
        vector_effect::unpack(&mut picture);
        Ok(picture)
    }

    fn paint_servers(&mut self, picture: &mut Picture, limits: &Limits) -> Result<(), Error> {
        for _ in 0..self.count(limits.max_gradients)? {
            let mut gradient = self.gradient()?;
            let count = self.count(limits.max_stops)?;
            gradient.stops.reserve_exact(count.min((self.bytes.len() - self.at) / 8));
            for _ in 0..count {
                gradient.stops.push(self.stop()?);
            }
            picture.gradients.to_mut().push(gradient);
        }
        for _ in 0..self.count(limits.max_clips)? {
            let clip = self.clip(limits)?;
            picture.clips.to_mut().push(clip);
        }
        Ok(())
    }

    fn gradient(&mut self) -> Result<Gradient, Error> {
        let flags = self.byte()?;
        let mut gradient = Gradient {
            is_radial: flags & 1 != 0,
            is_user_space: flags & 2 != 0,
            spread: flags >> 2,
            transform: self.reference()?,
            coordinates: [0.0; 6],
            stops: Vec::new(),
        };
        for place in 0..gradient.coordinates().len() {
            gradient.coordinates[place] = self.float()?;
        }
        Ok(gradient)
    }

    fn stop(&mut self) -> Result<(f32, u32), Error> {
        Ok((self.float()?, self.color()?))
    }

    fn clip(&mut self, limits: &Limits) -> Result<Clip, Error> {
        Ok(Clip {
            is_user_space: self.byte()? != 0,
            transform: self.reference()?,
            start: self.count(limits.max_nodes)? as i32,
            end: self.count(limits.max_nodes)? as i32,
        })
    }

    fn nodes(&mut self, limits: &Limits) -> Result<Vec<Node>, Error> {
        let count = self.count(limits.max_nodes)?;
        let mut nodes = Vec::with_capacity(count.min((self.bytes.len() - self.at) / 8));
        for index in 0..count as i32 {
            let flags = self.byte()?;
            if flags & !3 != 0 {
                return self.fail("bad vector node");
            }
            let mut node = Node {
                is_group: flags & 1 != 0,
                is_even_odd: flags & 2 != 0,
                transform: self.reference()?,
                opacity: self.float()?,
                clip: self.reference()?,
                end: index + 1,
                ..Node::default()
            };
            if node.is_group {
                node.end = index + self.count(limits.max_nodes)? as i32;
                nodes.push(node);
                continue;
            }
            node.verb_start = self.index()?;
            node.verb_count = self.index()?;
            node.point_start = self.index()?;
            node.fill = self.paint()?;
            node.fill_opacity = self.float()?;
            node.stroke = self.paint()?;
            if node.stroke != Paint::None {
                node.stroke_opacity = self.float()?;
                node.stroke_width = self.float()?;
                let style = self.byte()?;
                node.cap = style & 0xf;
                node.join = style >> 4;
                node.miter = self.float()?;
                node.dash_start = self.index()?;
                node.dash_count = self.index()?;
                node.dash_offset = self.float()?;
            }
            nodes.push(node);
        }
        Ok(nodes)
    }

    fn paint(&mut self) -> Result<Paint, Error> {
        match self.byte()? {
            0 => Ok(Paint::None),
            1 => self.color().map(Paint::Color),
            2 => Ok(Paint::Current),
            3 => self.index().map(Paint::Gradient),
            _ => self.fail("bad paint"),
        }
    }
}
