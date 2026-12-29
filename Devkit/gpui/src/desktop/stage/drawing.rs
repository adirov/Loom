use super::{KeyHasher, Shape, Stop, corners, media, rect, replay::Pictures, soft, stage};
use crate::desktop::image_cache;
use gpui::RenderImage;
use safer_ffi::prelude::*;
use std::{collections::HashMap, hash::BuildHasherDefault, sync::Arc};
use tiny_skia::{
    Color, FillRule, LinearGradient, Mask, Paint, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Transform,
};

const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: usize = 1 << 23;
const MAX_GROUP_PIXELS: usize = 1 << 25;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomMatrix {
    pub(crate) a: f32,
    pub(crate) b: f32,
    pub(crate) c: f32,
    pub(crate) d: f32,
    pub(crate) tx: f32,
    pub(crate) ty: f32,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomShade {
    pub(crate) matrix: LoomMatrix,
    pub(crate) from_x: f32,
    pub(crate) from_y: f32,
    pub(crate) from_radius: f32,
    pub(crate) to_x: f32,
    pub(crate) to_y: f32,
    pub(crate) to_radius: f32,
    pub(crate) spread: u32,
    pub(crate) radial: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomStroke {
    pub(crate) width: f32,
    pub(crate) miter: f32,
    pub(crate) offset: f32,
    pub(crate) cap: u32,
    pub(crate) join: u32,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomDrawingArea {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl From<LoomMatrix> for Transform {
    fn from(m: LoomMatrix) -> Self {
        Transform::from_row(m.a, m.b, m.c, m.d, m.tx, m.ty)
    }
}

impl LoomShade {
    fn shader(self, stops: &[Stop]) -> Option<Shader<'static>> {
        let last = Shader::SolidColor(soft::skia(stops.last()?.1));
        let from = Point::from_xy(self.from_x, self.from_y);
        let to = Point::from_xy(self.to_x, self.to_y);
        let stops = stops.iter().map(|&(at, color)| tiny_skia::GradientStop::new(at, soft::skia(color))).collect();
        let mode = [SpreadMode::Pad, SpreadMode::Reflect, SpreadMode::Repeat][self.spread.min(2) as usize];
        if self.radial {
            if self.to_radius <= 0. {
                return Some(last);
            }
            return RadialGradient::new(from, self.from_radius.max(0.), to, self.to_radius, stops, mode, self.matrix.into());
        }
        if from == to { Some(last) } else { LinearGradient::new(from, to, stops, mode, self.matrix.into()) }
    }
}

struct Group {
    map: Pixmap,
    mask: Option<Mask>,
    opacity: f32,
}

pub(super) struct Drawing {
    map: Pixmap,
    groups: Vec<Option<Group>>,
    matrix: Transform,
    clip: Option<Mask>,
    shade: Option<LoomShade>,
}

impl Drawing {
    fn new(width: u32, height: u32) -> Option<Self> {
        if width.max(height) > MAX_SIDE || width as usize * height as usize > MAX_PIXELS {
            return None;
        }
        Some(Self { map: Pixmap::new(width, height)?, groups: Vec::new(), matrix: Transform::identity(), clip: None, shade: None })
    }

    fn skipped(&self) -> bool {
        matches!(self.groups.last(), Some(None))
    }

    fn map(&mut self) -> Option<&mut Pixmap> {
        match self.groups.last_mut() {
            None => Some(&mut self.map),
            Some(Some(group)) => Some(&mut group.map),
            Some(None) => None,
        }
    }

    fn clip(&mut self, path: &tiny_skia::Path, rule: FillRule) {
        if self.skipped() {
            return;
        }
        if self.clip.is_none() {
            self.clip = Mask::new(self.map.width(), self.map.height());
        }
        if let Some(clip) = &mut self.clip {
            clip.fill_path(path, rule, true, self.matrix);
        }
    }

    fn open(&mut self, opacity: f32, clipped: bool) {
        self.open_within(opacity, clipped, MAX_GROUP_PIXELS);
    }

    fn open_within(&mut self, opacity: f32, clipped: bool, limit: usize) {
        if self.skipped() {
            self.clip = None;
            self.groups.push(None);
            return;
        }
        let (width, height) = (self.map.width(), self.map.height());
        let held = self.groups.iter().flatten().count() + 1;
        let pixels = (width as usize).saturating_mul(height as usize);
        let fits = held.saturating_mul(pixels) <= limit;
        let map = if fits { Pixmap::new(width, height) } else { None };
        let Some(map) = map else {
            self.clip = None;
            self.groups.push(None);
            return;
        };
        let mask = self.clip.take().or_else(|| if clipped { Mask::new(width, height) } else { None });
        if clipped && mask.is_none() {
            self.groups.push(None);
            return;
        }
        self.groups.push(Some(Group { map, mask, opacity: opacity.clamp(0., 1.) }));
    }

    fn close(&mut self) {
        let Some(Some(group)) = self.groups.pop() else { return };
        let Some(target) = self.map() else { return };
        let paint = PixmapPaint { opacity: group.opacity, ..PixmapPaint::default() };
        target.draw_pixmap(0, 0, group.map.as_ref(), &paint, Transform::identity(), group.mask.as_ref());
    }

    fn move_group(&mut self, area: LoomDrawingArea, bgra: &mut [u8], writes: bool) -> bool {
        let Some(Some(group)) = self.groups.last_mut() else { return false };
        let (width, height) = (group.map.width() as usize, group.map.height() as usize);
        let [x, y, w, h] = [area.x, area.y, area.width, area.height].map(|v| v as usize);
        if w == 0 || h == 0 || x + w > width || y + h > height || bgra.len() != w * h * 4 {
            return false;
        }
        let lines = group.map.data_mut().chunks_exact_mut(width * 4).skip(y).map(|line| &mut line[x * 4..(x + w) * 4]);
        for (line, other) in lines.zip(bgra.chunks_exact_mut(w * 4)) {
            for (pixel, stored) in line.as_chunks_mut::<4>().0.iter_mut().zip(other.as_chunks_mut::<4>().0) {
                if writes {
                    let a = stored[3];
                    *pixel = [stored[2].min(a), stored[1].min(a), stored[0].min(a), a];
                } else {
                    *stored = [pixel[2], pixel[1], pixel[0], pixel[3]];
                }
            }
        }
        true
    }

    fn paint(&mut self, color: u32, stops: &[Stop]) -> Option<Paint<'static>> {
        let [r, g, b, a] = color.to_be_bytes();
        let shader = match self.shade.take() {
            Some(shade) => {
                let mut shader = shade.shader(stops)?;
                shader.apply_opacity(f32::from(a) / 255.);
                shader
            }
            None => Shader::SolidColor(Color::from_rgba8(r, g, b, a)),
        };
        Some(Paint { shader, anti_alias: true, ..Paint::default() })
    }

    fn read(mut self, bgra: &mut [u8]) -> bool {
        while !self.groups.is_empty() {
            self.close();
        }
        let pixels = self.map.data();
        if pixels.len() != bgra.len() {
            return false;
        }
        for (to, from) in bgra.as_chunks_mut::<4>().0.iter_mut().zip(pixels.as_chunks::<4>().0) {
            let word = u32::from_le_bytes(*from);
            *to = ((word & 0xff00_ff00) | ((word & 0x00ff_0000) >> 16) | ((word & 0x0000_00ff) << 16)).to_le_bytes();
        }
        true
    }

    fn finish(mut self, tint: u32) -> Option<Arc<RenderImage>> {
        while !self.groups.is_empty() {
            self.close();
        }
        if tint & 0xff > 0 {
            return tinted_bitmap(self.map.width(), self.map.height(), self.map.take(), tint);
        }
        let (width, height) = (self.map.width(), self.map.height());
        soft::bitmap(width, height, self.map.take())
    }
}

fn tinted_bitmap(width: u32, height: u32, mut pixels: Vec<u8>, tint: u32) -> Option<Arc<RenderImage>> {
    let [r, g, b, a] = tint.to_be_bytes().map(u32::from);
    let inks: [[u8; 4]; 256] = std::array::from_fn(|cover| {
        let alpha = a * cover as u32;
        [b, g, r, 255].map(|channel| ((channel * alpha + 32512) / 65025) as u8)
    });
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = inks[usize::from(pixel[3])];
    }
    image_cache::premultiplied(width, height, pixels)
}

struct Held {
    whole: Arc<RenderImage>,
    faded: Option<(u8, Arc<RenderImage>)>,
    retired: Vec<Arc<RenderImage>>,
    painted: bool,
    faded_age: u8,
}

#[derive(Default)]
pub(super) struct Drawings {
    open: Option<Drawing>,
    held: HashMap<u64, Held, BuildHasherDefault<KeyHasher>>,
}

fn fade(pixels: &[u8], opacity: u8) -> Vec<u8> {
    let scale: [u8; 256] = std::array::from_fn(|channel| ((channel as u16 * u16::from(opacity) + 127) / 255) as u8);
    pixels.iter().map(|channel| scale[usize::from(*channel)]).collect()
}

impl Drawings {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.held.len()
    }

    fn image(&mut self, key: u64, opacity: u8) -> Option<Arc<RenderImage>> {
        let held = self.held.get_mut(&key)?;
        held.painted = true;
        if opacity == 255 {
            return Some(held.whole.clone());
        }
        held.faded_age = 0;
        if let Some((known, image)) = &held.faded
            && *known == opacity
        {
            return Some(image.clone());
        }
        let size = held.whole.size(0);
        let pixels = fade(held.whole.as_bytes(0)?, opacity);
        let image = image_cache::premultiplied(u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?, pixels)?;
        held.retired.extend(held.faded.replace((opacity, image.clone())).map(|(_, old)| old));
        Some(image)
    }

    pub(super) fn keep(&mut self, pictures: &Pictures) {
        for held in self.held.values_mut() {
            held.painted |= pictures.contains(&held.whole.id);
            if held.faded.as_ref().is_some_and(|(_, faded)| pictures.contains(&faded.id)) {
                (held.painted, held.faded_age) = (true, 0);
            }
        }
    }

    pub(super) fn sweep(&mut self, mut retire: impl FnMut(Arc<RenderImage>)) {
        self.open = None;
        for held in self.held.values_mut() {
            held.retired.drain(..).for_each(&mut retire);
            if held.faded.is_some() {
                held.faded_age += 1;
                if held.faded_age > 2 && let Some((_, faded)) = held.faded.take() {
                    retire(faded);
                }
            }
        }
        for (_, held) in self.held.extract_if(|_, held| !std::mem::take(&mut held.painted)) {
            retire(held.whole);
            if let Some((_, faded)) = held.faded {
                retire(faded);
            }
        }
    }
}

