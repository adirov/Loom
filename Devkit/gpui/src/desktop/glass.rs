use super::{stage, text};
use gpui::{
    BackdropEffect, Bounds, EffectStep, EffectTarget, Font, Hsla, Pixels, RenderGlyphParams,
    SUBPIXEL_VARIANTS_X, SharedString, TextRun, WindowTextSystem, black, point, px, white,
};
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    rc::{Rc, Weak},
};

const MAX_LABEL: usize = 1 << 10;
const MAX_MASK_SIDE: i64 = 4096;
const MAX_PROGRAMS: usize = 32;
const MAX_PROGRAM_BYTES: usize = 4 << 20;
const MAX_MASK_SCRATCH: usize = 64 * 1024;
const MAX_GLYPH_SCRATCH: usize = 64;
const MAX_CACHED_GLYPHS: usize = 256;
const MAX_CACHED_GLYPH_BYTES: usize = 256 * 1024;

type PlacedLens = Option<([u32; 3], Option<Rc<BackdropEffect>>)>;

#[derive(Clone)]
pub struct Glass {
    program: Rc<[u8]>,
    pub effect: Rc<BackdropEffect>,
    opacity_bits: u32,
    placed: Rc<RefCell<PlacedLens>>,
}

impl Glass {
    fn new(program: Rc<[u8]>, effect: Rc<BackdropEffect>) -> Self {
        Self {
            program,
            effect,
            opacity_bits: 1_f32.to_bits(),
            placed: Rc::new(RefCell::new(None)),
        }
    }

    pub(super) fn with_content(program: &[u8]) -> Option<Self> {
        let effect = Rc::new(crate::glass::decode_transient(program)?);
        Some(Self::new(Rc::from(program), effect))
    }

    pub(super) fn place(
        &self,
        key: [u32; 3],
        build: impl FnOnce(&BackdropEffect) -> Option<BackdropEffect>,
    ) -> Option<Self> {
        let mut slot = self.placed.borrow_mut();
        let effect = match slot.as_ref() {
            Some((saved, cached)) if *saved == key => cached.clone(),
            _ => {
                let built = build(&self.effect).map(Rc::new);
                *slot = Some((key, built.clone()));
                built
            }
        }?;
        Some(Self {
            program: self.program.clone(),
            effect,
            opacity_bits: self.opacity_bits,
            placed: Rc::new(RefCell::new(None)),
        })
    }

    pub(super) fn replace_effect(&mut self, effect: Rc<BackdropEffect>, factor: f32) {
        self.effect = effect;
        self.opacity_bits = (f32::from_bits(self.opacity_bits) * factor).to_bits();
        self.placed = Rc::new(RefCell::new(None));
    }

    pub fn painted(&self, scale: f32) -> Option<Bounds<Pixels>> {
        let areas = self.effect.steps.iter().filter_map(|step| match step {
            EffectStep::Draw {
                target: EffectTarget::Frame,
                area,
                ..
            } => *area,
            _ => None,
        });
        areas
            .reduce(|whole, area| whole.union(&area))
            .map(|area| area.map(|side| px(side.as_f32() / scale)))
    }
}

impl PartialEq for Glass {
    fn eq(&self, other: &Self) -> bool {
        (Rc::ptr_eq(&self.effect, &other.effect) || self.program == other.program)
            && self.effect.bounds == other.effect.bounds
            && self.opacity_bits == other.opacity_bits
    }
}

struct CachedProgram {
    hash: u64,
    used: u64,
    program: Rc<[u8]>,
    effect: Rc<BackdropEffect>,
    lens: Option<LensKey>,
    bytes: usize,
}

impl CachedProgram {
    fn glass(&self) -> Glass {
        Glass::new(self.program.clone(), self.effect.clone())
    }
}

#[derive(Default)]
struct ProgramCache {
    entries: Vec<CachedProgram>,
    bytes: usize,
    tick: u64,
    #[cfg(test)]
    lens_builds: usize,
}

fn mix(state: u64, word: u64) -> u64 {
    (state ^ word)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .rotate_left(27)
}

fn hash_program(bytes: &[u8]) -> u64 {
    let len = bytes.len();
    let mut h = mix(0x243f_6a88_85a3_08d3, len as u64);
    if len < 8 {
        let mut tail = [0u8; 8];
        tail[..len].copy_from_slice(bytes);
        return mix(h, u64::from_le_bytes(tail));
    }
    let last = len - 8;
    for slot in 0..8usize {
        let at = (last * slot) / 7;
        let word = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default());
        h = mix(h, word);
    }
    h
}

