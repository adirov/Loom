use super::{
    image_cache,
    media::{self, Draw},
    stage::{self, corners, rect},
    text::finite,
};
use gpui::RenderImage;
pub use loom_render::shader_fills::{
    Arguments, BuiltinFill, COARSE_SIDE, Color, SHARP_SIDE, mix, number, positive, premultiplied,
};
use safer_ffi::prelude::*;
use std::{array::from_fn, cell::RefCell, collections::HashMap, mem::take, sync::Arc};

const SHARP_PER_FRAME: usize = 16;
const SHARP_LIMIT: usize = 256;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    kind: u32,
    time: u32,
    opacity: u8,
    arguments: [[u32; 4]; 8],
}

impl Key {
    fn pixels(&self, side: u32) -> Option<Vec<u8>> {
        let (time, opacity) = (f32::from_bits(self.time), f32::from(self.opacity) / 255.);
        let arguments = self.arguments.map(|argument| argument.map(f32::from_bits));
        BuiltinFill::from_kind(self.kind).map(|fill| fill.raster(side, opacity, &arguments, time))
    }
}

struct Entry {
    image: Arc<RenderImage>,
    side: u32,
    frame: u64,
}

#[derive(Default)]
pub struct Store {
    arguments: Vec<Color>,
    entries: HashMap<Key, Entry>,
    frame: u64,
    shown: usize,
    sharpened: usize,
}

impl Store {
    fn side(&self) -> u32 {
        if self.sharpened < SHARP_PER_FRAME && self.shown < SHARP_LIMIT { SHARP_SIDE } else { COARSE_SIDE }
    }

    fn image(&mut self, key: Key) -> Option<(Arc<RenderImage>, u32)> {
        let side = self.side();
        let known = self.entries.get_mut(&key);
        self.shown += usize::from(known.as_ref().is_none_or(|entry| entry.frame != self.frame));
        if let Some(entry) = known
            && entry.side >= side
        {
            entry.frame = self.frame;
            return Some((entry.image.clone(), entry.side));
        }
        let image = image_cache::premultiplied(side, side, key.pixels(side)?)?;
        self.sharpened += usize::from(side == SHARP_SIDE);
        if let Some(coarse) = self.entries.insert(key, Entry { image: image.clone(), side, frame: self.frame }) {
            media::retire(coarse.image);
        }
        Some((image, side))
    }

    fn begin(&mut self) {
        self.shown = 0;
        self.sharpened = 0;
        self.arguments.clear();
        for (_, unused) in self.entries.extract_if(|_, entry| entry.frame != self.frame) {
            media::retire(unused.image);
        }
        self.frame += 1;
    }
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::default();
}

pub fn swap(kept: &mut Store) {
    STORE.with_borrow_mut(|s| std::mem::swap(s, kept));
}

pub fn begin() {
    STORE.with_borrow_mut(Store::begin);
}

pub fn arguments() -> Arguments {
    let given = STORE.with_borrow_mut(|s| take(&mut s.arguments));
    from_fn(|i| given.get(i).copied().unwrap_or_default())
}

pub fn reset() {
    STORE.with_borrow_mut(|s| *s = Store::default());
}

#[ffi_export]
pub fn loom_shader_argument(x: f32, y: f32, z: f32, w: f32) {
    STORE.with_borrow_mut(|s| {
        if s.arguments.len() < 8 {
            s.arguments.push([x, y, z, w].map(|v| if v.is_finite() { v } else { 0. }));
        }
    });
}

#[ffi_export]
pub fn loom_blob_layers(count: f32) -> usize {
    loom_render::shader_blob::layer_count(count)
}

#[ffi_export]
pub fn loom_blob_opacity(depth: usize, alpha: f32, ink: f64) -> f64 {
    use loom_render::shader_blob::{layer_alpha, opacity};
    if depth < 4 { opacity(depth, layer_alpha(alpha), ink) } else { 0. }
}

#[derive_ReprC]
#[repr(C)]
#[derive(Default)]
pub struct LoomBlobOutline {
    pub vertices: usize,
    pub layers: usize,
}