#[ffi_export]
pub fn loom_drawing_begin(width: u32, height: u32) -> bool {
    stage(|s| {
        s.drawings.open = Drawing::new(width, height);
        s.drawings.open.is_some()
    })
}

fn drawing(body: impl FnOnce(&mut Drawing)) {
    stage(|s| {
        if let Some(open) = &mut s.drawings.open {
            body(open);
        }
    });
}

#[ffi_export]
pub fn loom_drawing_place(matrix: LoomMatrix) {
    drawing(|open| open.matrix = matrix.into());
}

#[ffi_export]
pub fn loom_drawing_shade(shade: LoomShade) {
    drawing(|open| open.shade = Some(shade));
}

#[ffi_export]
pub fn loom_drawing_clip(even_odd: bool) {
    stage(|s| {
        if let Some(open) = &mut s.drawings.open
            && let Some(path) = soft::outline(&s.steps)
        {
            open.clip(&path, soft::rule(even_odd));
        }
    });
}

#[ffi_export]
pub fn loom_drawing_open_group(opacity: f32, clipped: bool) {
    drawing(|open| open.open(opacity, clipped));
}

#[ffi_export]
pub fn loom_drawing_close_group() {
    drawing(Drawing::close);
}

#[ffi_export]
pub fn loom_drawing_group_read(area: LoomDrawingArea, mut bgra: c_slice::Mut<'_, u8>) -> bool {
    stage(|s| s.drawings.open.as_mut().is_some_and(|open| open.move_group(area, &mut bgra, false)))
}

