use super::effects::Fields;
use super::motion::FRAME;
use super::scene::{Pen, Scene, SceneGradient, Shell, Step, axial, stretched};
use super::theme::{Ink, Rgba, Theme};
use crate::identity::InstanceId;
use crate::model::{Frame, TableRange, Value};
use crate::values::Result;
use loom_animation_clock::snapping_bezier;
use std::sync::{Arc, Mutex};

const PLACES: [[f64; 2]; 8] =
    [[0.80, 0.10], [0.60, 0.20], [0.35, 0.25], [0.25, 0.60], [0.20, 0.90], [0.40, 0.80], [0.65, 0.75], [0.75, 0.40]];
const SIDE: f64 = 16.0;
const LONGEST: f64 = 60.0;
const WIDEST: f64 = 16384.0;
const MOST_TILES: usize = 256;

type Places = [[f64; 2]; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Canvas {
    Own,
    Screen,
    Fixed([f64; 2]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wallpaper {
    colors: Option<Vec<Ink>>,
    pattern: Arc<str>,
    pattern_size: Option<[f64; 2]>,
    phase: Option<i64>,
    duration: f64,
    rotation: f64,
    intensity: f64,
    invert: Option<bool>,
    canvas: Canvas,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum HostWallpaper {
    #[default]
    Plain,
    Color(Rgba),
    Gradient { colors: Vec<Rgba>, rotation: f64 },
    Pattern { size: [f64; 2], colors: Vec<Rgba>, intensity: f64, rotation: f64 },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub name: Option<Arc<str>>,
    pub size: Option<[f64; 2]>,
    pub tiled: bool,
    pub blends: bool,
    pub opacity: f64,
    pub from_bottom: bool,
}

impl Pattern {
    pub fn tiles(&self, picture: [f64; 2], frame: Frame) -> Vec<Frame> {
        let mut tiles = tiles([frame.width, frame.height], self.size.unwrap_or(picture), self.tiled);
        for tile in &mut tiles {
            let y = if self.from_bottom { frame.height - (tile.y + tile.height) } else { tile.y };
            (tile.x, tile.y) = (frame.x + tile.x, frame.y + y);
        }
        tiles
    }
}

fn tiles(bounds: [f64; 2], picture: [f64; 2], tiled: bool) -> Vec<Frame> {
    let (width, height) = (bounds[0], bounds[1].max(500.0));
    if !(picture[0] > 0.0 && picture[1] > 0.0 && width > 0.0) {
        return Vec::new();
    }
    let (across, down) = (width / picture[0].max(1.0), height / picture[1].max(1.0));
    let fits = across.min(down);
    let tile = [(picture[0] * fits).floor(), (picture[1] * fits).floor()];
    if !(tiled && tile[0] > 0.0 && tile[0] < width) {
        let fills = across.max(down);
        let [w, h] = [(picture[0] * fills).ceil(), (picture[1] * fills).ceil()];
        return vec![Frame { x: ((width - w) / 2.0).round(), y: ((height - h) / 2.0).round(), width: w, height: h }];
    }
    let mut found = Vec::new();
    let mut x = 0.0;
    while x < width && found.len() < MOST_TILES {
        found.push(Frame { x, y: (height - tile[1]) / 2.0, width: tile[0], height: tile[1] });
        x += tile[0];
    }
    found
}

fn places(phase: i64) -> Places {
    let first = phase.rem_euclid(8) as usize;
    std::array::from_fn(|at| PLACES[(2 * at + first) % 8])
}

fn picture_size(size: [f64; 2]) -> [f64; 2] {
    let [mut width, mut height] = size;
    if width > SIDE {
        (width, height) = (SIDE, (height * SIDE / width.max(1.0)).ceil());
    }
    if height > SIDE {
        (width, height) = ((width * SIDE / height.max(1.0)).ceil(), SIDE);
    }
    [width.floor(), height.floor()]
}

fn ends(size: [f64; 2], rotation: f64) -> ([f64; 2], [f64; 2]) {
    let upright = ([0.5, 1.0], [0.5, 0.0]);
    if !rotation.is_finite() {
        return upright;
    }
    let angle = rotation * std::f64::consts::PI / 180.0;
    let whole = size.iter().all(|side| side.is_finite() && *side > 0.0);
    let aspect = if whole { size[0] / size[1] } else { 1.0 };
    let (x, y) = (aspect * angle.sin(), angle.cos());
    let length = x * x + y * y;
    if !(length.is_finite() && length > 0.0) {
        return upright;
    }
    let (dx, dy) = (x / length / 2.0, y / length / 2.0);
    ([0.5 - dx, 0.5 + dy], [0.5 + dx, 0.5 - dy])
}

fn steps(duration: f64) -> usize {
    if !(duration.is_finite() && duration > 0.0) {
        return 0;
    }
    match (duration * 30.0).min(3600.0) as usize {
        0 | 1 => 0,
        steps => steps,
    }
}

fn step(at: usize, steps: usize) -> f64 {
    let last = (steps - 1) as f64;
    let eased = snapping_bezier(0.23, 1.0, 0.32, 1.0, at as f64 / last);
    ((eased * steps as f64).trunc() / last).min(1.0)
}

fn blended(from: Places, to: Places, by: f64) -> Places {
    let blend = |a: f64, b: f64| a * (1.0 - by) + b * by;
    std::array::from_fn(|at| [blend(from[at][0], to[at][0]), blend(from[at][1], to[at][1])])
}

fn texel(x: f32, y: f32, points: &[([f32; 2], [f32; 3])]) -> [u8; 4] {
    let (across, down) = (x - 0.5, y - 0.5);
    let swirl = 0.35 * (across * across + down * down).sqrt();
    let (sin, cos) = (swirl * swirl * 0.8 * 8.0).sin_cos();
    let x = (0.5 + across * cos - down * sin).clamp(0.0, 1.0);
    let y = (0.5 + across * sin + down * cos).clamp(0.0, 1.0);
    let (mut sum, mut color) = (0.0f32, [0.0f32; 3]);
    for (place, ink) in points {
        let (dx, dy) = (x - place[0], y - place[1]);
        let near = (0.92 - (dx * dx + dy * dy).sqrt()).max(0.0);
        let weight = near * near * near;
        sum += weight;
        for (color, ink) in color.iter_mut().zip(ink) {
            *color += weight * ink;
        }
    }
    let sum = if sum == 0.0 { 1.0 } else { sum };
    let [red, green, blue] = color.map(|value| (value / sum * 255.0).min(255.0) as u8);
    [blue, green, red, 0xff]
}

const PICTURE_CACHE_LIMIT: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
struct PictureKey {
    size: [u32; 2],
    count: u8,
    colors: [[u32; 3]; 4],
    places: [[u64; 2]; 4],
}

impl PictureKey {
    fn new(size: [f64; 2], colors: &[[f32; 3]], places: Places) -> Self {
        let count = colors.len().min(4);
        let mut packed = [[0u32; 3]; 4];
        for (dst, src) in packed.iter_mut().zip(colors.iter().take(count)) {
            *dst = [src[0].to_bits(), src[1].to_bits(), src[2].to_bits()];
        }
        Self {
            size: [size[0] as u32, size[1] as u32],
            count: count as u8,
            colors: packed,
            places: places.map(|pair| [pair[0].to_bits(), pair[1].to_bits()]),
        }
    }
}

static PICTURE_CACHE: Mutex<Vec<(PictureKey, Arc<Pixels>)>> = Mutex::new(Vec::new());

fn picture(size: [f64; 2], colors: &[[f32; 3]], places: Places) -> Pixels {
    let (width, height) = (size[0] as usize, size[1] as usize);
    let count = colors.len().min(4);
    let mut points = [([0.0f32; 2], [0.0f32; 3]); 4];
    for i in 0..count {
        points[i] = ([places[i][0] as f32, (1.0 - places[i][1]) as f32], colors[i]);
    }
    let points = &points[..count];
    let mut bgra = Vec::with_capacity((width + 2) * (height + 2) * 4);
    for y in 0..height + 2 {
        if y == 1 || y > height {
            let from = bgra.len().saturating_sub((width + 2) * 4);
            bgra.extend_from_within(from..);
            continue;
        }
        let down = y.saturating_sub(1) as f32 / height as f32;
        let start = bgra.len();
        for x in 0..width {
            let color = texel(x as f32 / width as f32, down, points);
            bgra.extend(color);
            if x == 0 {
                bgra.extend(color);
            }
        }
        bgra.extend_from_within(start + width * 4..);
    }
    Pixels { width: width as u32 + 2, height: height as u32 + 2, bgra }
}

fn cached_picture(size: [f64; 2], colors: &[[f32; 3]], places: Places) -> Arc<Pixels> {
    let key = PictureKey::new(size, colors, places);
    if let Ok(mut cache) = PICTURE_CACHE.lock()
        && let Some(pos) = cache.iter().position(|(cached, _)| *cached == key)
    {
        let last = cache.len() - 1;
        if pos != last {
            let entry = cache.remove(pos);
            let out = entry.1.clone();
            cache.push(entry);
            return out;
        }
        return cache[pos].1.clone();
    }
    let made = Arc::new(picture(size, colors, places));
    if let Ok(mut cache) = PICTURE_CACHE.lock() {
        if let Some(pos) = cache.iter().position(|(cached, _)| *cached == key) {
            return cache[pos].1.clone();
        }
        if cache.len() >= PICTURE_CACHE_LIMIT {
            cache.remove(0);
        }
        cache.push((key, made.clone()));
    }
    made
}

struct Turning {
    started: f64,
    duration: f64,
    from: Places,
    steps: usize,
}

pub(super) struct Turns {
    colors: Vec<[f32; 3]>,
    size: [f64; 2],
    phase: i64,
    turning: Option<Turning>,
    shown: Option<(f64, Arc<Pixels>)>,
    pub drawn: bool,
}

impl Default for Turns {
    fn default() -> Self {
        Self { colors: Vec::new(), size: [0.0; 2], phase: 0, turning: None, shown: None, drawn: true }
    }
}

impl Turns {
    fn progress(&mut self, time: f64) -> f64 {
        let Some(turning) = &self.turning else { return 1.0 };
        let place = (time - turning.started).max(0.0) / turning.duration;
        if !(place < 1.0) {
            self.turning = None;
            return 1.0;
        }
        let index = place * (turning.steps - 1) as f64;
        let low = index as usize;
        let (from, to) = (step(low, turning.steps), step((low + 1).min(turning.steps - 1), turning.steps));
        from + (to - from) * (index - low as f64)
    }

    fn places(&self, by: f64) -> Places {
        let end = places(self.phase);
        self.turning.as_ref().map_or(end, |turning| blended(turning.from, end, by))
    }

    fn picture(&mut self, colors: &[[f32; 3]], phase: i64, duration: f64, frame: [f64; 2], time: Option<f64>) -> Option<(Arc<Pixels>, bool)> {
        let size = picture_size(frame);
        if !(size[0] > 0.0 && size[1] > 0.0) {
            return None;
        }
        if time.is_none() {
            self.turning = None;
        }
        let now = time.unwrap_or(0.0);
        let mut progress = self.progress(now);
        if colors != self.colors || size != self.size && self.turning.is_none() {
            self.colors.clear();
            self.colors.extend_from_slice(colors);
            (self.phase, self.turning, self.shown) = (phase, None, None);
            progress = 1.0;
        } else if phase != self.phase {
            let from = self.places(progress);
            let moves = time.is_some() && duration.is_finite() && duration > 0.001;
            let duration = duration.min(LONGEST);
            let steps = if moves { steps(duration) } else { 0 };
            self.turning = (steps > 0).then_some(Turning { started: now, duration, from, steps });
            (self.phase, self.shown) = (phase, None);
            progress = if steps > 0 { step(0, steps) } else { 1.0 };
        }
        if size != self.size {
            (self.size, self.shown) = (size, None);
        }
        let moves = self.turning.is_some();
        if let Some((by, shown)) = &self.shown
            && *by == progress
        {
            return Some((shown.clone(), moves));
        }
        let made = cached_picture(size, colors, self.places(progress));
        self.shown = Some((progress, made.clone()));
        Some((made, moves))
    }
}

fn opaque([red, green, blue, _]: Rgba) -> Rgba {
    [red, green, blue, 1.0]
}

impl Wallpaper {
    pub(crate) fn reads_theme(&self) -> bool { self.colors.is_none() }

    fn phase(&self, theme_phase: i64) -> i64 {
        self.phase.unwrap_or(if self.reads_theme() { theme_phase } else { 0 })
    }

    pub(super) fn read(fields: &Fields<'_>, theme: &mut Theme, longest: f64) -> Result<Option<Self>> {
        let pattern: Arc<str> = fields.input("pattern")?.text().unwrap_or("").into();
        let colors = match fields.find("colors")? {
            None | Some(Value::Null) => None,
            Some(Value::List(list)) => {
                let list = fields.values.list(list)?;
                Some(list.iter().map(|&color| fields.ink(color, theme)).collect::<Result<Vec<_>>>()?)
            }
            Some(_) => Some(Vec::new()),
        };
        if colors.as_ref().is_some_and(Vec::is_empty) && pattern.is_empty() {
            return Ok(None);
        }
        let pattern_size = match fields.list("patternSize")? {
            Some(&[width, height]) => Some([fields.coordinate(width)?, fields.coordinate(height)?]),
            _ => None,
        };
        let canvas = match (fields.input("canvas")?.text(), fields.list("canvas")?) {
            (Some("screen"), _) => Canvas::Screen,
            (_, Some(&[width, height])) => {
                let sides = [width, height].map(|side| fields.values.double(side).unwrap_or(0.0));
                let fits = sides.iter().all(|side| side.is_finite() && *side > 0.0);
                if fits { Canvas::Fixed(sides.map(|side| side.min(WIDEST))) } else { Canvas::Own }
            }
            _ => Canvas::Own,
        };
        Ok(Some(Self {
            colors,
            pattern,
            pattern_size,
            phase: fields.input("phase")?.int(),
            duration: match fields.input("duration")?.double() {
                Some(duration) if duration.is_nan() => duration,
                duration => duration.unwrap_or(0.5).min(longest),
            },
            rotation: fields.length("rotation")?.unwrap_or(0.0),
            intensity: fields.length("intensity")?.unwrap_or(50.0),
            invert: match fields.input("invert")? {
                crate::layout::style::Input::Null => None,
                invert => Some(invert.truthy()),
            },
            canvas,
        }))
    }

    pub(super) fn draw(&self, theme: &Theme, host: &(HostWallpaper, i64), id: InstanceId, shell: Shell, time: Option<f64>, pen: &mut Pen<'_>) {
        let own = |inks: &[Ink]| inks.iter().map(|&ink| theme.color(ink, "clear")).collect::<Vec<_>>();
        let plain = (self.rotation, self.intensity);
        let (colors, (rotation, intensity), size) = match (&self.colors, &host.0) {
            (Some(inks), _) => (own(inks), plain, None),
            (None, HostWallpaper::Plain) => (vec![theme.color_or(Ink::NONE, "card", "background")], plain, None),
            (None, HostWallpaper::Color(color)) => (vec![*color], plain, None),
            (None, HostWallpaper::Gradient { colors, rotation }) => (colors.clone(), (*rotation, self.intensity), None),
            (None, HostWallpaper::Pattern { size, colors, intensity, rotation }) => {
                (colors.clone(), (*rotation, *intensity), Some(*size))
            }
        };
        let bounds = shell.frame;
        let [width, height] = match self.canvas {
            Canvas::Own => [bounds.width, bounds.height],
            Canvas::Screen => pen.screen(),
            Canvas::Fixed(sides) => sides,
        };
        let frame = Frame { width, height, ..bounds };
        let seen = Frame { width: width.min(bounds.width), height: height.min(bounds.height), ..bounds };
        if !(seen.width > 0.0 && seen.height > 0.0) {
            return;
        }
        let shell = Shell { frame: seen, ..shell };
        match colors[..] {
            [] => {}
            [color] => pen.put(Step::Fill { shell, color: opaque(color) }),
            [top, bottom] => {
                let spot = |unit: [f64; 2]| [unit[0] * width, unit[1] * height];
                let (from, to) = ends([width, height], rotation);
                let from = spot(from);
                let to = stretched(from, spot(to), [width, height]);
                let stops = pen.stops();
                let first = stops.len();
                stops.extend([(0.0, opaque(bottom)), (1.0, opaque(top))]);
                let shape = axial(from, to, [seen.width, seen.height], stops, first);
                let count = (stops.len() - first) as u32;
                let gradient = pen.shade(SceneGradient { shape, stops: TableRange { start: first as u32, count } });
                pen.put(Step::Shade { shell, gradient });
            }
            _ => {
                let colors: Vec<_> = colors.iter().map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]).collect();
                let phase = self.phase(host.1);
                let found = pen.turns(id).picture(&colors, phase, self.duration, [width, height], time);
                if let Some((picture, moves)) = found {
                    let (dx, dy) = (width / f64::from(picture.width - 2), height / f64::from(picture.height - 2));
                    let frame = Frame { x: frame.x - dx, y: frame.y - dy, width: width + 2.0 * dx, height: height + 2.0 * dy };
                    let picture = pen.pixels(picture);
                    pen.put(Step::Pixels { shell, picture, frame });
                    if moves {
                        pen.again(FRAME);
                    }
                }
            }
        }
        let hosted = self.colors.is_none();
        let name = Some(self.pattern.clone()).filter(|name| !hosted && !name.is_empty());
        if name.is_none() && size.is_none() {
            return;
        }
        let inverts = self.invert.unwrap_or(theme.dark) || colors.len() == 1;
        let blends = !colors.is_empty() && !inverts;
        let opacity = if blends { f64::from((intensity.abs() / 100.0) as f32) } else { 1.0 };
        let pattern = Pattern {
            name,
            size: self.pattern_size.or(size),
            tiled: colors.len() > 1,
            blends,
            opacity: opacity.min(1.0),
            from_bottom: !colors.is_empty(),
        };
        let pattern = pen.pattern(pattern);
        pen.put(Step::Pattern { shell, pattern, frame });
    }
}

impl crate::layout::page::PageLayout {
    pub fn wallpaper_phase(&self, element: u32) -> Option<i64> {
        let paper = self.effects.get(&element)?.wallpaper()?;
        Some(paper.phase(self.wallpaper.1))
    }

    pub fn needs_theme_wallpaper(&self) -> bool {
        self.effects.has_theme_wallpaper()
    }
}

impl Scene {
    pub(super) fn begin_wallpapers(&mut self) {
        if !self.turns.is_empty() {
            self.turns.retain(|_, turns| std::mem::take(&mut turns.drawn));
        }
    }
}

#[cfg(test)]
#[path = "wallpaper_tests.rs"]
mod tests;