#[ffi_export]
pub fn loom_blob_outline(
    width: f64, height: f64, tl: f64, tr: f64, br: f64, bl: f64,
    time: f32, mut points: c_slice::Mut<'_, f64>,
) -> LoomBlobOutline {
    let input = arguments();
    if !time.is_finite() || !width.is_finite() || !height.is_finite() || points.len() < 4096 {
        return LoomBlobOutline::default();
    }
    let outlines = loom_render::shader_blob::Outlines::new(input[0], input[1], time, [width, height], [tl, tr, br, bl]);
    if outlines.vertices() > 512 || outlines.layers() > 4 {
        return LoomBlobOutline::default();
    }
    outlines.trace(|depth, vertex, point| {
        let start = depth * 1024 + vertex * 2;
        points[start..start + 2].copy_from_slice(&point);
    });
    LoomBlobOutline { vertices: outlines.vertices(), layers: outlines.layers() }
}

#[ffi_export]
pub fn loom_shader_paint(
    kind: u32,
    time: f32,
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
    STORE.with_borrow_mut(|s| {
        let given = take(&mut s.arguments);
        let key = Key {
            kind,
            time: finite(time).to_bits(),
            opacity: (opacity.clamp(0., 1.) * 255.).round() as u8,
            arguments: from_fn(|i| given.get(i).copied().unwrap_or_default().map(|v| finite(v).to_bits())),
        };
        let Some((data, side)) = s.image(key) else { return true };
        stage::image(Draw { bounds: rect(x, y, w, h), image: rect(ix, iy, iw, ih), radii: corners(a, b, c, d), opacity: 1., data });
        side == SHARP_SIDE || s.shown > SHARP_LIMIT
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: Color = [0.; 4];

    fn color(rgba: u32) -> Color {
        rgba.to_be_bytes().map(|channel| f32::from(channel) / 255.)
    }

    fn key(kind: u32, time: f32, arguments: Arguments) -> Key {
        Key { kind, time: time.to_bits(), opacity: 255, arguments: arguments.map(|a| a.map(f32::to_bits)) }
    }

    fn call() -> Arguments {
        let [a, b, c, d] = [0x568fd6ff, 0x626ed5ff, 0xa667d5ff, 0x7664daff].map(color);
        [a, b, c, d, CLEAR, [1., 1., 0., 0.], [-0.1, -0.1, 1.2, 1.2], CLEAR]
    }

    #[test]
    fn a_crowded_frame_sharpens_later_and_drops_unused_grids() {
        let mut store = Store::default();
        let mut frame = |count: usize| {
            store.begin();
            let sides: Vec<_> = (0..count).map(|i| store.image(key(0, i as f32, call())).unwrap().1).collect();
            (sides.iter().filter(|side| **side == SHARP_SIDE).count(), store.entries.len())
        };
        assert_eq!(frame(40), (16, 40));
        assert_eq!(frame(40), (32, 40));
        assert_eq!(frame(40), (40, 40));
        assert_eq!(frame(1), (1, 40));
        assert_eq!(frame(1), (1, 1));
        assert_eq!(frame(300), (17, 300));
    }

    #[test]
    fn a_new_fill_is_sharp_after_a_full_frame() {
        let mut store = Store::default();
        for _ in 0..=SHARP_LIMIT / SHARP_PER_FRAME {
            store.begin();
            for i in 0..SHARP_LIMIT + 10 {
                store.image(key(0, i as f32, [CLEAR; 8])).unwrap();
            }
        }
        assert_eq!(store.entries.values().filter(|entry| entry.side == SHARP_SIDE).count(), SHARP_LIMIT);
        store.begin();
        assert_eq!(store.image(key(0, -1., [CLEAR; 8])).unwrap().1, SHARP_SIDE);
    }

    #[test]
    fn an_unchanged_fill_keeps_its_image() {
        let mut store = Store::default();
        store.begin();
        let (first, _) = store.image(key(2, 0., call())).unwrap();
        store.begin();
        let (same, _) = store.image(key(2, 0., call())).unwrap();
        let (moved, _) = store.image(key(2, 0.1, call())).unwrap();
        assert!(Arc::ptr_eq(&first, &same));
        assert!(!Arc::ptr_eq(&first, &moved));
    }
}