#[ffi_export]
pub fn loom_drawing_group_write(area: LoomDrawingArea, mut bgra: c_slice::Mut<'_, u8>) -> bool {
    stage(|s| s.drawings.open.as_mut().is_some_and(|open| open.move_group(area, &mut bgra, true)))
}

#[ffi_export]
pub fn loom_drawing_fill(color: u32, even_odd: bool) {
    stage(|s| {
        if let Some(open) = &mut s.drawings.open
            && let Some(paint) = open.paint(color, &s.stops)
            && let Some(path) = soft::outline(&s.steps)
        {
            let matrix = open.matrix;
            if let Some(map) = open.map() {
                map.fill_path(&path, &paint, soft::rule(even_odd), matrix, None);
            }
        }
        s.clear_stops(s.stops.len());
    });
}

#[ffi_export]
pub fn loom_drawing_stroke(color: u32, stroke: LoomStroke) {
    stage(|s| {
        if let Some(open) = &mut s.drawings.open
            && let Some(paint) = open.paint(color, &s.stops)
            && let Some(path) = soft::outline(&s.steps)
        {
            let dash: Vec<f32> = s.dash.iter().map(|length| f32::from(*length)).collect();
            let style = soft::stroke(stroke.width, stroke.miter, stroke.cap, stroke.join, &dash, stroke.offset);
            let matrix = open.matrix;
            if let Some(map) = open.map() {
                map.stroke_path(&path, &paint, &style, matrix, None);
            }
        }
        s.clear_stops(s.stops.len());
    });
}