impl ProgramCache {
    fn evict(
        &mut self,
        needed_entries: usize,
        needed_bytes: usize,
        mut keep: Option<usize>,
    ) -> Option<usize> {
        while (self.entries.len() + needed_entries > MAX_PROGRAMS
            || self.bytes + needed_bytes > MAX_PROGRAM_BYTES)
            && !self.entries.is_empty()
        {
            let Some(oldest) = self
                .entries
                .iter()
                .enumerate()
                .filter(|&(index, _)| Some(index) != keep)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(index, _)| index)
            else {
                break;
            };
            let last = self.entries.len() - 1;
            let removed = self.entries.swap_remove(oldest);
            self.bytes -= removed.bytes;
            if keep == Some(last) {
                keep = Some(oldest);
            }
        }
        keep
    }

    fn resolve(&mut self, program: &[u8]) -> Option<Glass> {
        self.resolve_entry(program, None)
    }

    fn lookup_lens(
        &mut self,
        hash: u64,
        head: LensHead,
        boxes: &[LensBox],
        paths: &[Option<&str>],
    ) -> Option<Glass> {
        let entry = self.entries.iter_mut().find(|entry| {
            entry
                .lens
                .as_ref()
                .is_some_and(|key| key.matches(hash, head, boxes, paths))
        })?;
        self.tick += 1;
        entry.used = self.tick;
        Some(entry.glass())
    }

    fn resolve_entry(&mut self, program: &[u8], lens: Option<LensKey>) -> Option<Glass> {
        let hash = hash_program(program);
        if let Some(mut index) = self
            .entries
            .iter()
            .position(|entry| entry.hash == hash && &*entry.program == program)
        {
            if let Some(key) = lens {
                let total = self.entries[index]
                    .program
                    .len()
                    .saturating_add(key.byte_cost());
                if total <= MAX_PROGRAM_BYTES {
                    let old_bytes = self.entries[index].bytes;
                    if total > old_bytes
                        && let Some(kept) = self.evict(0, total - old_bytes, Some(index))
                    {
                        index = kept;
                    }
                    self.bytes = self.bytes - self.entries[index].bytes + total;
                    self.entries[index].bytes = total;
                    self.entries[index].lens = Some(key);
                }
            }
            self.tick += 1;
            self.entries[index].used = self.tick;
            return Some(self.entries[index].glass());
        }
        let effect = Rc::new(crate::glass::decode(program)?);
        let program: Rc<[u8]> = Rc::from(program);
        let cost = program
            .len()
            .saturating_add(lens.as_ref().map_or(0, LensKey::byte_cost));
        if cost <= MAX_PROGRAM_BYTES {
            self.evict(1, cost, None);
            self.tick += 1;
            self.bytes += cost;
            self.entries.push(CachedProgram {
                hash,
                used: self.tick,
                program: program.clone(),
                effect: effect.clone(),
                lens,
                bytes: cost,
            });
        }
        Some(Glass::new(program, effect))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct LensHead {
    pub flags: u8,
    pub tint: Option<[u64; 4]>,
    pub viewport: [u64; 2],
    pub scale: u64,
    pub zoom: u64,
    pub alpha: u64,
    pub spacing: Option<u64>,
    pub optics: [Option<u64>; 5],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct LensBox {
    pub frame: [u64; 4],
    pub radius: u64,
    pub stretch: [u64; 2],
}

pub(crate) fn lens_flags(dark: bool, clear: bool, clip: bool, active: bool) -> u8 {
    u8::from(dark)
        | (u8::from(clear) << 1)
        | (u8::from(clip) << 2)
        | (u8::from(active) << 3)
}

fn lens_key_bytes(boxes: &[LensBox], paths: &[Option<&str>]) -> usize {
    let text: usize = paths.iter().filter_map(|path| *path).map(str::len).sum();
    if boxes.len() == 1 && paths.len() == 1 {
        text
    } else {
        boxes.len() * size_of::<LensBox>()
            + paths.len() * size_of::<Option<Box<str>>>()
            + text
    }
}

fn hash_lens(head: LensHead, boxes: &[LensBox], paths: &[Option<&str>]) -> u64 {
    let mut h = mix(0x243f_6a88_85a3_08d3, u64::from(head.flags));
    if let Some(tint) = head.tint {
        h = mix(h, 1);
        for word in tint {
            h = mix(h, word);
        }
    } else {
        h = mix(h, 0);
    }
    for word in [
        head.viewport[0],
        head.viewport[1],
        head.scale,
        head.zoom,
        head.alpha,
    ] {
        h = mix(h, word);
    }
    if let Some(spacing) = head.spacing {
        h = mix(h, spacing ^ 0x9e37_79b9_7f4a_7c15);
    }
    for word in head.optics {
        h = mix(h, word.unwrap_or(u64::MAX));
    }
    h = mix(h, boxes.len() as u64);
    for panel in boxes {
        for word in panel.frame {
            h = mix(h, word);
        }
        h = mix(h, panel.radius);
        for word in panel.stretch {
            h = mix(h, word);
        }
    }
    for path in paths {
        h = mix(h, path.map_or(0, |text| hash_program(text.as_bytes())));
    }
    h
}

enum LensPanels {
    Single(LensBox, Option<Box<str>>),
    Group(Box<[LensBox]>, Box<[Option<Box<str>>]>),
}

impl LensPanels {
    fn from_slices(boxes: &[LensBox], paths: &[Option<&str>]) -> Self {
        if let ([panel], [path]) = (boxes, paths) {
            Self::Single(*panel, path.map(Box::<str>::from))
        } else {
            Self::Group(
                boxes.into(),
                paths.iter().map(|path| path.map(Box::<str>::from)).collect(),
            )
        }
    }

    fn matches(&self, boxes: &[LensBox], paths: &[Option<&str>]) -> bool {
        match self {
            Self::Single(panel, path) => {
                matches!((boxes, paths), ([b], [p]) if b == panel && path.as_deref() == *p)
            }
            Self::Group(saved_boxes, saved_paths) => {
                saved_boxes.as_ref() == boxes
                    && saved_paths.len() == paths.len()
                    && saved_paths
                        .iter()
                        .zip(paths)
                        .all(|(saved, wanted)| saved.as_deref() == *wanted)
            }
        }
    }

    fn byte_cost(&self) -> usize {
        match self {
            Self::Single(_, path) => path.as_deref().map_or(0, str::len),
            Self::Group(boxes, paths) => {
                boxes.len() * size_of::<LensBox>()
                    + paths.len() * size_of::<Option<Box<str>>>()
                    + paths
                        .iter()
                        .filter_map(|path| path.as_deref())
                        .map(str::len)
                        .sum::<usize>()
            }
        }
    }
}

struct LensKey {
    hash: u64,
    head: LensHead,
    panels: LensPanels,
}

impl LensKey {
    fn from_parts(hash: u64, head: LensHead, boxes: &[LensBox], paths: &[Option<&str>]) -> Self {
        Self {
            hash,
            head,
            panels: LensPanels::from_slices(boxes, paths),
        }
    }

    fn matches(&self, hash: u64, head: LensHead, boxes: &[LensBox], paths: &[Option<&str>]) -> bool {
        self.hash == hash && self.head == head && self.panels.matches(boxes, paths)
    }

    fn byte_cost(&self) -> usize {
        self.panels.byte_cost()
    }
}

#[derive(Clone)]
struct GlyphCoverage {
    origin: [i64; 2],
    size: [i64; 2],
    coverage: Rc<[u8]>,
}

type GlyphKey = (RenderGlyphParams, bool);

#[derive(Clone)]
struct CachedGlyph {
    used: u64,
    glyph: Option<GlyphCoverage>,
}

#[derive(Default)]
struct LabelScratch {
    system: Weak<WindowTextSystem>,
    family: Option<SharedString>,
    glyph_cache: HashMap<GlyphKey, CachedGlyph>,
    glyph_order: VecDeque<(u64, GlyphKey)>,
    glyph_bytes: usize,
    glyph_tick: u64,
    glyphs: Vec<Glyph>,
    mask: Vec<u8>,
}

impl LabelScratch {
    fn bind_system(&mut self, system: &Rc<WindowTextSystem>) {
        let same = self
            .system
            .upgrade()
            .is_some_and(|known| Rc::ptr_eq(&known, system));
        if !same {
            self.glyph_cache.clear();
            self.glyph_order.clear();
            self.glyph_bytes = 0;
            self.glyph_tick = 0;
            self.system = Rc::downgrade(system);
        }
    }

    fn compact_glyph_order(&mut self) {
        if self.glyph_order.len() <= MAX_CACHED_GLYPHS * 4 {
            return;
        }
        self.glyph_order.clear();
        self.glyph_order.extend(
            self.glyph_cache
                .iter()
                .map(|(key, entry)| (entry.used, key.clone())),
        );
        self.glyph_order
            .make_contiguous()
            .sort_unstable_by_key(|(used, _)| *used);
    }

    fn shared_family(&mut self, family: &str) -> SharedString {
        if let Some(cached) = &self.family
            && cached.as_ref() == family
        {
            return cached.clone();
        }
        let shared = SharedString::from(family);
        self.family = Some(shared.clone());
        shared
    }

    fn resolve_glyph(
        &mut self,
        system: &WindowTextSystem,
        params: RenderGlyphParams,
        light: bool,
        color: Hsla,
    ) -> Option<GlyphCoverage> {
        let key = (params, light);
        if let Some(cached) = self.glyph_cache.get_mut(&key) {
            self.glyph_tick += 1;
            cached.used = self.glyph_tick;
            let result = cached.glyph.clone();
            self.glyph_order.push_back((self.glyph_tick, key));
            self.compact_glyph_order();
            return result;
        }
        let decoded = system
            .glyph_coverage(&key.0, color)
            .ok()
            .and_then(|(bounds, coverage)| {
                let size = [bounds.size.width.0, bounds.size.height.0].map(i64::from);
                (size[0] > 0 && size[1] > 0 && coverage.len() as i64 == size[0] * size[1]).then(
                    || GlyphCoverage {
                        origin: [i64::from(bounds.origin.x.0), i64::from(bounds.origin.y.0)],
                        size,
                        coverage: coverage.into(),
                    },
                )
            });
        let cost = decoded.as_ref().map_or(0, |g| g.coverage.len());
        if cost <= MAX_CACHED_GLYPH_BYTES {
            while (self.glyph_cache.len() >= MAX_CACHED_GLYPHS
                || self.glyph_bytes + cost > MAX_CACHED_GLYPH_BYTES)
                && !self.glyph_cache.is_empty()
            {
                let Some((used, oldest)) = self.glyph_order.pop_front() else {
                    break;
                };
                if !self
                    .glyph_cache
                    .get(&oldest)
                    .is_some_and(|entry| entry.used == used)
                {
                    continue;
                }
                if let Some(removed) = self.glyph_cache.remove(&oldest)
                    && let Some(glyph) = removed.glyph
                {
                    self.glyph_bytes -= glyph.coverage.len();
                }
            }
            self.glyph_tick += 1;
            self.glyph_bytes += cost;
            self.glyph_order.push_back((self.glyph_tick, key.clone()));
            self.glyph_cache.insert(
                key,
                CachedGlyph {
                    used: self.glyph_tick,
                    glyph: decoded.clone(),
                },
            );
            self.compact_glyph_order();
        }
        decoded
    }
}

thread_local! {
    static WINDOW_EFFECTS: Cell<Option<bool>> = const { Cell::new(None) };
    static SOFTWARE: Cell<Option<(f64, bool)>> = const { Cell::new(None) };
    static PROGRAMS: RefCell<ProgramCache> = RefCell::default();
    static SCRATCH: RefCell<LabelScratch> = RefCell::default();
}

pub fn reset() {
    crate::glass::reset();
    WINDOW_EFFECTS.set(None);
    SOFTWARE.set(None);
    PROGRAMS.with_borrow_mut(|cache| *cache = ProgramCache::default());
    SCRATCH.with_borrow_mut(|scratch| *scratch = LabelScratch::default());
}

pub(crate) fn resolve_lens(
    head: LensHead,
    boxes: &[LensBox],
    paths: &[Option<&str>],
    build: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Glass> {
    let hash = hash_lens(head, boxes, paths);
    if let Some(hit) = PROGRAMS.with_borrow_mut(|cache| cache.lookup_lens(hash, head, boxes, paths))
    {
        return Some(hit);
    }
    #[cfg(test)]
    PROGRAMS.with_borrow_mut(|cache| cache.lens_builds += 1);
    let bytes = build()?;
    let key_cost = lens_key_bytes(boxes, paths);
    let lens = (bytes.len().saturating_add(key_cost) <= MAX_PROGRAM_BYTES)
        .then(|| LensKey::from_parts(hash, head, boxes, paths));
    let resolved = PROGRAMS.with_borrow_mut(|cache| cache.resolve_entry(&bytes, lens));
    if resolved.is_none() {
        eprintln!("Loom glass: rejected a program of {} bytes", bytes.len());
    }
    resolved
}

#[cfg(test)]
pub(crate) fn cached_lens_totals() -> (usize, usize) {
    PROGRAMS.with_borrow(|cache| {
        let count = cache.entries.iter().filter(|entry| entry.lens.is_some()).count();
        (count, cache.lens_builds)
    })
}

#[ffi_export]
pub fn loom_tab_pickup(handle: u64, time: f64, mut values: c_slice::Mut<'_, f64>) -> bool {
    if !time.is_finite() || values.len() != 7 {
        return false;
    }
    let Some(Some(lens)) = loom_bridge::with_page_snapshot(handle, |page| page.layout.picked_tab_lens(time)) else {
        return false;
    };
    values.copy_from_slice(&lens);
    true
}

#[ffi_export]
pub fn loom_glass(program: c_slice::Ref<'_, u8>) -> bool {
    let Some(glass) = PROGRAMS.with_borrow_mut(|cache| cache.resolve(&program)) else {
        eprintln!("Loom glass: rejected a program of {} bytes", program.len());
        return false;
    };
    stage::glass(glass);
    true
}

#[cfg(feature = "capture")]
pub fn is_allowed() -> bool {
    static ALLOWED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("LOOM_HOST_EFFECTS").is_none_or(|value| value != "0"));
    *ALLOWED
}

#[cfg(not(feature = "capture"))]
pub fn is_allowed() -> bool {
    true
}

const PREPARED: [(u32, u32); 11] = [(1, 1), (4, 12), (2, 3), (3, 9), (2, 2), (3, 5), (4, 10), (4, 11), (4, 13), (7, 21), (7, 22)];

pub fn prepare(window: &gpui::Window) {
    prepare_programs(|shader, points| window.prepare_effect_shader(shader, points));
}

fn prepare_programs(mut prepare: impl FnMut(gpui::EffectShader, gpui::EffectEntryPoints)) {
    for (shader, entry) in PREPARED {
        if let Some((shader, points)) = crate::glass::program(shader, entry) {
            prepare(shader, points);
        }
    }
    super::blend::prepare(&mut prepare);
    super::group::prepare(prepare);
}

pub fn set_window_effects(supported: bool) {
    WINDOW_EFFECTS.set(Some(supported));
}

#[ffi_export]
pub fn loom_glass_supported() -> bool {
    WINDOW_EFFECTS
        .get()
        .unwrap_or(is_allowed())
}

const RENDERER_ASKED_EVERY: f64 = 1.;

pub fn ask_renderer(time: f64, software: impl FnOnce() -> Option<bool>) {
    if SOFTWARE.get().is_some_and(|(asked, _)| (0. ..RENDERER_ASKED_EVERY).contains(&(time - asked))) {
        return;
    }
    if let Some(software) = software() {
        SOFTWARE.set(Some((time, software)));
    }
}

#[ffi_export]
pub fn loom_renderer_is_software() -> bool {
    SOFTWARE.get().is_some_and(|(_, software)| software)
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct LoomLabelMask {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub advance: f32,
}

struct Glyph {
    origin: [i64; 2],
    size: [i64; 2],
    coverage: Rc<[u8]>,
}

struct Label<'a> {
    text: &'a str,
    face: Font,
    size: f32,
    scale: f32,
    origin: [f32; 2],
    light: bool,
}

fn clean_line(text: &str) -> Cow<'_, str> {
    if text.bytes().any(|b| matches!(b, b'\n' | b'\r')) {
        Cow::Owned(text.replace(['\n', '\r'], " "))
    } else {
        Cow::Borrowed(text)
    }
}

fn reset_mask_buffer(mask: &mut Vec<u8>, needed: usize) {
    mask.clear();
    if mask.capacity() > MAX_MASK_SCRATCH && needed <= mask.capacity() / 4 {
        mask.shrink_to(needed);
    }
}

struct MaskBounds {
    low: [i64; 2],
    high: [i64; 2],
}

impl MaskBounds {
    fn empty() -> Self {
        Self { low: [i64::MAX; 2], high: [i64::MIN; 2] }
    }

    fn include(&mut self, glyph: &Glyph) -> bool {
        for axis in 0..2 {
            self.low[axis] = self.low[axis].min(glyph.origin[axis]);
            self.high[axis] = self.high[axis].max(glyph.origin[axis] + glyph.size[axis]);
            if self.high[axis].saturating_sub(self.low[axis]) > MAX_MASK_SIDE {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
fn compose_into(glyphs: &[Glyph], mask: &mut Vec<u8>) -> Option<([i64; 2], [i64; 2])> {
    let mut bounds = MaskBounds::empty();
    if !glyphs.iter().all(|glyph| bounds.include(glyph)) {
        reset_mask_buffer(mask, 0);
        return None;
    }
    compose_bounded(glyphs, bounds, mask)
}

fn compose_bounded(glyphs: &[Glyph], bounds: MaskBounds, mask: &mut Vec<u8>) -> Option<([i64; 2], [i64; 2])> {
    if glyphs.is_empty() {
        reset_mask_buffer(mask, 0);
        return None;
    }
    let MaskBounds { low, high } = bounds;
    let extent = [high[0] - low[0], high[1] - low[1]];
    let [width, height] = extent;
    let needed = (width * height) as usize;
    reset_mask_buffer(mask, needed);
    mask.resize(needed, 0);
    let mut right = 0;
    for glyph in glyphs {
        let x = (glyph.origin[0] - low[0]) as usize;
        let y = (glyph.origin[1] - low[1]) as usize;
        let stride = glyph.size[0] as usize;
        let clear = x >= right;
        right = right.max(x + stride);
        let rows = mask[y * width as usize..].chunks_exact_mut(width as usize);
        for (row, source) in rows.zip(glyph.coverage.chunks_exact(stride)) {
            let dest = &mut row[x..x + stride];
            if clear {
                dest.copy_from_slice(source);
                continue;
            }
            for (under, &over) in dest.iter_mut().zip(source) {
                let [a, b] = [u32::from(over), u32::from(*under)];
                *under = (a + (b * (255 - a) + 127) / 255) as u8;
            }
        }
    }
    Some((low, extent))
}

#[cfg(test)]
fn compose(glyphs: &[Glyph]) -> Option<([i64; 2], [i64; 2], Vec<u8>)> {
    let mut mask = Vec::new();
    let (low, extent) = compose_into(glyphs, &mut mask)?;
    Some((low, extent, mask))
}

fn rasterize(system: &WindowTextSystem, label: Label, scratch: &mut LabelScratch) -> LoomLabelMask {
    let line = clean_line(label.text);
    let color: Hsla = if label.light { white() } else { black() };
    let run = TextRun {
        len: line.len(),
        font: label.face,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = text::layout_line(system, &line, px(label.size), &[run]);
    let advance = f32::from(shaped.width);
    let variants = f32::from(SUBPIXEL_VARIANTS_X);
    scratch.glyphs.clear();
    let mut bounds = MaskBounds::empty();
    'runs: for run in &shaped.runs {
        for glyph in run.glyphs.iter() {
            let x = ((label.origin[0] + f32::from(glyph.position.x)) * label.scale * variants)
                .round()
                / variants;
            let y = ((label.origin[1] + f32::from(glyph.position.y)) * label.scale).round();
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size: shaped.font_size,
                subpixel_variant: point(((x - x.floor()) * variants) as u8, 0),
                scale_factor: label.scale,
                is_emoji: false,
                subpixel_rendering: false,
                dilation: 0,
            };
            let Some(resolved) = scratch.resolve_glyph(system, params, label.light, color) else {
                continue;
            };
            let glyph = Glyph {
                origin: [
                    x.floor() as i64 + resolved.origin[0],
                    y as i64 + resolved.origin[1],
                ],
                size: resolved.size,
                coverage: resolved.coverage,
            };
            if !bounds.include(&glyph) {
                scratch.glyphs.clear();
                break 'runs;
            }
            scratch.glyphs.push(glyph);
        }
    }
    let glyph_count = scratch.glyphs.len();
    let composed = compose_bounded(&scratch.glyphs, bounds, &mut scratch.mask);
    scratch.glyphs.clear();
    if scratch.glyphs.capacity() > MAX_GLYPH_SCRATCH
        && glyph_count <= scratch.glyphs.capacity() / 4
    {
        scratch.glyphs.shrink_to(glyph_count);
    }
    let mut mask = LoomLabelMask {
        advance,
        ..Default::default()
    };
    if let Some((low, extent)) = composed {
        mask.x = low[0] as i32;
        mask.y = low[1] as i32;
        mask.width = extent[0] as u32;
        mask.height = extent[1] as u32;
    }
    mask
}

#[ffi_export]
pub fn loom_label_mask(
    text: char_p::Ref<'_>,
    family: char_p::Ref<'_>,
    size: f32,
    weight: f32,
    flags: u32,
    scale: f32,
    x: f32,
    y: f32,
    light: bool,
) -> LoomLabelMask {
    label_mask(text.to_str(), family.to_str(), size, weight, flags, scale, [x, y], light)
}

pub(super) fn label_mask(text: &str, family: &str, size: f32, weight: f32, flags: u32, scale: f32, [x, y]: [f32; 2], light: bool) -> LoomLabelMask {
    let system = text::system();
    SCRATCH.with_borrow_mut(|scratch| match system {
        Some(system) if text.len() <= MAX_LABEL && !text.is_empty() => {
            scratch.bind_system(&system);
            let mut face = text::text_font(scratch.shared_family(family), weight, flags, 0.);
            text::add_fallbacks(&mut face, text);
            let label = Label {
                text,
                face,
                size: text::finite(size).clamp(1., 400.),
                scale: text::finite(scale).clamp(0.5, 8.),
                origin: [text::finite(x), text::finite(y)],
                light,
            };
            rasterize(&system, label, scratch)
        }
        _ => {
            reset_mask_buffer(&mut scratch.mask, 0);
            LoomLabelMask::default()
        }
    })
}

#[ffi_export]
pub fn loom_label_mask_read(mut pixels: c_slice::Mut<'_, u8>) -> bool {
    SCRATCH.with_borrow(|scratch| {
        let mask = &scratch.mask;
        let fits = !mask.is_empty() && mask.len() == pixels.len();
        if fits {
            pixels.copy_from_slice(mask);
        }
        fits
    })
}

#[cfg(test)]
fn cached_program_totals() -> (usize, usize) {
    PROGRAMS.with_borrow(|cache| (cache.entries.len(), cache.bytes))
}

#[cfg(test)]
fn mask_ptr_and_cap() -> (usize, usize) {
    SCRATCH.with_borrow(|scratch| (scratch.mask.as_ptr() as usize, scratch.mask.capacity()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::surface;

    fn glyph(origin: [i64; 2], coverage: u8) -> Glyph {
        Glyph {
            origin,
            size: [2, 1],
            coverage: vec![coverage; 2].into(),
        }
    }

    fn sample_program(id: u32, byte: u8, pixel_side: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut word = |v: u32| out.extend_from_slice(&v.to_le_bytes());
        word(0x4c47_4c31);
        for v in [0_f32, 0., 64., 64.] {
            word(v.to_bits());
        }
        for v in [0_u32, 1, 0] {
            word(v);
        }
        let len = (pixel_side as usize) * (pixel_side as usize) * 4;
        for v in [id, 0, pixel_side, pixel_side, 0, 1, 0, len as u32] {
            word(v);
        }
        out.resize(out.len() + len, byte);
        out
    }

    fn resolve_direct(bytes: &[u8]) -> Option<Glass> {
        PROGRAMS.with_borrow_mut(|cache| cache.resolve(bytes))
    }

    #[test]
    fn the_first_group_has_all_its_programs() {
        let mut draws = Vec::new();
        prepare_programs(|shader, entry| {
            if let gpui::EffectEntryPoints::Draw { vertex, fragment } = entry {
                draws.push((shader.label, vertex, fragment));
            }
        });
        for line in include_str!("group.wgsl").lines() {
            if let Some((name, _)) = line.strip_prefix("@fragment fn ").and_then(|s| s.split_once('(')) {
                assert!(draws.contains(&("group", "group_vert", name)), "{name}");
            }
        }
        assert!(draws.contains(&("mix", "blend_vert", "mix_frag")));
    }

    #[test]
    fn overlapping_glyphs_add_their_coverage() {
        let (low, extent, mask) = compose(&[glyph([-1, 3], 128), glyph([0, 3], 128)]).unwrap();
        assert_eq!((low, extent), ([-1, 3], [3, 1]));
        assert_eq!(mask, [128, 192, 128]);
        assert!(compose(&[]).is_none());
        assert!(compose(&[glyph([0, 0], 1), glyph([100_000, 0], 1)]).is_none());
    }

    #[test]
    fn a_window_without_effects_answers_that_glass_is_unsupported() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        assert!(loom_glass_supported());
        set_window_effects(false);
        assert!(!loom_glass_supported());
        set_window_effects(true);
        assert!(loom_glass_supported());
        reset();
    }

    #[test]
    fn the_renderer_is_asked_again_and_keeps_its_answer_while_the_device_is_away() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        assert!(!loom_renderer_is_software());
        ask_renderer(5., || Some(true));
        assert!(loom_renderer_is_software());
        ask_renderer(5.5, || unreachable!());
        ask_renderer(6., || None);
        assert!(loom_renderer_is_software());
        ask_renderer(6.1, || Some(false));
        assert!(!loom_renderer_is_software());
        ask_renderer(2., || Some(true));
        assert!(loom_renderer_is_software());
        reset();
        assert!(!loom_renderer_is_software());
    }

    #[test]
    fn the_last_surface_releases_glass_images_and_label_pixels() {
        use crate::desktop::surface;
        let _guard = crate::desktop::media::tests::exclusive();
        surface::opened();
        surface::opened();
        let image = Rc::downgrade(&crate::glass::tests::cached_image());
        SCRATCH.with_borrow_mut(|scratch| scratch.mask = vec![7, 9]);
        let mut pixels = [0; 2];
        surface::closed();
        assert!(image.upgrade().is_some());
        assert!(loom_label_mask_read((&mut pixels[..]).into()));
        surface::closed();
        assert!(image.upgrade().is_none());
        assert!(!loom_label_mask_read((&mut pixels[..]).into()));
    }

    #[test]
    fn mask_is_read_only_into_a_buffer_of_its_size() {
        let _guard = crate::desktop::media::tests::exclusive();
        SCRATCH.with_borrow_mut(|scratch| scratch.mask = vec![7, 9]);
        let mut small = [0u8; 1];
        assert!(!loom_label_mask_read((&mut small[..]).into()));
        let mut exact = [0u8; 2];
        assert!(loom_label_mask_read((&mut exact[..]).into()));
        assert_eq!(exact, [7, 9]);
        reset();
    }

    #[test]
    fn changing_foregrounds_do_not_fill_the_shared_program_or_image_cache() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        for color in 0..8 {
            assert!(Glass::with_content(&sample_program(42, color, 64)).is_some());
        }
        assert_eq!(cached_program_totals(), (0, 0));
        assert_eq!(crate::glass::cached_totals(), (0, 0));
        reset();
    }

    #[test]
    fn identical_programs_reuse_their_decoded_effect_and_modified_bytes_rebuild() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        let prog_a = sample_program(10, 0x2a, 8);
        let prog_b = sample_program(10, 0x2b, 8);

        let first = resolve_direct(&prog_a).unwrap();
        let second = resolve_direct(&prog_a).unwrap();
        assert!(Rc::ptr_eq(&first.effect, &second.effect));
        assert!(Rc::ptr_eq(&first.program, &second.program));
        assert!(first == second);
        assert_eq!(cached_program_totals(), (1, prog_a.len()));

        let modified = resolve_direct(&prog_b).unwrap();
        assert!(!Rc::ptr_eq(&first.effect, &modified.effect));
        assert!(first != modified);
        assert_eq!(cached_program_totals(), (2, prog_a.len() + prog_b.len()));

        assert!(!loom_glass(prog_a[..prog_a.len() - 1].into()));
        assert_eq!(cached_program_totals(), (2, prog_a.len() + prog_b.len()));
        reset();
    }

    #[test]
    fn decoded_program_cache_evicts_within_entry_and_byte_bounds_and_skips_oversized_programs() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        let kept_bytes = sample_program(1, 7, 4);
        let kept = resolve_direct(&kept_bytes).unwrap();
        for id in 2..=MAX_PROGRAMS as u32 {
            assert!(resolve_direct(&sample_program(id, (id & 0xff) as u8, 4)).is_some());
        }
        assert_eq!(cached_program_totals().0, MAX_PROGRAMS);

        let touched = resolve_direct(&kept_bytes).unwrap();
        assert!(Rc::ptr_eq(&kept.effect, &touched.effect));

        let oldest_bytes = sample_program(2, 2, 4);
        for id in 100..110 {
            assert!(resolve_direct(&sample_program(id, 1, 4)).is_some());
            assert_eq!(cached_program_totals().0, MAX_PROGRAMS);
            let again = resolve_direct(&kept_bytes).unwrap();
            assert!(Rc::ptr_eq(&kept.effect, &again.effect));
        }
        let rebuilt_oldest = resolve_direct(&oldest_bytes).unwrap();
        assert!(!Rc::ptr_eq(&kept.effect, &rebuilt_oldest.effect));

        reset();
        for id in 200..205 {
            assert!(resolve_direct(&sample_program(id, 3, 640)).is_some());
            assert!(cached_program_totals().1 <= MAX_PROGRAM_BYTES);
        }
        let before_huge = cached_program_totals();
        assert!(before_huge.0 >= 2);
        let huge = sample_program(999, 5, 1100);
        assert!(huge.len() > MAX_PROGRAM_BYTES);
        let huge_glass = resolve_direct(&huge).unwrap();
        let huge_again = resolve_direct(&huge).unwrap();
        assert!(!Rc::ptr_eq(&huge_glass.effect, &huge_again.effect));
        assert!(huge_glass == huge_again);
        assert_eq!(cached_program_totals(), before_huge);
        reset();
    }

    #[test]
    fn surface_recycle_clears_decoded_programs_image_cache_label_scratch_and_window_effects() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        set_window_effects(false);
        assert!(loom_glass(sample_program(42, 9, 64).as_slice().into()));
        let recycle_head = LensHead {
            flags: lens_flags(false, false, false, true),
            tint: None,
            viewport: [390_f64.to_bits(), 700_f64.to_bits()],
            scale: 1_f64.to_bits(),
            zoom: 1_f64.to_bits(),
            alpha: 1_f64.to_bits(),
            spacing: None,
            optics: [None; 5],
        };
        let recycle_box = LensBox {
            frame: [0., 0., 64., 64.].map(f64::to_bits),
            radius: 16_f64.to_bits(),
            stretch: [1_f64.to_bits(); 2],
        };
        assert!(resolve_lens(recycle_head, &[recycle_box], &[None], || Some(sample_program(43, 8, 8))).is_some());
        SCRATCH.with_borrow_mut(|scratch| {
            let _ = scratch.shared_family("IBM Plex Sans");
            scratch.mask = vec![1; 4096];
            scratch.glyphs.reserve(32);
        });
        assert!(crate::glass::cached_totals().0 > 0);
        assert!(crate::glass::cached_totals().1 > 0);
        assert!(cached_program_totals().0 > 0);
        assert_eq!(cached_lens_totals().0, 1);
        assert!(mask_ptr_and_cap().1 >= 4096);

        surface::recycle();

        assert_eq!(crate::glass::cached_totals(), (0, 0));
        assert_eq!(cached_program_totals(), (0, 0));
        assert_eq!(cached_lens_totals(), (0, 0));
        assert!(loom_glass_supported());
        SCRATCH.with_borrow(|scratch| {
            assert!(scratch.family.is_none());
            assert!(scratch.glyph_cache.is_empty());
            assert_eq!(scratch.glyph_bytes, 0);
            assert_eq!(scratch.mask.capacity(), 0);
            assert_eq!(scratch.glyphs.capacity(), 0);
        });
    }

    #[test]
    fn lens_cache_reuses_effects_rebuilds_on_key_changes_and_evicts_lru() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        let base_head = LensHead {
            flags: lens_flags(false, false, false, true),
            tint: None,
            viewport: [390_f64.to_bits(), 700_f64.to_bits()],
            scale: 1_f64.to_bits(),
            zoom: 1_f64.to_bits(),
            alpha: 1_f64.to_bits(),
            spacing: None,
            optics: [None; 5],
        };
        let base_box = LensBox {
            frame: [12., 12., 366., 44.].map(f64::to_bits),
            radius: 22_f64.to_bits(),
            stretch: [1_f64.to_bits(); 2],
        };
        let first = resolve_lens(base_head, &[base_box], &[None], || {
            Some(sample_program(1, 0x11, 4))
        })
        .unwrap();
        let again = resolve_lens(base_head, &[base_box], &[None], || {
            panic!("cached lens rebuilt")
        })
        .unwrap();
        assert!(Rc::ptr_eq(&first.effect, &again.effect));
        assert_eq!(cached_lens_totals(), (1, 1));

        let variants: &[(LensHead, LensBox, Option<&str>)] = &[
            (LensHead { flags: lens_flags(true, false, false, true), ..base_head }, base_box, None),
            (LensHead { tint: Some([1., 0., 0., 0.3].map(f64::to_bits)), ..base_head }, base_box, None),
            (LensHead { viewport: [360_f64.to_bits(), 700_f64.to_bits()], ..base_head }, base_box, None),
            (LensHead { scale: 2_f64.to_bits(), ..base_head }, base_box, None),
            (LensHead { zoom: 0.5_f64.to_bits(), ..base_head }, base_box, None),
            (LensHead { alpha: 0.5_f64.to_bits(), ..base_head }, base_box, None),
            (LensHead { spacing: Some(12_f64.to_bits()), ..base_head }, base_box, None),
            (LensHead { optics: [None, None, None, Some(0.5_f64.to_bits()), None], ..base_head }, base_box, None),
            (LensHead { optics: [None, None, None, Some(1_f64.to_bits()), None], ..base_head }, base_box, None),
            (base_head, LensBox { frame: [12., 13., 366., 44.].map(f64::to_bits), ..base_box }, None),
            (base_head, LensBox { radius: 16_f64.to_bits(), ..base_box }, None),
            (base_head, LensBox { stretch: [1.02, 0.97].map(f64::to_bits), ..base_box }, None),
            (base_head, base_box, Some("M0 0L10 10Z")),
        ];
        for (i, &(head, panel, path)) in variants.iter().enumerate() {
            let built = resolve_lens(head, &[panel], &[path], || {
                Some(sample_program(10 + i as u32, (0x20 + i) as u8, 4))
            })
            .unwrap();
            assert!(!Rc::ptr_eq(&first.effect, &built.effect));
            assert_eq!(cached_lens_totals().1, 2 + i);
        }

        reset();
        let kept = resolve_lens(base_head, &[base_box], &[None], || Some(sample_program(1, 7, 4))).unwrap();
        for id in 0..MAX_PROGRAMS as u32 {
            let panel = LensBox { frame: [500. + f64::from(id), 0., 40., 40.].map(f64::to_bits), ..base_box };
            assert!(resolve_lens(base_head, &[panel], &[None], || None).is_none());
        }
        assert!(resolve_lens(base_head, &[LensBox { frame: [900., 0., 40., 40.].map(f64::to_bits), ..base_box }], &[None], || Some(vec![0, 1, 2])).is_none());
        let survived = resolve_lens(base_head, &[base_box], &[None], || panic!("failed builds displaced valid lens")).unwrap();
        assert!(Rc::ptr_eq(&kept.effect, &survived.effect));
        assert_eq!(cached_program_totals().0, 1);

        reset();
        let kept = resolve_lens(base_head, &[base_box], &[None], || Some(sample_program(1, 7, 4))).unwrap();
        for id in 1..MAX_PROGRAMS as u32 {
            let panel = LensBox { frame: [f64::from(id), 0., 40., 40.].map(f64::to_bits), ..base_box };
            assert!(resolve_lens(base_head, &[panel], &[None], || Some(sample_program(1 + id, 1, 4))).is_some());
        }
        assert_eq!(cached_lens_totals().0, MAX_PROGRAMS);
        let touched = resolve_lens(base_head, &[base_box], &[None], || panic!("evicted active entry")).unwrap();
        assert!(Rc::ptr_eq(&kept.effect, &touched.effect));
        for id in 0..8u32 {
            let panel = LensBox { frame: [100. + f64::from(id), 0., 40., 40.].map(f64::to_bits), ..base_box };
            assert!(resolve_lens(base_head, &[panel], &[None], || Some(sample_program(200 + id, 2, 4))).is_some());
            assert_eq!(cached_lens_totals().0, MAX_PROGRAMS);
        }
        let still = resolve_lens(base_head, &[base_box], &[None], || panic!("lru evicted kept")).unwrap();
        assert!(Rc::ptr_eq(&kept.effect, &still.effect));

        reset();
        let huge_head = LensHead { scale: 3_f64.to_bits(), ..base_head };
        let huge_a = resolve_lens(huge_head, &[base_box], &[None], || Some(sample_program(999, 5, 1100))).unwrap();
        let huge_b = resolve_lens(huge_head, &[base_box], &[None], || Some(sample_program(999, 5, 1100))).unwrap();
        assert!(!Rc::ptr_eq(&huge_a.effect, &huge_b.effect));
        assert_eq!(cached_program_totals(), (0, 0));
        assert_eq!(cached_lens_totals(), (0, 2));

        reset();
        let first_large_box = LensBox { frame: [0., 0., 640., 640.].map(f64::to_bits), ..base_box };
        let first_large = resolve_lens(base_head, &[first_large_box], &[None], || Some(sample_program(300, 1, 640))).unwrap();
        let weak_first = Rc::downgrade(&first_large.effect);
        drop(first_large);
        for id in 1..6u32 {
            let panel = LensBox { frame: [f64::from(id), 0., 640., 640.].map(f64::to_bits), ..base_box };
            assert!(resolve_lens(base_head, &[panel], &[None], || Some(sample_program(300 + id, id as u8, 640))).is_some());
            assert!(cached_program_totals().1 <= MAX_PROGRAM_BYTES);
        }
        assert!(weak_first.upgrade().is_none());
        let rebuilt_first = resolve_lens(base_head, &[first_large_box], &[None], || Some(sample_program(300, 1, 640))).unwrap();
        assert!(cached_program_totals().1 <= MAX_PROGRAM_BYTES);
        assert_eq!(cached_lens_totals().1, 7);
        drop(rebuilt_first);

        reset();
        let first_prog = sample_program(401, 1, 4);
        let middle_prog = sample_program(402, 2, 1023);
        let last_prog = sample_program(403, 3, 4);
        assert!(resolve_direct(&first_prog).is_some());
        assert!(resolve_direct(&middle_prog).is_some());
        let last_glass = resolve_direct(&last_prog).unwrap();
        assert!(resolve_direct(&middle_prog).is_some());
        let long_path = "M0 0L1 1Z".repeat(800);
        let updated = resolve_lens(base_head, &[base_box], &[Some(&long_path)], || {
            Some(last_prog.clone())
        })
        .unwrap();
        assert!(Rc::ptr_eq(&last_glass.effect, &updated.effect));
        assert!(cached_program_totals().1 <= MAX_PROGRAM_BYTES);
        let reused = resolve_lens(base_head, &[base_box], &[Some(&long_path)], || {
            panic!("attached key evicted during swap_remove")
        })
        .unwrap();
        assert!(Rc::ptr_eq(&last_glass.effect, &reused.effect));
        reset();
    }

    #[test]
    fn label_mask_borrows_clean_lines_replaces_breaks_and_reuses_or_shrinks_scratch() {
        let clean = "All Chats";
        match clean_line(clean) {
            Cow::Borrowed(borrowed) => assert_eq!(borrowed.as_ptr(), clean.as_ptr()),
            Cow::Owned(_) => panic!("allocated for clean text"),
        }
        assert_eq!(
            clean_line("First\nSecond\rThird\r\nFourth"),
            Cow::Owned::<str>("First Second Third  Fourth".into())
        );

        let mut mask = Vec::with_capacity(2048);
        let small_glyph = [Glyph {
            origin: [0, 0],
            size: [16, 16],
            coverage: vec![200; 256].into(),
        }];
        assert!(compose_into(&small_glyph, &mut mask).is_some());
        let ptr = mask.as_ptr();
        let cap = mask.capacity();
        assert!(compose_into(&small_glyph, &mut mask).is_some());
        assert_eq!(mask.as_ptr(), ptr);
        assert_eq!(mask.capacity(), cap);

        let large_glyph = [Glyph {
            origin: [0, 0],
            size: [400, 400],
            coverage: vec![100; 160_000].into(),
        }];
        assert!(compose_into(&large_glyph, &mut mask).is_some());
        let peak_cap = mask.capacity();
        assert!(peak_cap > MAX_MASK_SCRATCH);

        let medium_glyph = [Glyph {
            origin: [0, 0],
            size: [240, 240],
            coverage: vec![100; 57_600].into(),
        }];
        assert!(compose_into(&medium_glyph, &mut mask).is_some());
        assert_eq!(mask.capacity(), peak_cap);

        assert!(compose_into(&small_glyph, &mut mask).is_some());
        assert!(mask.capacity() <= MAX_MASK_SCRATCH);
    }

    #[test]
    fn label_mask_accepts_the_exact_limit_in_either_direction() {
        for sign in [-1, 1] {
            let at_limit = glyph([sign * (MAX_MASK_SIDE - 2), 0], 91);
            let (_, extent, pixels) = compose(&[glyph([0, 0], 73), at_limit]).unwrap();
            assert_eq!(extent, [MAX_MASK_SIDE, 1]);
            assert_eq!(pixels.len(), MAX_MASK_SIDE as usize);
            let outside = glyph([sign * (MAX_MASK_SIDE - 1), 0], 91);
            assert!(compose(&[glyph([0, 0], 73), outside]).is_none());
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn oversized_label_stops_resolving_glyphs_and_clears_the_previous_mask() {
        use gpui::{AppContext, TestAppContext, font};

        let _guard = crate::desktop::media::tests::exclusive();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(
            gpui::size(px(320.), px(240.)),
            crate::desktop::window::screen_view,
        );
        cx.update_window(handle.into(), |_, window, _| {
            let system = window.text_system();
            let mut scratch = LabelScratch::default();
            let render = |text: &str, scratch: &mut LabelScratch| {
                rasterize(system, Label {
                    text,
                    face: font("IBM Plex Sans"),
                    size: 96.,
                    scale: 1.,
                    origin: [0., 0.],
                    light: false,
                }, scratch)
            };
            let first = render("W", &mut scratch);
            assert!(!scratch.mask.is_empty());
            let start = scratch.glyph_tick;
            let long = "W".repeat(256);
            let rejected = render(&long, &mut scratch);
            assert!(rejected.advance > MAX_MASK_SIDE as f32);
            assert_eq!((rejected.width, rejected.height), (0, 0));
            assert!(scratch.mask.is_empty());
            assert!(scratch.glyphs.is_empty());
            assert!(scratch.glyph_tick - start < long.len() as u64);
            let last = render("W", &mut scratch);
            assert_eq!(last, first);
            assert!(!scratch.mask.is_empty());
        })
        .unwrap();
        drop(cx);
        surface::recycle();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn label_mask_sanitizes_newlines_identically_to_spaces_and_reuses_mask_allocation() {
        use gpui::{AppContext, TestAppContext};

        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(
            gpui::size(px(320.), px(240.)),
            crate::desktop::window::screen_view,
        );
        cx.update_window(handle.into(), |_, window, _| {
            text::install(window.text_system().clone());
        })
        .unwrap();

        let with_breaks = loom_label_mask(
            c"Glass\nTab\rItem".into(),
            c"IBM Plex Sans".into(),
            14.,
            500.,
            0,
            2.,
            4.,
            24.,
            false,
        );
        let mut breaks_pixels = vec![0u8; (with_breaks.width * with_breaks.height) as usize];
        assert!(loom_label_mask_read((&mut breaks_pixels[..]).into()));
        let first_ptr = mask_ptr_and_cap().0;

        let with_spaces = loom_label_mask(
            c"Glass Tab Item".into(),
            c"IBM Plex Sans".into(),
            14.,
            500.,
            0,
            2.,
            4.,
            24.,
            false,
        );
        let mut spaces_pixels = vec![0u8; (with_spaces.width * with_spaces.height) as usize];
        assert!(loom_label_mask_read((&mut spaces_pixels[..]).into()));
        let second_ptr = mask_ptr_and_cap().0;

        assert_eq!(with_breaks, with_spaces);
        assert_eq!(breaks_pixels, spaces_pixels);
        assert_eq!(first_ptr, second_ptr);

        for px_size in 10..42 {
            let _ = loom_label_mask(
                c"ABCDEFGHIJKLMNOPQRSTUVWXYZ012345".into(),
                c"IBM Plex Sans".into(),
                px_size as f32,
                500.,
                0,
                2.,
                1.,
                24.,
                px_size % 2 == 0,
            );
            SCRATCH.with_borrow(|scratch| {
                assert!(scratch.glyph_cache.len() <= MAX_CACHED_GLYPHS);
                assert!(scratch.glyph_bytes <= MAX_CACHED_GLYPH_BYTES);
            });
        }
        drop(cx);
        surface::recycle();
    }
}

#[cfg(all(test, feature = "capture"))]
mod capture_tests {
    use super::*;
    use std::ffi::CString;

    thread_local! {
        static LABEL: RefCell<(LoomLabelMask, Vec<u8>)> = RefCell::default();
        static ACCEPTED: RefCell<Vec<bool>> = RefCell::default();
    }

    extern "C" fn frame(_: f32, _: f32, scale: f32, _: f64) {
        stage::loom_quad(0., 0., 32., 64., 0., 0., 0., 0., 0xff0000ff, 0., 0);
        stage::loom_quad(32., 0., 32., 64., 0., 0., 0., 0., 0x0000ffff, 0., 0);
        stage::loom_clip_push(0., 0., 64., 32.);
        let program = crate::glass::tests::shift_program((64. * scale) as u32, 16. * scale);
        let accepted =
            [&program[..], &program[..program.len() - 1]].map(|bytes| loom_glass(bytes.into()));
        ACCEPTED.set(accepted.to_vec());
        stage::loom_clip_pop();
        stage::loom_quad(4., 4., 8., 8., 0., 0., 0., 0., 0x00ff00ff, 0., 0);
        let mask = loom_label_mask(
            c"Glass".into(),
            c"IBM Plex Sans".into(),
            13.,
            500.,
            0,
            scale,
            10.,
            40.,
            false,
        );
        let mut pixels = vec![0u8; (mask.width * mask.height) as usize];
        if !pixels.is_empty() {
            assert!(loom_label_mask_read((&mut pixels[..]).into()));
        }
        LABEL.set((mask, pixels));
    }
    extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    extern "C" fn step(_: u32) -> bool {
        false
    }

    thread_local! {
        static PILLS: RefCell<Vec<&'static [u8]>> = RefCell::default();
    }

    extern "C" fn stripes(_: f32, _: f32, _: f32, _: f64) {
        for (i, colour) in [0xffffffffu32, 0x808080ff, 0x7daf8eff, 0x000000ff].into_iter().enumerate() {
            stage::loom_quad(i as f32 * 200., 0., 200., 300., 0., 0., 0., 0., colour, 0., 0);
        }
        PILLS.with_borrow(|pills| {
            for program in pills {
                assert!(loom_glass((*program).into()));
            }
        });
    }

    fn pills(programs: [&'static [u8]; 4]) -> [[u8; 3]; 4] {
        let _guard = crate::desktop::media::tests::exclusive();
        PILLS.set(programs.to_vec());
        let path = std::env::temp_dir().join(format!("loom-pills-{}.png", std::process::id()));
        let target = CString::new(path.to_str().unwrap()).unwrap();
        assert!(crate::desktop::window::loom_host_capture(target.as_c_str().into(), 800., 300., 1., stripes, mouse, scroll, key, step));
        let shot = image::open(&path).unwrap().to_rgba8();
        std::fs::remove_file(&path).unwrap();
        [100, 300, 500, 700].map(|x| {
            let [r, g, b, _] = shot.get_pixel(x, 150).0;
            [r, g, b]
        })
    }

    fn near(found: [[u8; 3]; 4], expected: [[u8; 3]; 4]) {
        for (found, expected) in found.into_iter().zip(expected) {
            assert!(found.into_iter().zip(expected).all(|(f, e)| f.abs_diff(e) <= 3), "{found:?} against {expected:?}");
        }
    }

    macro_rules! fixtures {
        ($look:literal) => {
            [
                include_bytes!(concat!("../glass/fixtures/regular-pill-", $look, "-0.bin")).as_slice(),
                include_bytes!(concat!("../glass/fixtures/regular-pill-", $look, "-1.bin")).as_slice(),
                include_bytes!(concat!("../glass/fixtures/regular-pill-", $look, "-2.bin")).as_slice(),
                include_bytes!(concat!("../glass/fixtures/regular-pill-", $look, "-3.bin")).as_slice(),
            ]
        };
    }

    #[test]
    fn a_light_pill_is_calculated_in_linear_light() {
        near(pills(fixtures!("day")), [[248; 3], [206; 3], [192, 223, 202], [191; 3]]);
    }

    #[test]
    fn a_light_pill_with_a_tint_has_its_colour() {
        near(pills(fixtures!("tint")), [[36, 129, 204], [31, 118, 188], [32, 120, 192], [29, 114, 183]]);
    }

    #[test]
    fn a_dark_pill_keeps_the_numbers_of_the_metal_glass() {
        near(pills(fixtures!("night")), [[181, 180, 180], [127; 3], [108, 160, 126], [20; 3]]);
    }

    #[test]
    fn a_shot_shows_glass_inside_its_clip_and_below_later_quads() {
        let _guard = crate::desktop::media::tests::exclusive();
        let path = std::env::temp_dir().join(format!("loom-glass-{}.png", std::process::id()));
        let target = CString::new(path.to_str().unwrap()).unwrap();
        let drawn = crate::desktop::window::loom_host_capture(
            target.as_c_str().into(),
            64.,
            64.,
            2.,
            frame,
            mouse,
            scroll,
            key,
            step,
        );
        assert!(drawn);
        let shot = image::open(&path).unwrap().to_rgba8();
        std::fs::remove_file(&path).unwrap();
        let pixel = |x: u32, y: u32| shot.get_pixel(x * 2, y * 2).0;
        assert_eq!(ACCEPTED.take(), [true, false]);
        assert_eq!(pixel(20, 20), [0, 0, 255, 255]);
        assert_eq!(pixel(20, 50), [255, 0, 0, 255]);
        assert_eq!(pixel(8, 8), [0, 255, 0, 255]);
        let (mask, pixels) = LABEL.take();
        assert!(
            mask.advance > 20. && mask.width > 40 && mask.height > 12,
            "{mask:?}"
        );
        assert!(
            (18..=24).contains(&mask.x) && (55..=72).contains(&mask.y),
            "{mask:?}"
        );
        assert!(pixels.contains(&255));
    }
}