#[ffi_export]
pub fn loom_drawing_end(key: u64, tint: u32) -> bool {
    stage(|s| {
        let Some(whole) = s.drawings.open.take().and_then(|open| open.finish(tint)) else { return false };
        s.drawings.held.insert(key, Held { whole, faded: None, retired: Vec::new(), painted: true, faded_age: 0 });
        true
    })
}

#[ffi_export]
pub fn loom_drawing_read(mut bgra: c_slice::Mut<'_, u8>) -> bool {
    stage(|s| s.drawings.open.take().is_some_and(|open| open.read(&mut bgra)))
}

#[ffi_export]
pub fn loom_drawing_paint(
    key: u64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ix: f32,
    iy: f32,
    iw: f32,
    ih: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    opacity: f32,
) -> bool {
    stage(|s| {
        let bounds = rect(x, y, w, h);
        if s.visible_clip(Some(bounds)).is_none() {
            return true;
        }
        let Some(data) = s.drawings.image(key, (opacity.clamp(0., 1.) * 255.).round() as u8) else { return false };
        s.push(Some(bounds), Shape::Image(media::Draw { bounds, image: rect(ix, iy, iw, ih), radii: corners(a, b, c, d), opacity: 1., data }));
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::stage::{
        begin, end, loom_gradient, loom_gradient_stop, loom_path_begin, loom_path_close, loom_path_line, loom_path_move, reset,
    };

    const RED: u32 = 0xff0000ff;
    const BLUE: u32 = 0x0000ffff;

    fn place(a: f32, d: f32) -> LoomMatrix {
        LoomMatrix { a, d, ..Default::default() }
    }

    fn path(points: &[(f32, f32)]) {
        loom_path_begin();
        for (index, &(x, y)) in points.iter().enumerate() {
            if index == 0 { loom_path_move(x, y) } else { loom_path_line(x, y) }
        }
    }

    fn area(x: f32, y: f32, w: f32, h: f32) {
        path(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
        loom_path_close();
    }

    fn stops() {
        loom_gradient(0.);
        loom_gradient_stop(0., RED);
        loom_gradient_stop(1., BLUE);
    }

    fn picture(width: u32, height: u32, tint: u32, draw: impl FnOnce()) -> impl Fn(u32, u32) -> [u8; 4] {
        reset();
        begin(rect(0., 0., 100., 100.), 1.);
        assert!(loom_drawing_begin(width, height));
        draw();
        assert!(loom_drawing_end(1, tint));
        let pixels = stage(|s| s.drawings.image(1, 255).unwrap().as_bytes(0).unwrap().to_vec());
        reset();
        move |x, y| {
            let at = ((y * width + x) * 4) as usize;
            [pixels[at + 2], pixels[at + 1], pixels[at], pixels[at + 3]]
        }
    }

    fn near(found: [u8; 4], wanted: [u8; 4], by: u8) {
        assert!(found.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= by), "{found:?} is not {wanted:?}");
    }

    #[test]
    fn a_drawing_gives_its_premultiplied_pixels_once_and_only_to_a_buffer_of_its_size() {
        let read = |length: usize| {
            let mut pixels = vec![9; length];
            let done = loom_drawing_read(pixels.as_mut_slice().into());
            (done, pixels)
        };
        let draw = || {
            reset();
            assert!(loom_drawing_begin(2, 1));
            area(0., 0., 1., 1.);
            loom_drawing_open_group(1., false);
            loom_drawing_fill(0xff000080, false);
        };
        draw();
        assert_eq!(read(8), (true, vec![0, 0, 128, 128, 0, 0, 0, 0]));
        assert_eq!(read(8), (false, vec![9; 8]));
        draw();
        assert_eq!(read(12), (false, vec![9; 12]));
    }

    #[test]
    fn a_radial_gradient_runs_from_its_focus_to_its_rim() {
        let at = picture(41, 41, 0, || {
            stops();
            loom_drawing_shade(LoomShade {
                matrix: place(41., 41.),
                from_x: 0.5,
                from_y: 0.5,
                to_x: 0.5,
                to_y: 0.5,
                to_radius: 0.5,
                radial: true,
                ..Default::default()
            });
            area(0., 0., 41., 41.);
            loom_drawing_fill(0xff, false);
        });
        near(at(20, 20), [255, 0, 0, 255], 8);
        near(at(30, 20), [131, 0, 124, 255], 8);
        near(at(20, 10), [131, 0, 124, 255], 8);
        near(at(0, 0), [0, 0, 255, 255], 0);
    }

    #[test]
    fn a_gradient_outside_its_ends_is_held_mirrored_or_repeated() {
        for (spread, wanted) in [(0, [0, 0, 255, 255]), (1, [191, 0, 64, 255]), (2, [64, 0, 191, 255])] {
            let at = picture(40, 2, 0, || {
                stops();
                loom_drawing_shade(LoomShade { matrix: place(1., 1.), to_x: 20., spread, ..Default::default() });
                area(0., 0., 40., 2.);
                loom_drawing_fill(0xff, false);
            });
            near(at(5, 1), [185, 0, 70, 255], 2);
            near(at(34, 1), wanted, 8);
        }
    }

    #[test]
    fn a_diagonal_gradient_in_a_wide_box_leans_with_the_box() {
        let at = picture(80, 20, 0, || {
            stops();
            loom_drawing_shade(LoomShade { matrix: place(80., 20.), to_x: 1., to_y: 1., ..Default::default() });
            area(0., 0., 80., 20.);
            loom_drawing_fill(0xff, false);
        });
        near(at(79, 0), [128, 0, 128, 255], 5);
        near(at(0, 19), [128, 0, 128, 255], 5);
    }

    #[test]
    fn a_gradient_without_length_shows_its_last_color() {
        for radial in [false, true] {
            let at = picture(4, 4, 0, || {
                stops();
                loom_drawing_shade(LoomShade { matrix: place(4., 4.), radial, ..Default::default() });
                area(0., 0., 4., 4.);
                loom_drawing_fill(0x80, false);
            });
            near(at(2, 2), [0, 0, 128, 128], 1);
        }
    }

    #[test]
    fn a_group_shows_what_lies_in_any_shape_of_its_clip() {
        let at = picture(30, 10, 0, || {
            for x in [0., 20.] {
                area(x, 0., 5., 10.);
                loom_drawing_clip(false);
            }
            loom_drawing_open_group(1., true);
            area(0., 0., 30., 5.);
            loom_drawing_fill(RED, false);
            loom_drawing_open_group(1., true);
            area(0., 0., 30., 10.);
            loom_drawing_fill(BLUE, false);
            loom_drawing_close_group();
            loom_drawing_close_group();
        });
        assert_eq!([at(2, 2), at(22, 2)], [[255, 0, 0, 255]; 2]);
        assert_eq!([at(10, 2), at(2, 7), at(28, 2)], [[0; 4]; 3]);
    }

    #[test]
    fn a_group_fades_as_one_picture() {
        let at = picture(30, 10, 0, || {
            loom_drawing_open_group(0.5, false);
            area(0., 0., 20., 10.);
            loom_drawing_fill(RED, false);
            area(10., 0., 20., 10.);
            loom_drawing_fill(RED, false);
            loom_drawing_close_group();
        });
        near(at(5, 5), [128, 0, 0, 128], 1);
        assert_eq!([at(15, 5), at(25, 5)], [at(5, 5); 2]);
    }

    #[test]
    fn a_part_of_a_group_is_read_and_written_back() {
        let at = picture(40, 20, 0, || {
            loom_drawing_open_group(1., false);
            area(10., 5., 4., 6.);
            loom_drawing_fill(RED, false);
            let whole = LoomDrawingArea { x: 4, y: 0, width: 16, height: 17 };
            let mut pixels = vec![0; 16 * 17 * 4];
            assert!(loom_drawing_group_read(whole, pixels.as_mut_slice().into()));
            assert_eq!(pixels[(5 * 16 + 6) * 4..][..4], [0, 0, 255, 255]);
            pixels[..4].copy_from_slice(&[128, 100, 0, 128]);
            assert!(loom_drawing_group_write(whole, pixels.as_mut_slice().into()));
            assert!(!loom_drawing_group_write(LoomDrawingArea { x: 30, ..whole }, pixels.as_mut_slice().into()));
            assert!(!loom_drawing_group_read(whole, pixels[4..].as_mut().into()));
            loom_drawing_close_group();
        });
        assert_eq!(at(4, 0), [0, 100, 128, 128]);
        assert_eq!(at(10, 5), [255, 0, 0, 255]);
        assert_eq!(at(3, 0), [0; 4]);
    }

    #[test]
    fn a_stretched_stroke_is_wider_along_the_stretch() {
        let at = picture(80, 40, 0, || {
            loom_drawing_place(place(4., 1.));
            let line = LoomStroke { width: 2., miter: 4., ..Default::default() };
            path(&[(10., 0.), (10., 20.)]);
            loom_drawing_stroke(RED, line);
            path(&[(0., 30.), (20., 30.)]);
            loom_drawing_stroke(BLUE, line);
        });
        let across = (0..80).filter(|&x| at(x, 10)[3] == 255).count();
        let down = (0..40).filter(|&y| at(70, y)[3] == 255).count();
        assert_eq!([across, down], [8, 2]);
    }

    #[test]
    fn a_tinted_drawing_is_its_coverage_in_one_color() {
        for (width, height) in [(1, 1), (31, 1), (32, 1), (33, 1), (64, 16), (127, 64), (128, 64), (129, 64), (255, 128), (256, 128), (257, 128), (256, 256)] {
            let count = width * height;
            for tint in [0x3174d801_u32, 0x3174d87f, 0x3174d8fe, 0x3174d8ff, 0xffffff80, 0x000000ff] {
                for pattern in 0..7 {
                    let mut pixels = vec![0; count as usize * 4];
                    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        pixel[3] = match pattern {
                            0 => 0,
                            1 => 255,
                            2 => i as u8,
                            3 => 127,
                            4 => if i / 16 % 2 == 0 { 0 } else { 255 },
                            5 => if i + 1 == count as usize { 127 } else { 255 },
                            _ => if i % 17 < 2 { (i * 13) as u8 } else { 0 },
                        };
                    }
                    let mut expected = pixels.clone();
                    let [r, g, b, a] = tint.to_be_bytes().map(u32::from);
                    for pixel in expected.as_chunks_mut::<4>().0 {
                        let alpha = a * u32::from(pixel[3]);
                        *pixel = [b, g, r, 255].map(|channel| ((channel * alpha + 32512) / 65025) as u8);
                    }
                    let mut drawing = Drawing::new(width, height).unwrap();
                    drawing.map.data_mut().copy_from_slice(&pixels);
                    let actual = drawing.finish(tint).unwrap();
                    assert!(actual.is_premultiplied(0) && actual.as_bytes(0).unwrap() == expected);
                }
            }
        }
    }

    #[test]
    fn a_tint_keeps_only_the_coverage() {
        let at = picture(20, 10, 0x00ff0080, || {
            area(0., 0., 10., 10.);
            loom_drawing_fill(RED, false);
            area(10., 0., 10., 10.);
            loom_drawing_fill(0x0000ff80, false);
        });
        near(at(5, 5), [0, 128, 0, 128], 1);
        near(at(15, 5), [0, 64, 0, 64], 1);
    }

    #[test]
    fn an_opaque_picture_releases_its_faded_copy_after_a_gap() {
        reset();
        begin(rect(0., 0., 100., 100.), 1.);
        assert!(loom_drawing_begin(4, 4));
        area(0., 0., 4., 4.);
        loom_drawing_fill(RED, false);
        assert!(loom_drawing_end(7, 0));
        stage(|s| {
            let drawings = &mut s.drawings;
            let whole = drawings.image(7, 255).unwrap();
            let faded = drawings.image(7, 128).unwrap();
            let mut retired = Vec::new();
            for opacity in [255, 255, 128, 255] {
                let image = drawings.image(7, opacity).unwrap();
                assert!(Arc::ptr_eq(&image, if opacity == 255 { &whole } else { &faded }));
                drawings.sweep(|image| retired.push(image));
                assert!(retired.is_empty());
            }
            assert!(Arc::ptr_eq(&drawings.image(7, 255).unwrap(), &whole));
            drawings.sweep(|image| retired.push(image));
            assert_eq!(retired.len(), 1);
            assert!(Arc::ptr_eq(&retired[0], &faded));
            assert!(Arc::ptr_eq(&drawings.image(7, 255).unwrap(), &whole));
            let next = drawings.image(7, 128).unwrap();
            assert!(!Arc::ptr_eq(&next, &faded));
            assert_eq!(next.as_bytes(0), faded.as_bytes(0));
            drawings.sweep(|image| retired.push(image));
            assert_eq!(retired.len(), 1);
            drawings.sweep(|image| retired.push(image));
            assert_eq!(retired.len(), 3);
            assert!(Arc::ptr_eq(&retired[1], &whole));
            assert!(Arc::ptr_eq(&retired[2], &next));
        });
        reset();
    }

    #[test]
    fn a_picture_is_drawn_once_faded_by_need_and_dropped_when_unseen() {
        let paint = |x: f32, opacity: f32| loom_drawing_paint(7, x, 0., 4., 4., x, 0., 4., 4., 0., 0., 0., 0., opacity);
        let sweep = || {
            let mut dropped = 0;
            stage(|s| s.drawings.sweep(|_| dropped += 1));
            dropped
        };
        reset();
        begin(rect(0., 0., 100., 100.), 1.);
        assert!(!paint(0., 1.));
        assert!(paint(200., 1.));
        assert!(loom_drawing_begin(4, 4));
        area(0., 0., 4., 4.);
        loom_drawing_fill(RED, false);
        assert!(loom_drawing_end(7, 0));
        assert!(paint(0., 1.) && paint(10., 1.) && paint(20., 0.5));
        let scene = end();
        let images: Vec<_> = scene.items().iter().filter_map(|item| if let Shape::Image(draw) = &item.shape { Some(draw.data.clone()) } else { None }).collect();
        assert_eq!(images.len(), 3);
        assert!(Arc::ptr_eq(&images[0], &images[1]));
        assert_eq!(images[2].as_bytes(0).unwrap()[..4], [0, 0, 128, 128]);
        assert_eq!(sweep(), 0);
        begin(rect(0., 0., 100., 100.), 1.);
        assert!(paint(0., 0.25));
        assert_eq!(sweep(), 1);
        assert_eq!(sweep(), 2);
        assert!(!paint(0., 1.));
        reset();
    }

    #[test]
    fn a_picture_has_a_largest_size() {
        reset();
        assert!(!loom_drawing_begin(MAX_SIDE + 1, 1));
        assert!(!loom_drawing_begin(MAX_SIDE, MAX_SIDE));
        assert!(!loom_drawing_begin(0, 4));
        assert!(!loom_drawing_end(3, 0));
    }

    #[test]
    fn a_skipped_group_does_not_leak_unclipped_drawing_or_its_clip() {
        let at = picture(20, 10, 0, || {
            area(0., 0., 5., 10.);
            loom_drawing_clip(false);
            stage(|s| {
                if let Some(open) = &mut s.drawings.open {
                    open.open_within(0.5, true, 0);
                }
            });
            area(0., 0., 20., 10.);
            loom_drawing_fill(RED, false);
            path(&[(0., 5.), (20., 5.)]);
            loom_drawing_stroke(RED, LoomStroke { width: 2., miter: 4., ..Default::default() });
            area(10., 0., 5., 5.);
            loom_drawing_clip(false);
            loom_drawing_open_group(1., true);
            area(0., 0., 20., 10.);
            loom_drawing_fill(RED, false);
            loom_drawing_close_group();
            loom_drawing_close_group();
            loom_drawing_open_group(1., false);
            area(10., 0., 5., 5.);
            loom_drawing_fill(BLUE, false);
            loom_drawing_close_group();
        });
        assert_eq!(at(2, 2), [0; 4]);
        assert_eq!(at(18, 5), [0; 4]);
        assert_eq!(at(12, 2), [0, 0, 255, 255]);
    }

    #[test]
    fn a_skipped_nested_group_leaves_its_parent_intact() {
        let at = picture(20, 10, 0, || {
            loom_drawing_open_group(1., false);
            area(0., 0., 4., 4.);
            loom_drawing_fill(RED, false);
            area(0., 0., 5., 10.);
            loom_drawing_clip(false);
            stage(|s| {
                if let Some(open) = &mut s.drawings.open {
                    open.open_within(0.5, true, 20 * 10);
                }
            });
            let mut buf = [0u8; 4];
            let spot = LoomDrawingArea { x: 0, y: 0, width: 1, height: 1 };
            assert!(!loom_drawing_group_read(spot, buf.as_mut_slice().into()));
            assert!(!loom_drawing_group_write(spot, buf.as_mut_slice().into()));
            area(6., 0., 14., 10.);
            loom_drawing_fill(BLUE, false);
            loom_drawing_close_group();
            area(16., 0., 4., 4.);
            loom_drawing_fill(BLUE, false);
            loom_drawing_close_group();
        });
        assert_eq!(at(2, 2), [255, 0, 0, 255]);
        assert_eq!(at(10, 5), [0; 4]);
        assert_eq!(at(18, 2), [0, 0, 255, 255]);
    }

    #[test]
    fn a_fade_scales_every_level_of_a_channel() {
        let levels: Vec<u8> = (0..=255).collect();
        for opacity in [0u8, 1, 63, 127, 128, 180, 254, 255] {
            let expected: Vec<u8> = levels.iter().map(|level| ((u16::from(*level) * u16::from(opacity) + 127) / 255) as u8).collect();
            assert_eq!(super::fade(&levels, opacity), expected, "opacity {opacity}");
        }
    }
}
