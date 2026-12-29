use super::stages;
use gpui::{
    App, Bounds, DecorationRun, DevicePixels, Font, FontFallbacks, FontFeatures, FontId, FontStyle, FontWeight, GlyphId, Hsla, LineLayout, Pixels, PlatformTextSystem, Point, RenderGlyphParams, ShapedGlyph, ShapedGlyphs, ShapedLine, ShapedRun, SharedString,
    SUBPIXEL_VARIANTS_X, TextAlign, TextRun, TextSystem, Window, WindowTextSystem, fill, font, point, px, rgba, size,
};
use icu_properties::{
    CodePointMapData,
    props::{BidiMirroringGlyph, LineBreak},
};
use icu_segmenter::{GraphemeClusterSegmenter, LineSegmenter};
use kept_lines::KeptLines;
pub(super) use kept_lines::ShownLines;
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, VecDeque},
    hash::{BuildHasherDefault, Hash, Hasher},
    ops::Range,
    rc::Rc,
    sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError},
};
use unicode_bidi::{BidiClass, BidiDataSource, BidiInfo, HardcodedBidiData, Level, ParagraphBidiInfo, ParagraphInfo, bidi_class, data_source::BidiMatchedOpeningBracket};

const ELLIPSIS: &str = "\u{2026}";
const MAX_TEXT: usize = 1 << 20;
const RASTER_STEPS: f32 = 4.;
const EMOJI_STEPS: f32 = 2.;
const SHORT_LINE: usize = 6;
const MAX_EMOJI_CACHE: usize = 256;
const MAX_EMOJI_BYTES: usize = 2 << 20;
const MAX_EMOJI_ENTRY_BYTES: usize = 256 << 10;

#[derive(Clone, PartialEq)]
struct Style {
    font: Font,
    size: f32,
    color: Hsla,
    gap: f32,
    underline: bool,
    strike: bool,
    kern: f32,
    attachment: Option<f32>,
    raw_flags: u32,
    asked: (SharedString, f32),
}

#[derive(PartialEq)]
struct Span {
    range: Range<usize>,
    style: Style,
}

struct Gap {
    glyph: usize,
    end: usize,
    width: f32,
}

struct Segment {
    x: f32,
    width: f32,
    start: usize,
    len: usize,
    text: SharedString,
    rtl: bool,
    layout: Option<Arc<LineLayout>>,
    styles: Vec<(usize, Style)>,
    gaps: Vec<Gap>,
    clusters: OnceCell<Vec<Cluster>>,
}

struct Cluster {
    index: usize,
    left: f32,
    right: f32,
    backward: bool,
    glyphs: u32,
    emoji: bool,
}

impl Cluster {
    fn all(layout: &LineLayout, text: &str, rtl: bool) -> Vec<Self> {
        let mut clusters: Vec<Self> = vec![];
        for glyph in layout.runs.iter().flat_map(|r| r.glyphs.iter()) {
            if clusters.last().is_none_or(|last| last.index != glyph.index) {
                let left = glyph.position.x.into();
                if let Some(last) = clusters.last_mut() {
                    last.right = left;
                }
                clusters.push(Self { index: glyph.index, left, right: layout.width.into(), backward: rtl, glyphs: 1, emoji: glyph.is_emoji });
            } else if let Some(last) = clusters.last_mut() {
                last.glyphs += 1;
                last.emoji |= glyph.is_emoji;
            }
        }
        clusters.sort_by_key(|cluster| cluster.index);
        clusters.dedup_by(|next, kept| {
            if next.index != kept.index {
                return false;
            }
            kept.left = kept.left.min(next.left);
            kept.right = kept.right.max(next.right);
            kept.glyphs += next.glyphs;
            kept.emoji |= next.emoji;
            true
        });
        let touches = |a: f32, b: f32| (a - b).abs() < 0.01;
        for i in 0..clusters.len() {
            let first = text.get(clusters[i].index..).and_then(|rest| rest.chars().next());
            clusters[i].backward = if let Some(first) = first.filter(|c| c.is_alphanumeric()) {
                first.is_alphabetic() && right_to_left(first.encode_utf8(&mut [0; 4]))
            } else {
                rtl || clusters.get(i + 1).is_some_and(|next| touches(next.right, clusters[i].left))
                    || i > 0 && touches(clusters[i - 1].left, clusters[i].right)
            };
        }
        clusters
    }
}

#[derive(Clone, PartialEq, Debug)]
struct Row {
    range: Range<usize>,
    cut: Option<Range<usize>>,
}

struct Line {
    row: Row,
    width: f32,
    segments: Vec<Segment>,
    reach_left: f32,
    reach_top: f32,
    reach_right: f32,
    reach_bottom: f32,
    max_size: f32,
    has_layout: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomTextGlyph {
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) start: u32,
    pub(crate) glyphs: u32,
    pub(crate) backwards: bool,
    pub(crate) emoji: bool,
}

impl LoomTextGlyph {
    pub(crate) fn edges(&self) -> [f32; 2] {
        [self.left, self.right]
    }
}

struct QuickClasses;

impl BidiDataSource for QuickClasses {
    fn bidi_class(&self, c: char) -> BidiClass {
        static NEAR: LazyLock<Vec<BidiClass>> = LazyLock::new(|| ('\0'..'\u{700}').map(bidi_class).collect());
        NEAR.get(c as usize).copied().unwrap_or_else(|| bidi_class(c))
    }

    fn bidi_matched_opening_bracket(&self, c: char) -> Option<BidiMatchedOpeningBracket> {
        if c < '\u{700}' && !matches!(c, '(' | ')' | '[' | ']' | '{' | '}') { None } else { HardcodedBidiData.bidi_matched_opening_bracket(c) }
    }
}

struct ReadingOrder {
    classes: Vec<BidiClass>,
    levels: Vec<Level>,
    paragraphs: Vec<ParagraphInfo>,
}

impl ReadingOrder {
    fn of(text: &str) -> Option<Rc<Self>> {
        right_to_left(text).then(|| {
            let order = || Rc::new(Self::new(text));
            STATE.with_borrow_mut(|s| if s.broken == text { s.order.get_or_insert_with(order).clone() } else { order() })
        })
    }

    fn new(text: &str) -> Self {
        let mut classes = vec![BidiClass::L; text.len()];
        let mut levels = vec![Level::ltr(); text.len()];
        let mut paragraphs = Vec::new();
        let mut start = 0;
        for paragraph in text.split_inclusive(|c| matches!(c, '\n' | '\u{c}' | '\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}')) {
            let end = start + paragraph.len();
            if reads_only_right_to_left(paragraph) {
                for (i, c) in paragraph.char_indices() {
                    classes[start + i..start + i + c.len_utf8()].fill(QuickClasses.bidi_class(c));
                }
                levels[start..end].fill(Level::rtl());
                paragraphs.push(ParagraphInfo { range: start..end, level: Level::rtl() });
                start = end;
                continue;
            }
            let parts = turning_parts(paragraph);
            let level = parts.is_some().then(Level::ltr);
            let parts = parts.unwrap_or_else(|| std::iter::once(0..paragraph.len()).collect());
            let turning: String = parts.iter().map(|part| &paragraph[part.clone()]).collect();
            let order = ParagraphBidiInfo::new_with_data_source(&QuickClasses, &turning, level);
            let mut from = 0;
            for part in parts {
                let to = from + part.len();
                classes[start..end][part.clone()].copy_from_slice(&order.original_classes[from..to]);
                levels[start..end][part].copy_from_slice(&order.levels[from..to]);
                from = to;
            }
            paragraphs.push(ParagraphInfo { range: start..end, level: order.paragraph_level });
            start = end;
        }
        Self { classes, levels, paragraphs }
    }

    fn parts(&self, text: &str) -> Vec<LoomTextLevel> {
        let mut parts: Vec<LoomTextLevel> = Vec::new();
        let mut end = 0;
        for paragraph in &self.paragraphs {
            for (i, c) in text[paragraph.range.clone()].char_indices() {
                end += c.len_utf16() as u32;
                let part = LoomTextLevel { end, level: self.levels[paragraph.range.start + i].number(), paragraph: paragraph.level.number() };
                match parts.last_mut() {
                    Some(last) if (last.level, last.paragraph) == (part.level, part.paragraph) => last.end = end,
                    _ => parts.push(part),
                }
            }
        }
        parts
    }
}

fn reads_only_right_to_left(paragraph: &str) -> bool {
    use BidiClass::*;
    let mut has_letter = false;
    let keeps_direction = paragraph.chars().all(|c| {
        let class = QuickClasses.bidi_class(c);
        has_letter |= matches!(class, R | AL);
        matches!(class, R | AL | NSM | ON | WS | CS | ES | ET | S | B | BN)
    });
    keeps_direction && has_letter
}

fn turning_parts(paragraph: &str) -> Option<Vec<Range<usize>>> {
    use BidiClass::*;
    let is_control = |class| matches!(class, LRE | RLE | LRO | RLO | PDF | LRI | RLI | FSI | PDI);
    let turns = |c| {
        let class = bidi_class(c);
        matches!(class, R | AL | AN) || is_control(class)
    };
    let mut parts = Vec::new();
    let mut at = 0;
    while let Some(turn) = paragraph[at..].find(|c| c >= '\u{590}' && turns(c)) {
        let start = at + turn;
        if parts.is_empty() && !paragraph[..start].contains(|c| bidi_class(c) == L) {
            return None;
        }
        at = paragraph.len();
        for (i, c) in paragraph[start..].char_indices().filter(|(_, c)| !('\u{590}'..='\u{8ff}').contains(c)) {
            let class = bidi_class(c);
            if class == L {
                at = start + i + c.len_utf8();
                break;
            }
            if is_control(class) || class == ON && HardcodedBidiData.bidi_matched_opening_bracket(c).is_some() {
                return None;
            }
        }
        parts.push(start..at);
    }
    Some(parts)
}

struct Source {
    key: u64,
    order: Option<Rc<ReadingOrder>>,
    text: String,
    spans: Vec<Span>,
    base: Style,
    is_outdated: Cell<bool>,
}

enum Storage {
    Private(Box<Style>),
    Plain,
    Saved(Rc<Source>),
    Piece(Rc<Block>, Vec<Pass>),
}

impl Storage {
    fn as_ref(&self) -> Option<&Source> {
        match self {
            Self::Saved(source) => Some(source),
            _ => None,
        }
    }
}

fn system_line(size: f32) -> Option<[f32; 2]> {
    (!cfg!(target_os = "macos")).then(|| [1950., 494.].map(|units| (f64::from(size) * units / 2048.) as f32))
}

pub struct Block {
    lines: Vec<Rc<Line>>,
    source: Storage,
    ascent: f32,
    descent: f32,
}

enum Part {
    Whole,
    Bars,
    Glyphs(usize, Range<usize>),
}

struct Pass {
    line: usize,
    segment: usize,
    part: Part,
    clip: Option<Range<f32>>,
}

impl Part {
    fn styles<'a>(&self, segment: &'a Segment) -> &'a [(usize, Style)] {
        match self {
            Self::Glyphs(..) => &[],
            _ => &segment.styles,
        }
    }

    fn runs<'a>(&self, layout: &'a LineLayout) -> &'a [ShapedRun] {
        match self {
            Self::Whole => &layout.runs,
            Self::Bars => &[],
            Self::Glyphs(run, _) => &layout.runs[*run..*run + 1],
        }
    }

    fn glyphs<'a>(&self, run: &'a ShapedRun) -> &'a [ShapedGlyph] {
        match self {
            Self::Glyphs(_, range) => &run.glyphs[range.clone()],
            _ => &run.glyphs,
        }
    }
}

const RECENT_BLOCKS: usize = 512;
const RECENT_BREAKS: usize = 512;
const RECENT_CLUSTERS: usize = 512;
const MAX_CACHED_TEXT: usize = 4096;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ClusterSpanKey {
    pub(super) family: SharedString,
    pub(super) end: u32,
    pub(super) size: u32,
    pub(super) weight: u32,
    pub(super) flags: u32,
    pub(super) kern: u32,
}

pub(super) struct CachedClusters {
    pub(super) text: Box<str>,
    pub(super) spans: Box<[ClusterSpanKey]>,
    pub(super) clusters: Rc<[LoomTextCluster]>,
}

#[derive(Default)]
pub(super) struct FastHash(u64);

impl FastHash {
    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for FastHash {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let (head, tail) = bytes.split_at(8);
            self.mix(u64::from_le_bytes(head.try_into().unwrap()));
            bytes = tail;
        }
        if bytes.len() >= 4 {
            let (head, tail) = bytes.split_at(4);
            self.mix(u64::from(u32::from_le_bytes(head.try_into().unwrap())));
            bytes = tail;
        }
        for &b in bytes {
            self.mix(u64::from(b));
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHash>>;

#[derive(Default)]
struct State {
    system: Option<Rc<WindowTextSystem>>,
    platform: Option<Arc<dyn PlatformTextSystem>>,
    text: String,
    spans: Vec<Span>,
    base: Option<Style>,
    rows: Vec<Row>,
    clusters: Vec<LoomTextCluster>,
    parts: Vec<LoomTextLevel>,
    broken: String,
    order: Option<Rc<ReadingOrder>>,
    breaks: Vec<(usize, u32)>,
    break_cache: FastMap<u64, (Box<str>, Rc<[u32]>)>,
    break_order: VecDeque<u64>,
    face_metrics: FastMap<(SharedString, u32, u32, u32), LoomTextFace>,
    cluster_cache: FastMap<u64, CachedClusters>,
    cluster_order: VecDeque<u64>,
    recent: FastMap<u64, Rc<Block>>,
    recent_order: VecDeque<u64>,
    emoji_cache: FastMap<RenderGlyphParams, (Bounds<DevicePixels>, Vec<u8>)>,
    emoji_order: VecDeque<RenderGlyphParams>,
    emoji_bytes: usize,
    features: FastMap<u32, Vec<String>>,
    feature_cache: FastMap<u64, FontFeatures>,
    blocks: FastMap<u32, Rc<Block>>,
    private: HashMap<u64, private::Frame>,
    #[cfg(feature = "desktop")]
    retained: FastMap<u32, batch::Lease>,
    sources: FastMap<u64, Vec<u32>>,
    texts: FastMap<u64, u32>,
    next: u32,
    generation: u64,
}

impl State {
    fn cached_features(&mut self, flags: u32, kern: f32) -> FontFeatures {
        let tnum = flags & 8 != 0;
        let has_kern = kern != 0.;
        let set = flags >> 16;
        if !tnum && !has_kern && set == 0 {
            return FontFeatures::default();
        }
        let key = u64::from(tnum) | (u64::from(has_kern) << 1) | (u64::from(set) << 2);
        if let Some(cached) = self.feature_cache.get(&key) {
            return cached.clone();
        }
        let features = [("tnum", 1, tnum), ("liga", 0, has_kern), ("clig", 0, has_kern)];
        let chosen = features.into_iter().filter(|(_, _, chosen)| *chosen).map(|(tag, value, _)| (tag, value));
        let named = self.features.get(&set).into_iter().flatten().map(|tag| (tag.as_str(), 1));
        let built = FontFeatures::new(chosen.chain(named).filter_map(|(tag, value)| Some((tag.parse().ok()?, value))));
        self.feature_cache.insert(key, built.clone());
        built
    }

    fn clear_emoji_cache(&mut self) {
        self.emoji_cache.clear();
        self.emoji_order.clear();
        self.emoji_bytes = 0;
    }

    fn remember_emoji(&mut self, key: RenderGlyphParams, place: Bounds<DevicePixels>, pixels: &[u8]) {
        let size = pixels.len();
        if size > MAX_EMOJI_ENTRY_BYTES {
            return;
        }
        while self.emoji_cache.len() >= MAX_EMOJI_CACHE || self.emoji_bytes + size > MAX_EMOJI_BYTES {
            let Some(oldest) = self.emoji_order.pop_front() else { break };
            if let Some((_, dropped)) = self.emoji_cache.remove(&oldest) {
                self.emoji_bytes = self.emoji_bytes.saturating_sub(dropped.len());
            }
        }
        self.emoji_bytes += size;
        self.emoji_cache.insert(key.clone(), (place, pixels.to_vec()));
        self.emoji_order.push_back(key);
    }

    fn set_platform(&mut self, system: Arc<dyn PlatformTextSystem>) {
        if self.platform.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &system)) {
            self.clear_emoji_cache();
        }
        self.platform = Some(system);
    }

    fn forget_measured(&mut self) {
        self.face_metrics.clear();
        self.cluster_cache.clear();
        self.cluster_order.clear();
        self.recent.clear();
        self.recent_order.clear();
        self.clear_emoji_cache();
        self.generation = self.generation.wrapping_add(1);
    }
}

pub(in crate::desktop) fn generation() -> u64 {
    STATE.with_borrow(|s| s.generation)
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

static SHARED: Mutex<Option<Arc<dyn PlatformTextSystem>>> = Mutex::new(None);

mod kept_lines;
pub(super) mod private;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod registered;
mod zoomed;
pub(super) use zoomed::{sweep, waits};

pub fn install(system: Rc<WindowTextSystem>) {
    STATE.with_borrow_mut(|s| {
        if s.system.as_ref().is_none_or(|old| !Rc::ptr_eq(old, &system)) {
            s.forget_measured();
        }
        s.system = Some(system);
    });
}

pub fn system() -> Option<Rc<WindowTextSystem>> {
    STATE.with_borrow(|s| s.system.clone())
}

pub fn install_platform(system: Arc<dyn PlatformTextSystem>) {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    if shared.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &system)) {
        registered::install(&system);
    }
    *shared = Some(system.clone());
    drop(shared);
    STATE.with_borrow_mut(|s| s.set_platform(system));
}

fn shared() -> Arc<dyn PlatformTextSystem> {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    shared
        .get_or_insert_with(|| {
            let system = gpui_platform::current_text_system();
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            registered::install(&system);
            let fonts = super::window::bundled_fonts();
            if let Err(e) = if fonts.is_empty() { Ok(()) } else { system.add_fonts(fonts) } {
                eprintln!("Loom fonts: {e}");
            }
            system
        })
        .clone()
}

#[ffi_export]
pub fn loom_ink_begin() -> bool {
    ensure_system()
}

pub(super) fn ensure_system() -> bool {
    if STATE.with_borrow(|s| s.system.is_some()) {
        return false;
    }
    let platform = shared();
    let system = Rc::new(WindowTextSystem::new(Arc::new(TextSystem::new(platform.clone()))));
    STATE.with_borrow_mut(|s| {
        s.set_platform(platform);
        s.system = Some(system);
    });
    true
}

#[ffi_export]
pub fn loom_ink_end() {
    STATE.with_borrow_mut(|s| {
        s.system = None;
        s.platform = None;
    });
    reset();
    super::stage::forget_glyphs();
}

pub fn platform() -> Option<Arc<dyn PlatformTextSystem>> {
    STATE.with_borrow(|s| s.platform.clone())
}

pub(super) fn raster(params: &RenderGlyphParams) -> Option<(Bounds<DevicePixels>, Vec<u8>)> {
    if params.font_size <= Pixels::ZERO {
        return Some((Bounds::default(), Vec::new()));
    }
    let system = platform()?;
    let place = system.glyph_raster_bounds(params).ok()?;
    if place.is_empty() {
        return Some((place, Vec::new()));
    }
    let (size, pixels) = system.rasterize_glyph(params, place).ok()?;
    Some((Bounds::new(place.origin, size), pixels))
}

pub(super) fn emoji(params: &RenderGlyphParams) -> Option<(Bounds<DevicePixels>, Vec<u8>)> {
    if let Some(cached) = STATE.with_borrow(|s| s.emoji_cache.get(params).cloned()) {
        return Some(cached);
    }
    let (place, mut pixels) = raster(params)?;
    for [colors @ .., alpha] in pixels.as_chunks_mut::<4>().0 {
        for color in colors {
            *color = ((u16::from(*color) * u16::from(*alpha) + 127) / 255) as u8;
        }
    }
    STATE.with_borrow_mut(|s| s.remember_emoji(params.clone(), place, &pixels));
    Some((place, pixels))
}

pub struct FrozenLine(pub u32);

impl FrozenLine {
    pub fn new(id: u32) -> Option<Self> {
        STATE.with_borrow_mut(|s| {
            let block = s.blocks.get(&id)?.clone();
            let key = s.next.checked_add(1)?;
            s.next = key;
            s.blocks.insert(key, block);
            Some(Self(key))
        })
    }
}

impl Drop for FrozenLine {
    fn drop(&mut self) {
        let _ = STATE.try_with(|state| state.borrow_mut().blocks.remove(&self.0));
    }
}

pub fn block(id: u32) -> Option<Rc<Block>> {
    STATE.with_borrow(|s| s.blocks.get(&id).cloned())
}

pub fn ink(id: u32, line: usize, x: f32, baseline: f32, scale: f32) -> Option<Bounds<Pixels>> {
    STATE.with_borrow(|s| s.blocks.get(&id)?.ink(line, x, baseline, scale))
}

pub fn count() -> u32 {
    STATE.with_borrow(|s| s.blocks.len() as u32)
}

pub fn reset() {
    STATE.with_borrow_mut(|s| {
        let generation = s.generation.wrapping_add(1);
        let mut blocks = std::mem::take(&mut s.blocks);
        #[cfg(feature = "desktop")]
        blocks.retain(|id, _| s.retained.contains_key(id));
        #[cfg(not(feature = "desktop"))]
        blocks.clear();
        blocks.shrink_to_fit();
        *s = State {
            blocks,
            #[cfg(feature = "desktop")]
            retained: std::mem::take(&mut s.retained),
            system: s.system.take(),
            platform: s.platform.take(),
            features: std::mem::take(&mut s.features),
            feature_cache: std::mem::take(&mut s.feature_cache),
            next: s.next,
            generation,
            ..State::default()
        };
    });
    zoomed::reset();
}

fn f32_key(value: f32) -> u32 {
    if value == 0. { 0 } else { value.to_bits() }
}

fn source_key(text: &str, base: &Style) -> Option<u64> {
    let first = text.chars().next()?;
    let mut hasher = FastHash::default();
    first.hash(&mut hasher);
    base.font.family.as_ref().hash(&mut hasher);
    f32_key(base.font.weight.0).hash(&mut hasher);
    (base.font.style == FontStyle::Italic).hash(&mut hasher);
    f32_key(base.size).hash(&mut hasher);
    f32_key(base.kern).hash(&mut hasher);
    Some(hasher.finish())
}

fn text_key(text: &str, spans: &[Span], base: &Style) -> u64 {
    let mut hasher = FastHash::default();
    text.hash(&mut hasher);
    for (end, style) in spans.iter().map(|span| (span.range.end, &span.style)).chain([(text.len(), base)]) {
        let Hsla { h, s, l, a } = style.color;
        (end, [style.size, style.font.weight.0, h, s, l, a].map(f32_key)).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(any(test, target_os = "android"))]
pub fn outdate(letters: &[String]) {
    STATE.with_borrow_mut(|s| {
        let mut outdated = Vec::new();
        for (&id, block) in &s.blocks {
            if let Some(source) = block.source.as_ref()
                && letters.iter().any(|letter| source.text.contains(letter))
            {
                source.is_outdated.set(true);
                outdated.push((id, block.clone()));
            }
        }
        for (id, block) in outdated {
            remove_source(s, id, &block);
        }
        s.forget_measured();
    });
}

#[ffi_export]
pub fn loom_text_is_outdated(id: u32) -> bool {
    STATE.with_borrow(|s| s.blocks.get(&id).and_then(|block| block.source.as_ref()).is_some_and(|source| source.is_outdated.get()))
}

fn remove_source(s: &mut State, id: u32, block: &Block) {
    let Some(source) = block.source.as_ref() else { return };
    if s.texts.get(&source.key) == Some(&id) {
        s.texts.remove(&source.key);
    }
    if block.lines.len() > 2 && let Some(key) = source_key(&source.text, &source.base) {
        if let Some(ids) = s.sources.get_mut(&key) {
            if let Some(pos) = ids.iter().position(|&item| item == id) {
                ids.swap_remove(pos);
            }
            if ids.is_empty() {
                s.sources.remove(&key);
            }
        }
    }
}

pub fn finite(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-1e6, 1e6) } else { 0. }
}

fn joins(c: char) -> bool {
    c.is_alphabetic() && matches!(c as u32, 0x600..=0x8ff | 0xfb50..=0xfdff | 0xfe70..=0xfefc)
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x610..=0x61a | 0x64b..=0x65f | 0x670 | 0x6d6..=0x6ed | 0x8d3..=0x8ff)
}

fn right_to_left(text: &str) -> bool {
    if text.is_ascii() {
        return false;
    }
    text.chars().any(|c| matches!(c as u32, 0x590..=0x8ff | 0x200f | 0xfb1d..=0xfdff | 0xfe70..=0xfefc | 0x10800..=0x10fff | 0x1e800..=0x1efff))
}

fn has_right_to_left_letter(text: &str) -> bool {
    right_to_left(text) && text.chars().any(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL))
}

fn line_breaks(text: &str, start: usize, mut found: impl FnMut(usize, u32)) {
    use LineBreak as Class;
    let is_syllable = |class| matches!(class, Class::Ideographic | Class::H2 | Class::H3);
    let is_letter = |class| is_syllable(class) || matches!(class, Class::Alphabetic | Class::Numeric | Class::HebrewLetter);
    static SEGMENTER: LazyLock<icu_segmenter::LineSegmenterBorrowed<'static>> =
        LazyLock::new(|| LineSegmenter::new_dictionary(Default::default()));
    let segmenter = *SEGMENTER;
    let (mut standard, mut next) = (None, None);
    let (mut from, mut units) = (start, 0);
    let (mut last, mut before_blank, mut before) = (Class::Space, Class::Space, Class::Space);
    for (index, c) in text[start..].char_indices() {
        let (index, class) = (start + index, line_class(c));
        if is_letter(class) && last == Class::Space && is_letter(before_blank) || is_syllable(class) && is_syllable(last) {
            found(index, units);
            (from, standard) = (index, None);
        }
        let is_plain = match class {
            Class::Space => is_letter(before_blank),
            _ => is_letter(class) && (index == from || is_letter(last) && !is_syllable(class) && !is_syllable(last)),
        };
        if standard.is_none() && !is_plain {
            let mut breaks = segmenter.segment_str(&text[from..]).map(move |index| from + index).skip(1);
            next = breaks.next();
            standard = Some(breaks);
        }
        if let Some(breaks) = &mut standard {
            let is_standard = next == Some(index);
            if is_standard {
                next = breaks.next();
            }
            if index > from && breaks_between(text, index, before, class, is_standard) && !splits_syllable(text, index) {
                found(index, units);
            }
        }
        if class != Class::Space {
            before_blank = class;
        }
        if !joins_the_letter_before(class) {
            before = class;
        }
        last = class;
        units += c.len_utf16() as u32;
    }
    if start < text.len() {
        found(text.len(), units);
    }
}

fn breaks_between(text: &str, index: usize, before: LineBreak, after: LineBreak, is_standard: bool) -> bool {
    use LineBreak as Class;
    match (before, after) {
        (Class::PrefixNumeric | Class::PostfixNumeric, Class::OpenPunctuation) => !opens_a_number(&text[index..]),
        (Class::BreakSymbols, Class::Numeric) => !ends_with_a_number(&text[..index]),
        (Class::BreakSymbols | Class::InfixNumeric, Class::PrefixNumeric | Class::PostfixNumeric) => is_standard && !ends_with_a_number(&text[..index]),
        (Class::ClosePunctuation | Class::CloseParenthesis, Class::PrefixNumeric | Class::PostfixNumeric) => {
            !text[..index].char_indices().rfind(|(_, c)| line_class(*c) == before).is_some_and(|(bracket, _)| ends_with_a_number(&text[..bracket]))
        }
        (Class::Hyphen | Class::BreakAfter | Class::UnambiguousHyphen, Class::Alphabetic | Class::HebrewLetter | Class::Ambiguous | Class::ComplexContext) => {
            breaks_after_dash(&text[..index], after, is_standard)
        }
        _ => is_standard,
    }
}

fn line_class(c: char) -> LineBreak {
    static ASCII: LazyLock<[LineBreak; 128]> = LazyLock::new(|| {
        let map = CodePointMapData::<LineBreak>::new();
        std::array::from_fn(|i| map.get32(i as u32))
    });
    if (c as u32) < 128 {
        ASCII[c as usize]
    } else {
        CodePointMapData::<LineBreak>::new().get(c)
    }
}

fn joins_the_letter_before(class: LineBreak) -> bool {
    matches!(class, LineBreak::CombiningMark | LineBreak::ZWJ)
}

fn ends_with_a_number(text: &str) -> bool {
    let mut classes = text.chars().rev().map(line_class).filter(|class| !joins_the_letter_before(*class));
    classes.find(|class| !matches!(*class, LineBreak::BreakSymbols | LineBreak::InfixNumeric)) == Some(LineBreak::Numeric)
}

fn opens_a_number(text: &str) -> bool {
    let mut classes = text.chars().skip(1).map(line_class);
    match classes.next() {
        Some(LineBreak::InfixNumeric) => classes.next() == Some(LineBreak::Numeric),
        class => class == Some(LineBreak::Numeric),
    }
}

fn breaks_after_dash(text: &str, after: LineBreak, is_standard: bool) -> bool {
    let mut letters = text.chars().rev().filter(|c| !joins_the_letter_before(line_class(*c)));
    let is_dash = letters.next().is_some_and(|c| matches!(c, '\u{2012}' | '\u{2013}') || matches!(line_class(c), LineBreak::Hyphen | LineBreak::UnambiguousHyphen));
    match letters.next() {
        _ if !is_dash => is_standard,
        None => false,
        Some(c) if c.is_whitespace() || matches!(c, '\u{200b}' | '\u{fffc}') => false,
        Some(c) => is_standard || after == LineBreak::HebrewLetter && line_class(c) == LineBreak::HebrewLetter,
    }
}

fn is_inside_a_text_without_spaces(text: &str, index: usize) -> bool {
    let is_complex = |c: char| matches!(c as u32, 0xe00..=0xeff | 0x1000..=0x109f | 0x1780..=0x17ff | 0x1950..=0x19df | 0x1a20..=0x1aad | 0xa9e0..=0xa9ff | 0xaa60..=0xaadf | 0x11700..=0x1174f);
    text[..index].chars().next_back().is_some_and(is_complex) && text[index..].chars().next().is_some_and(is_complex)
}

fn splits_syllable(text: &str, index: usize) -> bool {
    let (Some(before), Some(after)) = (text[..index].chars().next_back(), text[index..].chars().next()) else { return false };
    let is_written_without_spaces = |c| matches!(c, '\u{e01}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}');
    is_written_without_spaces(before)
        && is_written_without_spaces(after)
        && (matches!(before, '\u{e40}'..='\u{e44}' | '\u{ec0}'..='\u{ec4}' | '\u{1039}' | '\u{17d2}')
            || matches!(after, '\u{e2f}'..='\u{e3a}' | '\u{e45}'..='\u{e4e}' | '\u{eaf}'..='\u{ebd}' | '\u{ec6}' | '\u{ec8}'..='\u{ece}' | '\u{102b}'..='\u{103e}' | '\u{17b6}'..='\u{17d3}' | '\u{17d7}' | '\u{17dd}'))
}

struct Shaper<'a> {
    system: &'a WindowTextSystem,
    text: &'a str,
    spans: &'a [Span],
    order: Option<Rc<ReadingOrder>>,
    has_tabs: bool,
}

impl<'a> Shaper<'a> {
    fn new(system: &'a WindowTextSystem, text: &'a str, spans: &'a [Span]) -> Self {
        let order = right_to_left(text).then(|| Rc::new(ReadingOrder::new(text)));
        Self { system, text, spans, order, has_tabs: text.contains('\t') }
    }

    fn paragraph(&self, index: usize) -> Option<&ParagraphInfo> {
        let paragraphs = &self.order.as_ref()?.paragraphs;
        paragraphs.get(paragraphs.partition_point(|p| p.range.end <= index))
    }

    fn opens_right_to_left(&self, index: usize) -> bool {
        self.paragraph(index).is_some_and(|p| p.level.is_rtl())
    }

    fn bidi(&self, order: &ReadingOrder, level: Level, range: Range<usize>) -> ParagraphBidiInfo<'_> {
        ParagraphBidiInfo {
            text: &self.text[range.clone()],
            original_classes: order.classes[range.clone()].to_vec(),
            levels: order.levels[range].to_vec(),
            paragraph_level: level,
            is_pure_ltr: false,
        }
    }

    fn levels(&self, range: &Range<usize>) -> Vec<Level> {
        if let Some(paragraph) = self.paragraph(range.start).filter(|p| p.range.end < range.end) {
            let line = clean_line(&self.text[range.clone()]).replace('\u{85}', "  ").replace('\u{2029}', "   ");
            let bidi = BidiInfo::new(&line, Some(paragraph.level));
            return bidi.paragraphs.iter().flat_map(|p| bidi.reordered_levels(p, p.range.clone())[p.range.clone()].to_vec()).collect();
        }
        let mut levels = Vec::with_capacity(range.len());
        while let Some(order) = &self.order && let start = range.start + levels.len() && start < range.end {
            let Some(paragraph) = self.paragraph(start) else { break };
            let line = self.bidi(order, paragraph.level, start..range.end.min(paragraph.range.end));
            levels.extend(line.reordered_levels(0..line.text.len()));
        }
        levels.resize(range.len(), Level::ltr());
        levels
    }

    fn visual_runs(&self, range: &Range<usize>) -> Vec<(Range<usize>, bool)> {
        let Some(order) = &self.order else { return vec![(range.clone(), false)] };
        let mut runs = Vec::new();
        let mut start = range.start;
        while start < range.end {
            let Some(paragraph) = self.paragraph(start) else { break };
            let end = range.end.min(paragraph.range.end);
            let levels = &order.levels[start..end];
            if paragraph.level.is_ltr() && levels.iter().all(|level| level.is_ltr()) {
                runs.push((start..end, false));
            } else {
                let line = self.bidi(order, paragraph.level, start..end);
                let (resolved, visual) = line.visual_runs(0..line.text.len());
                runs.extend(visual.into_iter().map(|r| (start + r.start..start + r.end, resolved[r.start].is_rtl())));
            }
            start = end;
        }
        runs
    }

    fn unchanged(&self, known: &Source) -> usize {
        let mut text = self.text.bytes().zip(known.text.bytes()).take_while(|(a, b)| a == b).count();
        match (&self.order, &known.order) {
            (Some(new), Some(old)) => {
                if let Some(i) = new.levels[..text].iter().zip(&old.levels).position(|(a, b)| a != b) {
                    text = i;
                }
                for (a, b) in new.paragraphs.iter().zip(&old.paragraphs) {
                    if a.range.start >= text { break }
                    if a.level != b.level {
                        text = a.range.start;
                        break;
                    }
                }
            }
            (None, None) => {}
            _ => return 0,
        }
        let mut end = 0;
        for (a, b) in self.spans.iter().zip(&known.spans) {
            if a.style != b.style {
                break;
            }
            end = a.range.end.min(b.range.end);
            if a.range != b.range {
                break;
            }
        }
        let shared = text.min(end);
        (0..=shared).rev().find(|&i| self.text.is_char_boundary(i)).unwrap_or(0)
    }

    fn shape(&self, range: Range<usize>) -> Line {
        let (width, segments) = self.shape_raw(range.clone());
        Line::new(Row { range, cut: None }, width, segments)
    }

    fn stop_tabs(&self, before: f32, segments: &mut [Segment]) {
        let mut logical: Vec<&mut Segment> = segments.iter_mut().collect();
        logical.sort_by_key(|s| s.start);
        let Some(first) = logical.first() else { return };
        let rtl = self.opens_right_to_left(first.start);
        let is_tab = |index: usize| self.text.as_bytes().get(index) == Some(&b'\t');
        let clusters: Vec<_> = logical.iter().flat_map(|s| match &s.layout {
            Some(layout) => Cluster::all(layout, &s.text, s.rtl).iter().map(|c| (s.start + c.index, c.right - c.left)).collect(),
            None => vec![(s.start, s.width)],
        }).collect();
        let mut gaps: Vec<_> = logical.iter().flat_map(|s| s.gaps.iter().map(|gap| (s.start + gap.end, gap.width))).collect();
        gaps.sort_by_key(|(end, _)| *end);
        let mut x = before;
        let mut grown = vec![];
        for (i, &(index, mut width)) in clusters.iter().enumerate() {
            if is_tab(index) {
                let word: f32 = clusters[i + 1..].iter().take_while(|(index, _)| !is_tab(*index)).map(|(_, width)| width).sum();
                let own = gaps.partition_point(|(end, _)| *end <= index);
                let gap: f32 = gaps[own..].iter().take_while(|(end, _)| *end == index + 1).map(|(_, width)| width).sum();
                let space = tab_advance(x, word, rtl) + gap;
                grown.push((index, space - width));
                width = space;
            }
            x += width;
        }
        for segment in logical {
            segment.widen(&grown);
        }
    }

    fn shape_raw(&self, range: Range<usize>) -> (f32, Vec<Segment>) {
        if self.order.is_none() {
            let mut pieces = self.pieces(range, false);
            if self.has_tabs {
                self.stop_tabs(0., &mut pieces);
            }
            let mut x = 0.;
            for piece in &mut pieces {
                piece.x = x;
                x += piece.width;
            }
            return (x, pieces);
        }
        let mut segments = Vec::<Segment>::new();
        for (run, rtl) in self.visual_runs(&range) {
            let mut pieces = self.pieces(run, rtl);
            if rtl {
                pieces.reverse();
            }
            segments.append(&mut pieces);
        }
        if self.has_tabs {
            self.stop_tabs(0., &mut segments);
        }
        let mut x = 0.;
        for segment in &mut segments {
            segment.x = x;
            x += segment.width;
        }
        segments.sort_by_key(|s| s.start);
        (x, segments)
    }

    fn pieces(&self, range: Range<usize>, rtl: bool) -> Vec<Segment> {
        let mut segments = Vec::<Segment>::new();
        let turns = self.opens_right_to_left(range.start) != rtl;
        let gap = |span: &Span| if span.range.end > range.end || turns && span.range.end == range.end { 0. } else { span.style.gap };
        let style = |span: &Span| Style { gap: gap(span), ..span.style.clone() };
        let mut i = self.spans.partition_point(|s| s.range.end <= range.start);
        while i < self.spans.len() && self.spans[i].range.start < range.end {
            let first = &self.spans[i].style;
            let start = self.spans[i].range.start.max(range.start);
            let mut end = self.spans[i].range.end.min(range.end);
            if let Some(width) = first.attachment {
                let gaps = vec![Gap { glyph: usize::from(!rtl), end: end - start, width: gap(&self.spans[i]) }];
                let width = width + gaps[0].width;
                segments.push(Segment { x: 0., width, start, len: end - start, rtl, text: SharedString::default(), layout: None, styles: vec![], gaps, clusters: OnceCell::new() });
                i += 1;
                continue;
            }
            let mut styles = vec![(end - start, style(&self.spans[i]))];
            i += 1;
            while i < self.spans.len()
                && self.spans[i].range.start < range.end
                && self.spans[i].style.attachment.is_none()
                && self.spans[i].style.size == first.size
                && self.spans[i].style.kern == first.kern
            {
                end = self.spans[i].range.end.min(range.end);
                styles.push((end - start, style(&self.spans[i])));
                i += 1;
            }
            let text = &self.text[start..end];
            if !rtl || has_right_to_left_letter(text) {
                let (before, after) = (self.letter_before(start), self.letter_after(end));
                segments.push(if before.is_empty() && after.is_empty() {
                    self.segment(text, start, rtl, styles)
                } else {
                    placed(text, start, rtl, self.layout_in_word(text, before, after, &styles), styles)
                });
                continue;
            }
            let ends: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
            for pair in ends.windows(2) {
                let (end, mut style) = styles[styles.partition_point(|(end, _)| *end <= pair[0])].clone();
                if pair[1] != end {
                    style.gap = 0.;
                }
                segments.push(self.segment(&text[pair[0]..pair[1]], start + pair[0], rtl, vec![(pair[1] - pair[0], style)]));
            }
        }
        let last = self.spans.partition_point(|s| s.range.end < range.end);
        if let Some(first) = segments.first_mut()
            && let Some(span) = self.spans.get(last).filter(|s| turns && s.range.end == range.end && s.style.gap > 0.)
        {
            first.part(range.end, span.style.gap);
        }
        segments
    }

    fn cuts_word(&self, index: usize) -> bool {
        self.text[..index].ends_with(joins) && self.text[index..].starts_with(joins) && self.same_shaping_style(index)
    }

    fn same_shaping_style(&self, index: usize) -> bool {
        let [a, b] = [index - 1, index].map(|i| &self.spans[self.spans.partition_point(|s| s.range.end <= i)].style);
        a.font == b.font && a.size == b.size && a.kern == b.kern && a.attachment.is_none() && b.attachment.is_none()
    }

    fn letter_before(&self, index: usize) -> &str {
        if !self.cuts_word(index) {
            return "";
        }
        let mut start = index;
        for (i, c) in self.text[..index].char_indices().rev().take(8) {
            let end = i + c.len_utf8();
            if end != index && !self.same_shaping_style(end) {
                break;
            }
            if is_mark(c) {
                continue;
            }
            if !joins(c) {
                break;
            }
            let has_letter = start != index;
            start = i;
            if has_letter {
                break;
            }
        }
        &self.text[start..index]
    }

    fn letter_after(&self, index: usize) -> &str {
        if !self.cuts_word(index) {
            return "";
        }
        let (mut end, mut letters) = (index, 0);
        for (i, c) in self.text[index..].char_indices().take(8) {
            if i > 0 && !self.same_shaping_style(index + i) {
                break;
            }
            if !is_mark(c) {
                if letters == 2 || !joins(c) {
                    break;
                }
                letters += 1;
            }
            end = index + i + c.len_utf8();
        }
        &self.text[index..end]
    }

    fn layout_in_word(&self, text: &str, before: &str, after: &str, styles: &[(usize, Style)]) -> Arc<LineLayout> {
        let clean = clean_line(text);
        let line = if before.is_empty() && after.is_empty() {
            SharedString::from(clean.into_owned())
        } else {
            let mut combined = String::with_capacity(before.len() + clean.len() + after.len());
            combined.push_str(before);
            combined.push_str(clean.as_ref());
            combined.push_str(after);
            SharedString::from(combined)
        };
        let shape = |splits: &[usize]| {
            let mut runs = runs(styles, splits);
            runs[0].len += before.len();
            runs[styles.len() - 1].len += after.len();
            within(&layout_line(self.system, &line, px(styles[0].1.size), &runs), &line, before.len()..before.len() + text.len())
        };
        let layout = shape(&[]);
        let splits = changes_inside_glyphs(&layout, styles);
        Arc::new(if splits.is_empty() { layout } else { shape(&splits) })
    }

    fn segment(&self, text: &str, start: usize, rtl: bool, styles: Vec<(usize, Style)>) -> Segment {
        let layout = if rtl && !has_right_to_left_letter(text) {
            self.layout(&text.chars().map(mirrored).collect::<String>(), &styles)
        } else {
            self.layout(text, &styles)
        };
        placed(text, start, rtl, layout, styles)
    }

    fn layout(&self, text: &str, styles: &[(usize, Style)]) -> Arc<LineLayout> {
        let clean = clean_line(text);
        let size = px(styles[0].1.size);
        if let [(len, style)] = styles {
            let run = [plain_run(*len, &style.font)];
            layout_line(self.system, &clean, size, &run)
        } else if styles.len() <= 4 {
            let mut from = 0;
            let buf: [TextRun; 4] = std::array::from_fn(|i| {
                let (end, style) = styles.get(i).unwrap_or(&styles[0]);
                let len = if i < styles.len() { *end - std::mem::replace(&mut from, *end) } else { 0 };
                plain_run(len, &style.font)
            });
            let mut layout = layout_line(self.system, &clean, size, &buf[..styles.len()]);
            let splits = changes_inside_glyphs(&layout, styles);
            if !splits.is_empty() {
                layout = layout_line(self.system, &clean, size, &runs(styles, &splits));
            }
            layout
        } else {
            let mut layout = layout_line(self.system, &clean, size, &runs(styles, &[]));
            let splits = changes_inside_glyphs(&layout, styles);
            if !splits.is_empty() {
                layout = layout_line(self.system, &clean, size, &runs(styles, &splits));
            }
            layout
        }
    }

    fn trimmed(&self, range: Range<usize>) -> Range<usize> {
        range.start..range.start + self.text[range].trim_end().len()
    }

    fn trimmed_width(&self, row: &Range<usize>, ink: &Range<usize>, rtl: bool, segments: &[Segment]) -> Option<f32> {
        if ink.is_empty() {
            let crossing = self.spans.get(self.spans.partition_point(|s| s.range.end <= ink.start));
            let attached = crossing.is_some_and(|s| s.style.attachment.is_some() && s.range.start < ink.start);
            return (!attached).then_some(0.);
        }
        if rtl {
            return None;
        }
        if self.order.is_some() && self.paragraph(row.start).is_none_or(|p| p.range.end < row.end) {
            return None;
        }
        trimmed_ltr_width(segments, ink.end)
    }

    fn line(&self, row: &Row, base: &Style) -> Line {
        let rtl = self.opens_right_to_left(row.range.start);
        let Some(cut) = row.cut.clone() else {
            let (raw_width, mut segments) = self.shape_raw(row.range.clone());
            let ink = self.trimmed(row.range.clone());
            if ink != row.range {
                if self.has_tabs {
                    let mut line = Line::new(row.clone(), raw_width, segments);
                    let is_break = |c| matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
                    let ends_a_line = self.text[row.range.end..].chars().next().is_none_or(is_break) || self.text[..row.range.end].ends_with(is_break);
                    let hung = match self.text[ink.end..row.range.end].rfind('\t') {
                        Some(tab) if rtl && ends_a_line => ink.end + tab + 1,
                        _ => ink.end,
                    };
                    let edge = line.x(hung);
                    let width = if rtl { line.width - edge } else { edge };
                    if rtl {
                        shift_segments(&mut line.segments, -edge);
                    }
                    return Line::new(line.row, width, line.segments);
                }
                let width = self.trimmed_width(&row.range, &ink, rtl, &segments).unwrap_or_else(|| self.shape_raw(ink).0);
                if rtl {
                    shift_segments(&mut segments, width - raw_width);
                }
                return Line::new(row.clone(), width, segments);
            }
            return Line::new(row.clone(), raw_width, segments);
        };
        let shown = self.trimmed(cut.end..row.range.end);
        let word = shown.end - self.text[shown.clone()].trim_start().len();
        let mut known = self.levels(&row.range);
        let from = |index: usize| index - row.range.start;
        let is_middle = !shown.is_empty() && cut.start > row.range.start;
        let is_beside_tail = is_middle && known[from(word)].is_ltr();
        if is_beside_tail {
            let level = known[from(word)];
            known[from(shown.start)..from(word)].fill(level);
            let end = row.range.start + self.text[row.range.start..cut.start].trim_end().len();
            if rtl && end > row.range.start && known[from(end - 1)] == level {
                known[from(end)..from(cut.start)].fill(level);
            }
        }
        let level = |index: usize| known.get(index - row.range.start).copied().unwrap_or(if rtl { Level::rtl() } else { Level::ltr() });
        let pieces = |range: Range<usize>, before: f32| {
            let (mut segments, mut start) = (vec![], range.start);
            while start < range.end {
                let end = (start..range.end).find(|&index| level(index) != level(start)).unwrap_or(range.end);
                segments.append(&mut self.pieces(start..end, level(start).is_rtl()));
                start = end;
            }
            if self.has_tabs {
                self.stop_tabs(before, &mut segments);
            }
            segments
        };
        let before = if self.text[shown.clone()].contains('\t') { self.shape_raw(row.range.start..cut.end).0 } else { 0. };
        let mut segments = pieces(row.range.start..cut.start, 0.);
        let hidden = self.trimmed(cut.clone());
        let beside = level(if is_beside_tail {
            word
        } else if is_middle && rtl && level(cut.start - 1).number() == 2 {
            cut.start - 1
        } else if hidden.is_empty() {
            cut.start.max(row.range.start + 1) - 1
        } else if shown.is_empty() {
            hidden.end - self.text[hidden.clone()].trim_start().len()
        } else {
            hidden.end - 1
        });
        // Core Text draws the truncation token without the line's underline or strikethrough.
        let bare = Style { underline: false, strike: false, ..base.clone() };
        let tail = pieces(shown, before);
        let styles = vec![(ELLIPSIS.len(), bare)];
        let mut dots = if beside.is_ltr() && base.kern == 0. && base.gap == 0.
            && let Some(next) = tail.first().filter(|s| !s.rtl)
            && let Some((_, style)) = next.styles.first()
            && style.font == base.font && style.size == base.size && style.kern == 0.
            && let Some(letter) = next.text.chars().next().filter(|c| c.is_alphabetic())
        {
            let after = &next.text[..letter.len_utf8()];
            let layout = self.layout_in_word(ELLIPSIS, "", after, &styles);
            placed(ELLIPSIS, cut.start, false, layout, styles)
        } else {
            self.segment(ELLIPSIS, cut.start, beside.is_rtl(), styles)
        };
        dots.len = 0;
        let mut levels: Vec<Level> = segments.iter().map(|s| level(s.start)).collect();
        segments.push(dots);
        levels.push(beside);
        levels.extend(tail.iter().map(|s| level(s.start)));
        segments.extend(tail);
        let mut width = 0.;
        for index in BidiInfo::reorder_visual(&levels) {
            segments[index].x = width;
            width += segments[index].width;
        }
        Line::new(row.clone(), width, segments)
    }

    fn block_with_kept(&self, rows: &[Row], base: &Style, known: Option<&Block>, kept: usize) -> Block {
        let id = self.system.resolve_font(&base.font);
        let ascent = f32::from(self.system.ascent(id, px(base.size)));
        let descent = f32::from(self.system.descent(id, px(base.size))).abs();
        let lines = rows.iter().enumerate().map(|(i, row)| {
            let same = known.and_then(|b| b.lines.get(i)).filter(|l| l.row == *row && row.range.end < kept);
            same.cloned().unwrap_or_else(|| Rc::new(self.line(row, base)))
        });
        Block { lines: lines.collect(), source: Storage::Plain, ascent, descent }
    }

    fn block(&self, rows: &[Row], base: &Style, known: Option<&Block>) -> Block {
        let kept = known.map_or(0, |b| b.source.as_ref().filter(|s| s.base == *base).map_or(0, |s| self.unchanged(s)));
        self.block_with_kept(rows, base, known, kept)
    }

    fn clusters(&self, clusters: &mut Vec<LoomTextCluster>) {
        let shaped = self.shape(0..self.text.len());
        clusters_of(self.text, &shaped.glyphs(), || shaped.colored(), clusters);
    }
}

fn never_joins(text: &str) -> bool {
    text.ends_with(['\t', '\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
}

fn clusters_of(text: &str, advances: &[(usize, f32)], colored: impl FnOnce() -> Vec<usize>, clusters: &mut Vec<LoomTextCluster>) {
    clusters.clear();
    if text.is_ascii() && !text.as_bytes().contains(&b'\r') {
        clusters.reserve(text.len());
        let mut at = 0;
        for (index, to) in (1..=text.len()).enumerate() {
            let mut glyphs = 0usize;
            let mut advance = 0.0f32;
            while at < advances.len() && advances[at].0 < to {
                advance += advances[at].1;
                glyphs += 1;
                at += 1;
            }
            let alone = never_joins(&text[..index]) || never_joins(&text[..to]);
            match clusters.last_mut().filter(|_| glyphs == 0 && !alone) {
                Some(last) => last.length += 1,
                None => clusters.push(LoomTextCluster { start: index as u32, length: 1, advance, color: false }),
            }
        }
        return;
    }
    let colored = colored();
    let mut graphemes = GraphemeClusterSegmenter::new().segment_str(text).peekable();
    let (mut at, mut units) = (0, 0);
    while let (Some(from), Some(&to)) = (graphemes.next(), graphemes.peek()) {
        let mut glyphs = 0usize;
        let mut advance = 0.0f32;
        while at < advances.len() && advances[at].0 < to {
            advance += advances[at].1;
            glyphs += 1;
            at += 1;
        }
        let piece = &text[from..to];
        let length = piece.encode_utf16().count() as u32;
        let alone = never_joins(&text[..from]) || never_joins(piece);
        match clusters.last_mut().filter(|_| glyphs == 0 && !alone) {
            Some(last) => last.length += length,
            None => clusters.push(LoomTextCluster { start: units, length, advance, color: colored.iter().any(|at| (from..to).contains(at)) }),
        }
        units += length;
    }
}

pub(super) fn layout_line(system: &WindowTextSystem, line: &str, size: Pixels, runs: &[TextRun]) -> Arc<LineLayout> {
    let layout = system.layout_line(line, size, runs, None);
    if runs.iter().all(|run| run.font.fallbacks.is_none()) || !line.contains(is_country_letter) {
        return layout;
    }
    let boxed = boxed_letters(line, &layout);
    if boxed == line { layout } else { system.layout_line(boxed, size, runs, None) }
}

fn boxed_letters(line: &str, layout: &LineLayout) -> String {
    let glyphs = layout.runs.iter().flat_map(|run| run.glyphs.iter()).map(|glyph| (glyph.index, glyph.is_emoji));
    let mut drawn: Vec<_> = glyphs.filter(|(index, _)| line[*index..].starts_with(is_country_letter)).collect();
    drawn.sort_by_key(|(index, _)| *index);
    let (mut drawn, mut ends_flag) = (drawn.into_iter(), false);
    let boxed = |c: char| {
        if !is_country_letter(c) || std::mem::take(&mut ends_flag) {
            return c;
        }
        ends_flag = drawn.next().is_some_and(|(_, is_flag)| is_flag);
        if ends_flag { c } else { char::from_u32(c as u32 - 0x1F1E6 + 0x1F130).unwrap_or(c) }
    };
    line.chars().map(boxed).collect()
}

const HANGUL_FILLER: char = '\u{3164}';
const WORD_JOINER: &str = "\u{2060}";

fn clean_line(text: &str) -> Cow<'_, str> {
    let has_filler = text.contains(HANGUL_FILLER);
    if has_filler || text.bytes().any(|b| matches!(b, b'\n' | b'\r')) {
        let line = text.replace(['\n', '\r'], " ");
        Cow::Owned(if has_filler { line.replace(HANGUL_FILLER, WORD_JOINER) } else { line })
    } else {
        Cow::Borrowed(text)
    }
}

fn mirrored(c: char) -> char {
    CodePointMapData::<BidiMirroringGlyph>::new().get(c).mirroring_glyph.filter(|glyph| glyph.len_utf8() == c.len_utf8()).unwrap_or(c)
}

fn plain_run(len: usize, font: &Font) -> TextRun {
    TextRun {
        len,
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

fn runs(styles: &[(usize, Style)], splits: &[usize]) -> Vec<TextRun> {
    let mut start = 0;
    let mut color = Hsla::default();
    styles
        .iter()
        .map(|(end, style)| {
            if splits.binary_search(&start).is_ok() {
                color.a = 1. - color.a;
            }
            TextRun {
                len: end - std::mem::replace(&mut start, *end),
                font: style.font.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }
        })
        .collect()
}

fn placed(text: &str, start: usize, rtl: bool, mut layout: Arc<LineLayout>, styles: Vec<(usize, Style)>) -> Segment {
    if rtl && text.ends_with(char::is_whitespace) {
        let start = text.trim_end().len();
        let spaces = layout.runs.iter().flat_map(|run| run.glyphs.iter()).filter(|g| g.index >= start);
        let left = spaces.map(|g| g.position.x).fold(px(0.), Pixels::min);
        if left < px(0.) {
            let mut runs = layout.runs.clone();
            for run in &mut runs {
                run.glyphs.translate(0, -left);
            }
            layout = Arc::new(LineLayout { runs, ..*layout });
        }
    }
    if styles[0].1.kern != 0. {
        layout = Arc::new(spaced(&layout, text, px(styles[0].1.kern)));
    }
    let gaps = gaps(&layout, &styles, rtl);
    if !gaps.is_empty() {
        layout = Arc::new(parted(&layout, &gaps));
    }
    Segment { x: 0., width: layout.width.into(), start, len: text.len(), rtl, text: SharedString::from(text), layout: Some(layout), styles, gaps, clusters: OnceCell::new() }
}

const TAB_INTERVAL: f32 = 28.;
const TAB_STOPS: f32 = 12.;

fn tab_advance(x: f32, word: f32, rtl: bool) -> f32 {
    let space = ((((x + 0.01) / TAB_INTERVAL).floor() + 1.).min(TAB_STOPS) * TAB_INTERVAL - x).max(0.);
    if rtl && word <= space { space - word } else { space }
}

fn letter_starts(text: &str) -> impl Fn(usize) -> usize {
    let starts: Vec<usize> = if text.is_ascii() { vec![] } else { GraphemeClusterSegmenter::new().segment_str(text).collect() };
    move |index| starts.partition_point(|start| *start <= index).checked_sub(1).map_or(index, |i| starts[i])
}

fn within(layout: &LineLayout, line: &str, range: Range<usize>) -> LineLayout {
    let start_of = letter_starts(line);
    let glyphs: Vec<_> = layout.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| (start_of(g.index), g.index, g.position.x)).collect();
    let letters: Vec<_> = glyphs.chunk_by(|a, b| a.0 == b.0).map(|letter| {
        let pen = letter.iter().filter(|(start, index, _)| start == index).map(|(_, _, x)| *x).reduce(Pixels::min);
        (letter[0].0, letter.len(), pen.unwrap_or(letter[0].2))
    }).collect();
    let mut dropped = px(0.);
    let mut shifts = vec![];
    for (i, (start, count, pen)) in letters.iter().enumerate() {
        shifts.extend(std::iter::repeat_n(dropped, *count));
        if !range.contains(start) {
            dropped += letters.get(i + 1).map_or(layout.width, |next| next.2) - *pen;
        }
    }
    let mut shifts = shifts.into_iter();
    let mut kept = |run: &ShapedRun| {
        let glyphs = run.glyphs.iter().filter_map(|glyph| {
            let position = point(glyph.position.x - shifts.next()?, glyph.position.y);
            range.contains(&glyph.index).then(|| ShapedGlyph { index: glyph.index - range.start, position, ..glyph.clone() })
        });
        ShapedRun { font_id: run.font_id, glyphs: glyphs.collect() }
    };
    LineLayout { runs: layout.runs.iter().map(&mut kept).collect(), width: layout.width - dropped, len: range.len(), ..*layout }
}

fn spaced(layout: &LineLayout, text: &str, kern: Pixels) -> LineLayout {
    let start_of = letter_starts(text);
    let mut letter = None;
    let mut letters = 0;
    let mut space = |run: &ShapedRun| ShapedRun {
        font_id: run.font_id,
        glyphs: run.glyphs.iter().map(|glyph| {
            let start = start_of(glyph.index);
            letters += usize::from(letter.replace(start) != Some(start));
            let position = point(glyph.position.x + kern * (letters - 1), glyph.position.y);
            ShapedGlyph { position, ..glyph.clone() }
        }).collect(),
    };
    LineLayout { runs: layout.runs.iter().map(&mut space).collect(), width: layout.width + kern * letters, ..*layout }
}

fn parted(layout: &LineLayout, gaps: &[Gap]) -> LineLayout {
    let mut left = gaps.iter().peekable();
    let (mut shift, mut painted) = (px(0.), 0);
    let mut part = |run: &ShapedRun| ShapedRun {
        font_id: run.font_id,
        glyphs: run.glyphs.iter().map(|glyph| {
            while let Some(gap) = left.next_if(|gap| gap.glyph <= painted) {
                shift += px(gap.width);
            }
            painted += 1;
            ShapedGlyph { position: point(glyph.position.x + shift, glyph.position.y), ..glyph.clone() }
        }).collect(),
    };
    let width = layout.width + px(gaps.iter().map(|gap| gap.width).sum());
    LineLayout { runs: layout.runs.iter().map(&mut part).collect(), width, ..*layout }
}

fn gaps(layout: &LineLayout, styles: &[(usize, Style)], rtl: bool) -> Vec<Gap> {
    if styles.iter().all(|(_, style)| style.gap <= 0.) {
        return vec![];
    }
    let glyphs: Vec<_> = layout.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| g.index).collect();
    let mut order: Vec<_> = (0..glyphs.len()).collect();
    order.sort_by_key(|&glyph| glyphs[glyph]);
    let gap = |(end, style): &(usize, Style)| {
        let next = order.partition_point(|&glyph| glyphs[glyph] < *end);
        let last = *order[..next].last()?;
        let first = order[..next].partition_point(|&glyph| glyphs[glyph] < glyphs[last]);
        Some(Gap { glyph: if rtl { order[first] } else { last + 1 }, end: *end, width: style.gap })
    };
    let mut gaps: Vec<_> = styles.iter().filter(|(_, style)| style.gap > 0.).filter_map(gap).collect();
    gaps.sort_by_key(|gap| gap.glyph);
    gaps
}

fn changes_inside_glyphs(layout: &LineLayout, styles: &[(usize, Style)]) -> Vec<usize> {
    let changes = &styles[..styles.len() - 1];
    if changes.is_empty() {
        return vec![];
    }
    if changes.len() <= 4 {
        let at_glyph = |end| layout.runs.iter().flat_map(|r| r.glyphs.iter()).any(|g| g.index == end);
        if changes.iter().all(|(end, _)| at_glyph(*end)) {
            return vec![];
        }
    }
    let mut starts: Vec<_> = layout.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| g.index).collect();
    starts.sort_unstable();
    changes.iter().map(|(end, _)| *end).filter(|end| starts.binary_search(end).is_err()).collect()
}

fn shift_segments(segments: &mut [Segment], x: f32) {
    segments.iter_mut().for_each(|s| s.x += x);
}

fn trimmed_ltr_width(segments: &[Segment], ink_end: usize) -> Option<f32> {
    let mut prev = None::<(usize, f32)>;
    for s in segments {
        if s.rtl {
            return None;
        }
        if let Some((end, x)) = prev && (s.start != end || s.x < x) {
            return None;
        }
        prev = Some((s.start + s.len, s.x));
    }
    for s in segments {
        if ink_end <= s.start + s.len {
            if s.layout.is_none() && ink_end > s.start {
                return None;
            }
            return Some(s.x + s.offset(ink_end.saturating_sub(s.start)));
        }
    }
    None
}

impl Line {
    fn new(row: Row, width: f32, segments: Vec<Segment>) -> Self {
        let (mut left, mut right) = (0.0_f32, width.max(0.0));
        let (mut min_gy, mut max_gy, mut max_size) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut has_layout = false;
        for s in &segments {
            left = left.min(s.x).min(s.x + s.width);
            right = right.max(s.x).max(s.x + s.width);
            for (_, style) in &s.styles {
                max_size = max_size.max(style.size);
            }
            if let Some(layout) = &s.layout {
                has_layout = true;
                for run in &layout.runs {
                    for glyph in run.glyphs.iter() {
                        let gx = s.x + f32::from(glyph.position.x);
                        let gy = f32::from(glyph.position.y);
                        left = left.min(gx);
                        right = right.max(gx);
                        min_gy = min_gy.min(gy);
                        max_gy = max_gy.max(gy);
                    }
                }
            }
        }
        let pad = max_size * REACH;
        Self {
            row,
            width,
            segments,
            reach_left: left - pad,
            reach_top: min_gy - pad,
            reach_right: right + pad,
            reach_bottom: max_gy + pad,
            max_size,
            has_layout,
        }
    }

    fn extent(&self, range: Range<usize>) -> LoomTextExtent {
        let mut extent = LoomTextExtent { left: f32::MAX, right: f32::MIN, gap: 0. };
        let mut add = |left: f32, right: f32| {
            extent.left = extent.left.min(left);
            extent.right = extent.right.max(right);
        };
        let mut trailing = 0.;
        for s in &self.segments {
            if s.len == 0 {
                if range.contains(&s.start) {
                    add(s.x, s.x + s.width);
                }
                continue;
            }
            if s.start >= range.end || s.start + s.len <= range.start {
                continue;
            }
            trailing += s.gaps.iter().filter(|g| (range.start + 1..=range.end).contains(&(s.start + g.end))).map(|g| g.width).sum::<f32>();
            let Some(layout) = &s.layout else {
                let gap = |before: bool| s.gaps.iter().filter(|g| (g.glyph == 0) == before).map(|g| g.width).sum::<f32>();
                add(s.x + gap(true), s.x + s.width - gap(false));
                continue;
            };
            let mut gaps = s.gaps.iter().peekable();
            let mut glyphs = layout.runs.iter().flat_map(|r| r.glyphs.iter()).enumerate().peekable();
            while let Some((n, glyph)) = glyphs.next() {
                let mut end = glyphs.peek().map_or(layout.width, |(_, next)| next.position.x);
                while let Some(gap) = gaps.next_if(|gap| gap.glyph <= n + 1) {
                    end -= px(if gap.glyph > n { gap.width } else { 0. });
                }
                if range.contains(&(s.start + glyph.index)) {
                    add(s.x + f32::from(glyph.position.x), s.x + f32::from(end));
                }
            }
        }
        if extent.left > extent.right { LoomTextExtent::default() } else { LoomTextExtent { gap: trailing, ..extent } }
    }

    fn glyphs(&self) -> Vec<(usize, f32)> {
        let mut advances = vec![];
        for s in &self.segments {
            advances.extend(s.advances().into_iter().map(|(i, advance)| (s.start + i, advance)));
        }
        advances.sort_by_key(|(i, _)| *i);
        advances
    }

    fn colored(&self) -> Vec<usize> {
        let glyphs = |s: &Segment| s.layout.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs).filter(|g| g.is_emoji).map(|g| s.start + g.index).collect::<Vec<_>>();
        self.segments.iter().flat_map(glyphs).collect()
    }

    fn x(&self, index: usize) -> f32 {
        for s in &self.segments {
            if index < s.start + s.len {
                return s.x + s.offset(index.saturating_sub(s.start));
            }
        }
        self.segments.last().map_or(0., |s| s.x + s.offset(s.len))
    }

    fn glyph(&self, index: usize) -> LoomTextGlyph {
        let Some(i) = self.segments.partition_point(|s| s.start <= index).checked_sub(1) else {
            return LoomTextGlyph { start: index as u32, ..LoomTextGlyph::default() };
        };
        let s = &self.segments[i];
        if s.len == 0 && index == s.start || s.layout.is_none() && index < s.start + s.len {
            return LoomTextGlyph { left: s.x, right: s.x + s.width, start: s.start as u32, glyphs: 1, backwards: s.rtl, emoji: false };
        }
        if index < s.start + s.len {
            let clusters = s.clusters();
            let at = clusters.partition_point(|c| c.index <= index - s.start).saturating_sub(1);
            if let Some(c) = clusters.get(at) {
                let start = s.start + if at == 0 { 0 } else { c.index };
                return LoomTextGlyph { left: s.x + c.left, right: s.x + c.right, start: start as u32, glyphs: c.glyphs, backwards: c.backward, emoji: c.emoji };
            }
        }
        let x = s.x + if s.len == 0 { 0. } else { s.offset(s.len) };
        LoomTextGlyph { left: x, right: x, start: index as u32, glyphs: 0, backwards: s.rtl, emoji: false }
    }

    fn index(&self, x: f32) -> usize {
        let Range { start, end } = self.row.range;
        if x < 0. && self.segments.iter().all(|s| x < s.x) {
            return if self.x(start) > self.x(end) { end } else { start };
        }
        let left = |a: &&Segment, b: &&Segment| a.x.total_cmp(&b.x);
        if let Some(s) = self.segments.iter().filter(|s| x < s.x + s.width).min_by(left) {
            let local = x - s.x;
            let Some(layout) = &s.layout else {
                return if (local * 2. < s.width) != s.rtl { s.start } else { s.start + s.len };
            };
            if s.rtl {
                return s.start + s.beside_letter(s.nearest(local), local);
            }
            let index = layout.index_for_x(px(local)).and_then(|glyph| s.ligature(glyph + 1)).map(|ligature| ligature.index(local));
            return s.start + s.beside_letter(index.unwrap_or_else(|| layout.closest_index_for_x(px(local))).min(s.len), local);
        }
        if self.x(start) > self.x(end) { start } else { end }
    }

    fn extents(&self, range: Range<usize>) -> Vec<Range<f32>> {
        let mut extents: Vec<Range<f32>> = self
            .segments
            .iter()
            .filter(|s| s.len > 0 && s.start < range.end && range.start < s.start + s.len)
            .map(|s| {
                let (a, b) = (s.offset(range.start.saturating_sub(s.start)), s.offset(range.end.min(s.start + s.len) - s.start));
                s.x + a.min(b)..s.x + a.max(b)
            })
            .collect();
        extents.sort_by(|a, b| a.start.total_cmp(&b.start));
        extents.dedup_by(|next, last| {
            let joined = next.start - last.end < 0.01;
            if joined {
                last.end = last.end.max(next.end);
            }
            joined
        });
        extents
    }
}

struct Ligature {
    letters: Vec<usize>,
    from: f32,
    to: f32,
}

impl Ligature {
    fn letter(&self) -> f32 {
        (self.to - self.from) / (self.letters.len() - 1) as f32
    }

    fn x(&self, index: usize) -> f32 {
        self.from + self.letter() * self.letters.partition_point(|&i| i < index) as f32
    }

    fn index(&self, x: f32) -> usize {
        let place = ((x - self.from) / self.letter()).round().max(0.) as usize;
        self.letters[place.min(self.letters.len() - 1)]
    }
}

impl Segment {
    fn widen(&mut self, grown: &[(usize, f32)]) {
        let own = |index: usize| grown.partition_point(|(tab, _)| *tab < index);
        let grown = &grown[own(self.start)..own(self.start + self.len)];
        let Some(layout) = self.layout.as_ref().filter(|_| !grown.is_empty()) else { return };
        let sums: Vec<f64> = std::iter::once(0.).chain(grown.iter().scan(0., |sum, (_, width)| {
            *sum += f64::from(*width);
            Some(*sum)
        })).collect();
        let total = sums[grown.len()];
        let shift = |index: usize| {
            let index = self.start + index;
            let sum = if self.rtl { total - sums[grown.partition_point(|(tab, _)| *tab <= index)] } else { sums[grown.partition_point(|(tab, _)| *tab < index)] };
            px(sum as f32)
        };
        let runs = layout.runs.iter().map(|run| ShapedRun {
            font_id: run.font_id,
            glyphs: run.glyphs.iter().map(|g| ShapedGlyph { position: point(g.position.x + shift(g.index), g.position.y), ..g.clone() }).collect(),
        });
        let width = layout.width + px(total as f32);
        let layout = LineLayout { runs: runs.collect(), width, ..**layout };
        self.width = width.into();
        self.layout = Some(Arc::new(layout));
    }

    fn bars(&self, line: &Line, range: Range<usize>, style: &Style, system: &WindowTextSystem) -> impl Iterator<Item = [f32; 4]> + use<> {
        let (a, b) = if self.len == 0 { (0., self.width) } else { (self.offset(range.start), self.offset(range.end)) };
        let (left, right) = (self.x + a.min(b), self.x + a.max(b));
        let underline = style.underline.then(|| [left.floor(), right.ceil(), 1., 2.]);
        let strike = style.strike.then(|| {
            let middle = f32::from(system.x_height(system.resolve_font(&style.font), px(style.size))) / 2.;
            let half = style.size * STRIKE_WEIGHT / 2.;
            [left.max(0.).floor(), right.min(line.width).ceil(), -middle - half, half - middle]
        });
        underline.into_iter().chain(strike).filter(|[left, right, ..]| left < right)
    }

    fn clusters(&self) -> &[Cluster] {
        self.clusters.get_or_init(|| self.layout.as_ref().map_or_else(Vec::new, |l| Cluster::all(l, &self.text, self.rtl)))
    }

    fn part(&mut self, end: usize, width: f32) {
        let glyphs = self.layout.as_ref().map_or(1, |l| l.runs.iter().map(|r| r.glyphs.len()).sum());
        let gap = Gap { glyph: if self.rtl { glyphs } else { 0 }, end: end - self.start, width };
        if let Some(layout) = &mut self.layout {
            *layout = Arc::new(parted(layout, std::slice::from_ref(&gap)));
        }
        self.width += width;
        self.gaps.insert(if self.rtl { self.gaps.len() } else { 0 }, gap);
    }

    fn advances(&self) -> Vec<(usize, f32)> {
        let Some(layout) = &self.layout else { return vec![(0, self.width)] };
        let mut glyphs = layout.runs.iter().flat_map(|r| r.glyphs.iter()).peekable();
        let mut advances = vec![];
        while let Some(glyph) = glyphs.next() {
            let end = glyphs.peek().map_or(layout.width, |next| next.position.x);
            advances.push((glyph.index, f32::from(end - glyph.position.x)));
        }
        advances
    }

    fn offset(&self, index: usize) -> f32 {
        let edge = if self.rtl { self.width } else { 0. };
        if index >= self.len {
            return self.width - edge;
        }
        if index == 0 || self.layout.is_none() {
            return edge;
        }
        self.ligature(index).map_or_else(|| self.edge(index), |ligature| ligature.x(index))
    }

    fn edge(&self, index: usize) -> f32 {
        if self.rtl {
            let clusters = self.clusters();
            let next = clusters.partition_point(|c| c.index < index);
            return clusters.get(next).map_or(0., |c| c.right);
        }
        self.layout.as_ref().map_or(0., |layout| layout.x_for_index(index).into())
    }

    fn nearest(&self, x: f32) -> usize {
        let away = |c: &Cluster| (c.left - x).max(x - c.right).max(0.);
        let clusters = self.clusters();
        let Some((at, cluster)) = clusters.iter().enumerate().min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b))) else { return 0 };
        let end = clusters.get(at + 1).map_or(self.len, |next| next.index);
        if self.text.get(cluster.index..end).is_some_and(|s| s.chars().nth(1).is_some())
            && let Some(ligature) = self.ligature(cluster.index + 1)
        {
            return ligature.index(x);
        }
        let begins = (x < (cluster.left + cluster.right) / 2.) != cluster.backward;
        if begins { cluster.index } else { end }
    }

    fn beside_letter(&self, index: usize, x: f32) -> usize {
        if self.text.is_ascii() && !self.text.as_bytes().contains(&b'\r') {
            return index;
        }
        let mut start = 0;
        for end in GraphemeClusterSegmenter::new().segment_str(&self.text) {
            if end > index && start < index {
                let away = |edge| (self.offset(edge) - x).abs();
                return if away(start) < away(end) { start } else { end };
            }
            start = end;
        }
        index
    }

    fn ligature(&self, index: usize) -> Option<Ligature> {
        let layout = self.layout.as_ref()?;
        let starts_glyph = |r: &ShapedRun| {
            if self.rtl { r.glyphs.iter().any(|g| g.index == index) } else { r.glyphs.binary_search_by_key(&index, |g| g.index).is_ok() }
        };
        if index >= self.len || layout.runs.iter().any(starts_glyph) {
            return None;
        }
        let starts = || layout.runs.iter().flat_map(|r| r.glyphs.iter()).map(|g| g.index);
        let start = starts().filter(|&i| i < index).max()?;
        let end = starts().filter(|&i| i > start).min().unwrap_or(self.len);
        let letters: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(self.text.get(start..end)?).map(|i| start + i).collect();
        let gap: f32 = self.gaps.iter().filter(|gap| gap.end == end && gap.glyph > 0 && !self.rtl).map(|gap| gap.width).sum();
        let (from, to) = (self.edge(start), self.edge(end) - gap);
        (letters.len() > 2 && if self.rtl { to < from } else { from < to }).then_some(Ligature { letters, from, to })
    }

    fn style(&self, index: usize) -> &Style {
        let i = self.styles.partition_point(|(end, _)| *end <= index).min(self.styles.len() - 1);
        &self.styles[i].1
    }
}

fn parts(indices: impl Iterator<Item = usize>, range: &Range<usize>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, index) in indices.enumerate() {
        if range.contains(&index) {
            if let Some(last) = out.last_mut().filter(|last| last.end == i) {
                last.end += 1;
            } else {
                out.push(i..i + 1);
            }
        }
    }
    out
}

fn slabs(positions: impl Iterator<Item = (f32, bool)>, end: f32) -> Vec<Range<f32>> {
    let mut positions = positions.peekable();
    let mut owners = Vec::new();
    while let Some((x, selected)) = positions.next() {
        if positions.peek().map_or(end, |next| next.0) > x {
            owners.push((x, selected));
        }
    }
    owners.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Range<f32>> = Vec::new();
    for (i, &(x, selected)) in owners.iter().enumerate() {
        if !selected {
            continue;
        }
        let left = if i == 0 { -100_000. } else { x };
        let right = owners.get(i + 1).map_or(100_000., |next| next.0);
        if let Some(last) = out.last_mut().filter(|last| last.end == left) {
            last.end = right;
        } else if left < right {
            out.push(left..right);
        }
    }
    out
}

impl Block {
    fn passes(&self, range: Range<usize>, token: bool) -> Vec<Pass> {
        let mut passes = Vec::new();
        for (line, row) in self.lines.iter().enumerate() {
            for (segment, s) in row.segments.iter().enumerate() {
                let Some(layout) = &s.layout else { continue };
                let mut add = |part, clip| passes.push(Pass { line, segment, part, clip });
                if s.len == 0 {
                    if token && !s.text.is_empty() {
                        add(Part::Whole, None);
                    }
                    continue;
                }
                if range.is_empty() || range.start >= s.start + s.len || range.end <= s.start {
                    continue;
                }
                if range.start <= s.start && range.end >= s.start + s.len {
                    add(Part::Whole, None);
                    continue;
                }
                let selected = |g: &ShapedGlyph| range.contains(&(s.start + g.index));
                let position = |g: &ShapedGlyph| (s.x + f32::from(g.position.x), selected(g));
                if s.styles.iter().any(|(_, style)| style.underline || style.strike) {
                    let positions = layout.runs.iter().flat_map(|run| run.glyphs.iter()).map(position);
                    for clip in slabs(positions, s.x + s.width) {
                        add(Part::Bars, Some(clip));
                    }
                }
                for (i, run) in layout.runs.iter().enumerate() {
                    let glyphs = &run.glyphs;
                    if glyphs.is_empty() || !glyphs.iter().any(selected) {
                        continue;
                    }
                    if glyphs.iter().all(selected) {
                        add(Part::Glyphs(i, 0..glyphs.len()), None);
                        continue;
                    }
                    if glyphs.windows(2).any(|pair| pair[0].index > pair[1].index) {
                        let end = layout.runs[i + 1..].iter().find_map(|r| r.glyphs.first())
                            .map_or(s.x + s.width, |g| s.x + f32::from(g.position.x));
                        for clip in slabs(glyphs.iter().map(position), end) {
                            add(Part::Glyphs(i, 0..glyphs.len()), Some(clip));
                        }
                    } else {
                        for part in parts(glyphs.iter().map(|g| s.start + g.index), &range) {
                            add(Part::Glyphs(i, part), None);
                        }
                    }
                }
            }
        }
        passes
    }

    fn drawing(&self, index: usize) -> Option<(&Line, &[Segment], &Part)> {
        if let Storage::Piece(source, passes) = &self.source {
            let pass = passes.get(index)?;
            let line = source.lines.get(pass.line)?;
            return Some((line, &line.segments[pass.segment..pass.segment + 1], &pass.part));
        }
        let line = self.lines.get(index)?;
        Some((line, &line.segments, &Part::Whole))
    }
}

const REACH: f32 = 2.;
const STRIKE_WEIGHT: f32 = 0.0586;

fn boxed([left, top, right, bottom]: [f32; 4], x: f32, baseline: f32, scale: f32) -> Bounds<Pixels> {
    let at = |v: f32, w: f32| point(px(x + v * scale), px(baseline + w * scale));
    let (a, b) = (at(left, top), at(right, bottom));
    Bounds::from_corners(a.min(&b), a.max(&b))
}

fn placed_bar([left, right, top, bottom]: [f32; 4], x: f32, baseline: f32, scale: f32) -> Bounds<Pixels> {
    let at = |v: f32, w: f32| point(px(x + v * scale), px(baseline + w * scale));
    Bounds::from_corners(at(left, top), at(right, bottom))
}

pub enum Mark {
    Rect(Bounds<Pixels>, Hsla),
    Glyph { origin: [f32; 2], font_id: FontId, glyph_id: GlyphId, size: Pixels, color: Hsla, is_emoji: bool },
}

impl Block {
    pub fn marks(&self, line: usize, x: f32, baseline: f32, scale: f32, opacity: f32, ink: Option<Hsla>) -> Option<Vec<Mark>> {
        let mut marks = Vec::new();
        let Some((line, segments, part)) = self.drawing(line) else { return Some(marks) };
        for s in segments {
            let Some(layout) = &s.layout else { continue };
            let mut from = 0;
            for (end, style) in part.styles(s) {
                let start = std::mem::replace(&mut from, *end);
                if !style.underline && !style.strike {
                    continue;
                }
                let system = system()?;
                let color = ink.unwrap_or(style.color).opacity(opacity);
                for bar in s.bars(line, start..*end, style, &system) {
                    marks.push(Mark::Rect(placed_bar(bar, x, baseline, scale), color));
                }
            }
            for run in part.runs(layout) {
                for glyph in part.glyphs(run) {
                    let style = s.style(glyph.index);
                    marks.push(Mark::Glyph {
                        origin: [x + (s.x + f32::from(glyph.position.x)) * scale, baseline + f32::from(glyph.position.y) * scale],
                        font_id: run.font_id,
                        glyph_id: glyph.id,
                        size: px(style.size * scale),
                        color: ink.unwrap_or(style.color).opacity(opacity),
                        is_emoji: glyph.is_emoji,
                    });
                }
            }
        }
        Some(marks)
    }

    fn drawn_line(&self, line: usize) -> Option<(&Line, &[Segment])> {
        if !matches!(self.source, Storage::Piece(..)) {
            let line = self.lines.get(line)?;
            return line.has_layout.then_some((line.as_ref(), line.segments.as_slice()));
        }
        self.drawing(line).map(|(line, segments, _)| (line, segments)).filter(|(_, segments)| segments.iter().any(|s| s.layout.is_some()))
    }

    fn line_height(&self) -> [f32; 2] {
        let base = self.source.as_ref().map(|source| &source.base);
        let system = base.filter(|base| base.font.family == ".SystemUIFont").and_then(|base| system_line(base.size));
        system.unwrap_or([self.ascent, self.descent])
    }

    pub fn area(&self, line: usize, x: f32, baseline: f32, scale: f32) -> Option<Bounds<Pixels>> {
        let (line, _) = self.drawn_line(line)?;
        let (top, bottom) = (line.reach_top.min(-self.ascent * 1.5), line.reach_bottom.max(self.descent * 1.5));
        Some(boxed([line.reach_left, top, line.reach_right, bottom], x, baseline, scale))
    }

    pub fn ink(&self, line: usize, x: f32, baseline: f32, scale: f32) -> Option<Bounds<Pixels>> {
        if !matches!(self.source, Storage::Piece(..)) {
            let line = self.lines.get(line)?;
            if !line.has_layout {
                return None;
            }
            let side = line.max_size;
            let pad = REACH * side;
            return Some(boxed([line.reach_left + pad, line.reach_top + pad - side, line.reach_right - pad, line.reach_bottom - pad + 0.3 * side], x, baseline, scale));
        }
        let (line, segments) = self.drawn_line(line)?;
        let side = segments.iter().flat_map(|s| &s.styles).map(|(_, style)| style.size).fold(0., f32::max);
        let pad = REACH * side;
        Some(boxed([line.reach_left + pad, line.reach_top + pad - side, line.reach_right - pad, line.reach_bottom - pad + 0.3 * side], x, baseline, scale))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, line: usize, x: f32, baseline: f32, scale: f32, zooms: bool, opacity: f32, ink: Option<Hsla>, window: &mut Window, cx: &mut App) {
        let mut letters = Letters::default();
        self.paint_with(0, line, x, baseline, scale, zooms, opacity, ink, &mut letters, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_with(&self, block: u32, line: usize, x: f32, baseline: f32, scale: f32, zooms: bool, opacity: f32, ink: Option<Hsla>, letters: &mut Letters, window: &mut Window, cx: &mut App) {
        if !(opacity > 0.) {
            return;
        }
        let look = Look { block, line, x, scale, device: window.scale_factor(), zooms, opacity, ink };
        let (Some(area), Some((line, segments, part))) = (self.area(line, x, baseline, scale), self.drawing(line)) else { return };
        if !area.intersects(&window.content_mask().bounds) {
            return;
        }
        if segments.iter().flat_map(|s| part.styles(s)).any(|(_, style)| style.underline || style.strike) {
            window.paint_layer(|window| {
                for s in segments.iter().filter(|s| s.layout.is_some()) {
                    s.paint_bars(line, part.styles(s), x, baseline, scale, opacity, ink, window);
                }
            });
        }
        if let Some(kept) = &mut letters.kept && kept.line(look, segments, part, window).paint(baseline, window, cx) {
            return;
        }
        let count: usize = segments.iter().filter_map(|s| s.layout.as_ref()).flat_map(|layout| part.runs(layout)).map(|run| part.glyphs(run).len()).sum();
        if count == 0 {
            return;
        }
        if count < SHORT_LINE {
            return window.paint_layer(|window| {
                for s in segments {
                    for run in s.layout.iter().flat_map(|layout| part.runs(layout)) {
                        for glyph in part.glyphs(run) {
                            s.paint_glyph(run.font_id, glyph, x, baseline, scale, zooms, opacity, ink, window);
                        }
                    }
                }
            });
        }
        look.gather(segments, part, baseline, letters, |letters, emoji| {
            letters.paint(window, cx);
            let Some((s, font, glyphs)) = emoji else { return };
            for glyph in glyphs {
                s.paint_glyph(font, glyph, x, baseline, scale, zooms, opacity, ink, window);
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Look {
    block: u32,
    line: usize,
    x: f32,
    scale: f32,
    device: f32,
    zooms: bool,
    opacity: f32,
    ink: Option<Hsla>,
}

impl Look {
    fn gather(&self, segments: &[Segment], part: &Part, baseline: f32, letters: &mut Letters, mut finish: impl FnMut(&mut Letters, Option<(&Segment, FontId, &[ShapedGlyph])>)) {
        let Self { x, scale, device, zooms, opacity, ink, .. } = *self;
        letters.reset();
        let is_apart = zooms || zoomed::settles();
        for s in segments {
            let Some(layout) = &s.layout else { continue };
            let size = s.styles[0].1.size * scale;
            let uniform = ink.or_else(|| (s.styles.len() == 1).then_some(s.styles[0].1.color)).map(|color| color.opacity(opacity));
            for run in part.runs(layout) {
                for glyphs in part.glyphs(run).chunk_by(|a, b| !is_apart || a.is_emoji == b.is_emoji) {
                    let emoji = glyphs[0].is_emoji;
                    if is_apart && emoji {
                        finish(letters, Some((s, run.font_id, glyphs)));
                        continue;
                    }
                    let side = raster_size(size, zooms, emoji, device);
                    if side != letters.line.font_size {
                        finish(letters, None);
                        letters.line.font_size = side;
                    }
                    let mut out = letters.take_glyphs(glyphs.len());
                    if let Some(color) = uniform {
                        let index = letters.color(color);
                        out.extend(glyphs.iter().map(|glyph| ShapedGlyph {
                            id: glyph.id,
                            position: s.glyph_spot(glyph, x, baseline, scale, side, device),
                            index,
                            is_emoji: glyph.is_emoji,
                        }));
                    } else {
                        out.extend(glyphs.iter().map(|glyph| ShapedGlyph {
                            id: glyph.id,
                            position: s.glyph_spot(glyph, x, baseline, scale, side, device),
                            index: letters.color(s.style(glyph.index).color.opacity(opacity)),
                            is_emoji: glyph.is_emoji,
                        }));
                    }
                    letters.line.runs.push(ShapedRun { font_id: run.font_id, glyphs: ShapedGlyphs::from_vec(out) });
                }
            }
        }
        finish(letters, None);
    }
}

#[cfg(test)]
pub fn prepared_lines() -> usize {
    kept_lines::PREPARED.get()
}

const SPARE_GLYPH_RUNS: usize = 16;

#[derive(Default)]
pub(super) struct Letters {
    line: LineLayout,
    colors: Vec<DecorationRun>,
    spare_glyphs: Vec<Vec<ShapedGlyph>>,
    kept: Option<KeptLines>,
}

impl Letters {
    pub(super) fn after(last: Rc<ShownLines>) -> Self {
        Self { kept: Some(KeptLines::after(last)), ..Self::default() }
    }

    pub(super) fn shown<'a>(all: impl Iterator<Item = &'a RefCell<Self>>) -> Option<Rc<ShownLines>> {
        let mut lines: Option<ShownLines> = None;
        for letters in all {
            if let Some(kept) = &letters.borrow().kept {
                lines.get_or_insert_default().add(kept);
            }
        }
        lines.map(Rc::new)
    }

    pub(super) fn begin_frame(&mut self) {
        if let Some(kept) = &mut self.kept {
            kept.begin_frame();
        }
    }

    pub(super) fn end_frame(&mut self) {
        if let Some(kept) = &mut self.kept {
            kept.end_frame();
        }
    }

    fn keep(&mut self, font: &Font, window: &Window) -> Option<ShapedLine> {
        if self.line.runs.is_empty() {
            return None;
        }
        let runs: Vec<_> = self.colors.drain(..).map(|run| TextRun { color: run.color, ..plain_run(1, font) }).collect();
        let mut line = window.text_system().shape_line(" ".repeat(runs.len()).into(), px(1.), &runs, None);
        *line = Arc::new(std::mem::take(&mut self.line));
        Some(line)
    }

    fn reset(&mut self) {
        self.line.font_size = Pixels::ZERO;
        self.recycle_runs();
        self.colors.clear();
    }

    fn take_glyphs(&mut self, len: usize) -> Vec<ShapedGlyph> {
        let mut glyphs = self.spare_glyphs.pop().unwrap_or_default();
        glyphs.clear();
        glyphs.reserve(len);
        glyphs
    }

    fn recycle_runs(&mut self) {
        for run in self.line.runs.drain(..) {
            if self.spare_glyphs.len() < SPARE_GLYPH_RUNS {
                let mut glyphs = run.glyphs.into_vec();
                glyphs.clear();
                self.spare_glyphs.push(glyphs);
            }
        }
    }

    fn color(&mut self, color: Hsla) -> usize {
        if self.colors.last().is_none_or(|last| last.color != color) {
            self.colors.push(DecorationRun { len: 1, color, background_color: None, underline: None, strikethrough: None });
        }
        self.colors.len() - 1
    }

    fn paint(&mut self, window: &mut Window, cx: &mut App) {
        if self.line.runs.is_empty() {
            return;
        }
        if let Err(e) = self.line.paint(Point::default(), Pixels::ZERO, TextAlign::Left, None, &self.colors, window, cx) {
            eprintln!("Loom text: {e}");
        }
        self.recycle_runs();
        self.colors.clear();
    }
}

impl Segment {
    fn glyph_origin(&self, glyph: &ShapedGlyph, x: f32, baseline: f32, scale: f32) -> Point<Pixels> {
        let gx = self.x + f32::from(glyph.position.x);
        point(px(x + gx * scale), px(baseline + f32::from(glyph.position.y) * scale))
    }

    fn glyph_spot(&self, glyph: &ShapedGlyph, x: f32, baseline: f32, scale: f32, side: Pixels, device: f32) -> Point<Pixels> {
        let origin = self.glyph_origin(glyph, x, baseline, scale);
        if glyph.is_emoji { emoji_spot(origin, device) } else { spot(origin, side, device) }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_glyph(&self, font: FontId, glyph: &ShapedGlyph, x: f32, baseline: f32, scale: f32, zooms: bool, opacity: f32, ink: Option<Hsla>, window: &mut Window) {
        let device = window.scale_factor();
        let style = self.style(glyph.index);
        let side = raster_size(style.size * scale, zooms, glyph.is_emoji, device);
        let at = self.glyph_spot(glyph, x, baseline, scale, side, device);
        let color = ink.unwrap_or(style.color).opacity(opacity);
        let result = if !glyph.is_emoji {
            window.paint_glyph(at, font, glyph.id, side, color)
        } else if color.a > 0. {
            window.with_element_opacity(Some(color.a), |window| {
                let origin = if zooms { self.glyph_origin(glyph, x, baseline, scale) } else { at };
                if zoomed::paint(origin, font, glyph.id, style.size, scale, zooms, window)? { Ok(()) } else { window.paint_emoji(at, font, glyph.id, side) }
            })
        } else {
            Ok(())
        };
        if let Err(e) = result {
            eprintln!("Loom text: {e}");
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_bars(&self, line: &Line, styles: &[(usize, Style)], x: f32, baseline: f32, scale: f32, opacity: f32, ink: Option<Hsla>, window: &mut Window) {
        let mut from = 0;
        for (end, style) in styles {
            let start = std::mem::replace(&mut from, *end);
            if !style.underline && !style.strike {
                continue;
            }
            let color = ink.unwrap_or(style.color).opacity(opacity);
            for bar in self.bars(line, start..*end, style, window.text_system()) {
                window.paint_quad(fill(super::stage::settled(placed_bar(bar, x, baseline, scale), window.scale_factor()), color));
            }
        }
    }
}

pub fn device_spot([x, y]: [f32; 2], size: Pixels, is_emoji: bool, device: f32) -> ([i32; 2], u8) {
    let origin = point(px(x), px(y));
    let at = if is_emoji { emoji_spot(origin, device) } else { spot(origin, size, device) };
    let [x, y] = [at.x, at.y].map(|v| f32::from(v) * device);
    let whole = |v: f32| (v.abs() - 0.5).ceil().copysign(v) as i32;
    if is_emoji {
        return ([whole(x), whole(y)], 0);
    }
    let steps = whole(x * f32::from(SUBPIXEL_VARIANTS_X));
    ([steps.div_euclid(i32::from(SUBPIXEL_VARIANTS_X)), whole(y)], steps.rem_euclid(i32::from(SUBPIXEL_VARIANTS_X)) as u8)
}

pub fn raster_size(size: f32, zooms: bool, is_emoji: bool, device: f32) -> Pixels {
    let steps = device * if is_emoji { EMOJI_STEPS } else { RASTER_STEPS };
    px(if zooms { (size * steps).round().max(1.) / steps } else { size })
}

#[cfg(target_os = "macos")]
const BIAS: f32 = 1. / 1024.;

#[cfg(target_os = "macos")]
fn spot(origin: Point<Pixels>, size: Pixels, device: f32) -> Point<Pixels> {
    let steps = (100. / 3. / (f32::from(size) * device).max(1.)).floor().min(4.) + 1.;
    let x = ((f32::from(origin.x) * device + BIAS) * steps).floor() / steps;
    point(px(x / device), px((f32::from(origin.y) * device - BIAS).ceil() / device))
}

#[cfg(not(target_os = "macos"))]
fn spot(origin: Point<Pixels>, _: Pixels, device: f32) -> Point<Pixels> {
    point(origin.x, super::stage::settled_edge(origin.y, device))
}

#[cfg(target_os = "macos")]
fn emoji_spot(origin: Point<Pixels>, device: f32) -> Point<Pixels> {
    let whole = |v: Pixels| px((f32::from(v) * device + 0.5 + BIAS).floor() / device);
    point(whole(origin.x), whole(origin.y))
}

#[cfg(not(target_os = "macos"))]
fn emoji_spot(origin: Point<Pixels>, device: f32) -> Point<Pixels> {
    origin.map(|edge| super::stage::settled_edge(edge, device))
}

#[ffi_export]
pub fn loom_text_begin() {
    STATE.with_borrow_mut(|s| {
        s.text.clear();
        s.spans.clear();
        s.rows.clear();
        s.base = None;
    });
}

pub(super) fn add_fallbacks(face: &mut Font, text: &str) {
    if !cfg!(target_os = "windows") {
        return;
    }
    let has_flag = text.contains(is_country_letter);
    let fonts: Vec<String> = [(has_flag, "Loom Flags"), (text.contains(is_missing_emoji), "Loom Emoji")].into_iter().filter(|(needed, _)| *needed).map(|(_, name)| name.into()).collect();
    if !fonts.is_empty() {
        face.fallbacks = Some(FontFallbacks::from_fonts(fonts));
    }
}

fn is_country_letter(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

fn is_missing_emoji(c: char) -> bool {
    static MISSING: OnceLock<Vec<char>> = OnceLock::new();
    let newer = '\u{1F6D0}'..='\u{1FAFF}';
    if !newer.contains(&c) {
        return false;
    }
    let find = |system: Rc<WindowTextSystem>| {
        let [ours, windows] = ["Loom Emoji", "Segoe UI Emoji"].map(|family| system.resolve_font(&font(family)));
        let has = |face, c| system.advance(face, px(1.), c).is_ok();
        newer.filter(|&c| has(ours, c) && !has(windows, c)).collect()
    };
    MISSING.get().or_else(|| system().map(|system| MISSING.get_or_init(|| find(system)))).is_some_and(|missing| missing.binary_search(&c).is_ok())
}

fn push(text: &str, mut style: Style) {
    add_fallbacks(&mut style.font, text);
    STATE.with_borrow_mut(|s| {
        if text.is_empty() || s.text.len() + text.len() > MAX_TEXT {
            return;
        }
        let start = s.text.len();
        s.text.push_str(text);
        s.spans.push(Span { range: start..s.text.len(), style });
    });
}

pub(super) fn shared_family(family: &str) -> SharedString {
    match family {
        ".SystemUIFont" => SharedString::new_static(".SystemUIFont"),
        ".AppleSystemUIFontMonospaced" => SharedString::new_static(".AppleSystemUIFontMonospaced"),
        ".AppleSystemUIFontRounded" => SharedString::new_static(".AppleSystemUIFontRounded"),
        ".AppleSystemUIFontSerif" => SharedString::new_static(".AppleSystemUIFontSerif"),
        _ => SharedString::from(family.to_owned()),
    }
}

fn text_style_with_state(
    s: &mut State,
    family: &str,
    size: f32,
    weight: f32,
    flags: u32,
    color: u32,
    gap: f32,
    kern: f32,
) -> Style {
    let (kern, family) = (finite(kern), shared_family(family));
    let mut face = plain_font(family.clone(), weight, flags, s.platform.as_deref());
    face.features = s.cached_features(flags, kern);
    Style {
        font: face,
        size: finite(size).clamp(1., 400.),
        color: rgba(color).into(),
        gap: finite(gap).max(0.),
        underline: flags & 2 != 0,
        strike: flags & 4 != 0,
        kern,
        attachment: None,
        raw_flags: flags & 0xffff_000f,
        asked: (family, finite(weight).clamp(100., 900.)),
    }
}

fn text_style(family: &str, size: f32, weight: f32, flags: u32, color: u32, gap: f32, kern: f32) -> Style {
    let (kern, family) = (finite(kern), shared_family(family));
    Style {
        font: text_font(family.clone(), weight, flags, kern),
        size: finite(size).clamp(1., 400.),
        color: rgba(color).into(),
        gap: finite(gap).max(0.),
        underline: flags & 2 != 0,
        strike: flags & 4 != 0,
        kern,
        attachment: None,
        raw_flags: flags & 0xffff_000f,
        asked: (family, finite(weight).clamp(100., 900.)),
    }
}

#[cfg(target_os = "linux")]
fn installed(family: SharedString) -> SharedString {
    static MONOSPACED: OnceLock<SharedString> = OnceLock::new();
    static SERIF: OnceLock<SharedString> = OnceLock::new();
    let (chosen, generic, others) = match family.as_ref() {
        "DejaVu Sans Mono" => (&MONOSPACED, gpui::GenericFontFamily::Monospace, [].as_slice()),
        "DejaVu Serif" => (
            &SERIF,
            gpui::GenericFontFamily::Serif,
            ["Noto Serif", "Liberation Serif", "Nimbus Roman", "FreeSerif", "Times New Roman"].as_slice(),
        ),
        _ => return family,
    };
    let choose = || {
        let system = shared();
        let known = |family: &SharedString| system.font_id(&font(family.clone())).is_ok();
        if known(&family) {
            return family;
        }
        let named = || others.iter().copied().map(SharedString::new_static).find(known);
        system.generic_font_family(generic).or_else(named).unwrap_or(family)
    };
    chosen.get_or_init(choose).clone()
}

fn plain_font(family: SharedString, weight: f32, flags: u32, platform: Option<&dyn PlatformTextSystem>) -> Font {
    #[cfg(target_os = "linux")]
    let family = installed(family);
    let mut face: Font = font(family);
    face.weight = FontWeight(finite(weight).clamp(100., 900.));
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    registered::select(&mut face);
    if flags & 1 != 0 {
        face.style = FontStyle::Italic;
    }
    if face.family.as_ref() != ".SystemUIFont" && platform.is_some_and(|platform| platform.font_id(&face).is_err()) {
        face.family = SharedString::new_static(".SystemUIFont");
    }
    face
}

pub(super) fn text_font(family: SharedString, weight: f32, flags: u32, kern: f32) -> Font {
    STATE.with_borrow_mut(|s| {
        let mut face = plain_font(family, weight, flags, s.platform.as_deref());
        if flags & 8 != 0 || (flags >> 16) != 0 || kern != 0. {
            face.features = s.cached_features(flags, kern);
        }
        face
    })
}

#[ffi_export]
pub fn loom_text_span(
    text: char_p::Ref<'_>,
    family: char_p::Ref<'_>,
    size: f32,
    weight: f32,
    flags: u32,
    color: u32,
    gap: f32,
    kern: f32,
) {
    push(text.to_str(), text_style(family.to_str(), size, weight, flags, color, gap, kern));
}

#[ffi_export]
pub fn loom_text_base(family: char_p::Ref<'_>, size: f32, weight: f32, flags: u32, color: u32) {
    let style = text_style(family.to_str(), size, weight, flags, color, 0., 0.);
    STATE.with_borrow_mut(|s| s.base = Some(style));
}

#[ffi_export]
pub fn loom_text_line(start: u32, end: u32, truncated: bool, head: u32, tail: u32) {
    STATE.with_borrow_mut(|s| {
        let place = |index: u32, low: usize| {
            let mut index = (index as usize).clamp(low, s.text.len().max(low));
            while !s.text.is_char_boundary(index) {
                index += 1;
            }
            index
        };
        let start = place(start, 0);
        let end = place(end, start);
        let head = place(head, start).min(end);
        let cut = truncated.then(|| head..place(tail, head).min(end));
        s.rows.push(Row { range: start..end, cut });
    });
}

#[ffi_export]
pub fn loom_text_attachment(text: char_p::Ref<'_>, size: f32, width: f32, gap: f32) {
    push_attachment(text.to_str(), size, width, gap);
}

fn push_attachment(text: &str, size: f32, width: f32, gap: f32) {
    push(
        text,
        Style {
            font: font(".SystemUIFont"),
            size: finite(size).clamp(1., 400.),
            color: rgba(0).into(),
            gap: finite(gap).max(0.),
            underline: false,
            strike: false,
            kern: 0.,
            attachment: Some(finite(width).max(0.)),
            raw_flags: 0,
            asked: Default::default(),
        },
    );
}

fn finish_block(s: &mut State, system: Rc<WindowTextSystem>, base: Style, known_miss: Option<u64>) -> u32 {
    let key = known_miss.unwrap_or_else(|| text_key(&s.text, &s.spans, &base));
    if known_miss.is_none() {
        let newest = s.texts.get(&key).and_then(|id| s.blocks.get(id)).or_else(|| s.recent.get(&key));
        let same = newest.and_then(|block| match &block.source {
            Storage::Saved(source) if source.text == s.text && source.spans == s.spans && source.base == base => Some((block.clone(), source.clone())),
            _ => None,
        });
        if let Some((known, source)) = same {
            if known.lines.iter().map(|line| &line.row).eq(&s.rows) {
                return store(s, known);
            }
            let shaper = Shaper { system: &system, text: &source.text, spans: &source.spans, order: source.order.clone(), has_tabs: source.text.contains('\t') };
            let mut block = shaper.block_with_kept(&s.rows, &base, Some(&known), usize::MAX);
            block.source = Storage::Saved(source);
            return store(s, Rc::new(block));
        }
    }
    let shaper = Shaper::new(&system, &s.text, &s.spans);
    let first_end = s.rows.first().map(|r| r.range.end).filter(|&end| end < s.text.len());
    let last_start = s.rows.last().map(|r| r.range.start).unwrap_or(0);
    let best = first_end.zip(source_key(&s.text, &base)).and_then(|(first_end, key)| {
        let ids = s.sources.get(&key)?;
        let mut found: Option<(&Rc<Block>, usize)> = None;
        for id in ids.iter().rev() {
            let Some(candidate) = s.blocks.get(id) else { continue };
            let Some(source) = candidate.source.as_ref() else { continue };
            if source.base != base || source.text.len() <= first_end {
                continue;
            }
            let unchanged = shaper.unchanged(source);
            if unchanged > first_end && found.is_none_or(|(_, best)| unchanged > best) {
                found = Some((candidate, unchanged));
                if unchanged >= last_start {
                    break;
                }
            }
        }
        found
    });
    let (known, kept) = best.map_or((None, 0), |(candidate, unchanged)| (Some(&**candidate), unchanged));
    let mut block = shaper.block_with_kept(&s.rows, &base, known, kept);
    block.source = Storage::Saved(Rc::new(Source {
        key,
        order: shaper.order,
        text: std::mem::take(&mut s.text),
        spans: std::mem::take(&mut s.spans),
        base,
        is_outdated: Cell::default(),
    }));
    store(s, Rc::new(block))
}

fn private_layout(system: &WindowTextSystem) -> WindowTextSystem {
    WindowTextSystem::new(Arc::clone(system))
}

#[ffi_export]
pub fn loom_text_private_end() -> u32 {
    let _stage = stages::enter(stages::Stage::Shaping);
    STATE.with_borrow_mut(|s| {
        let text = std::mem::take(&mut s.text);
        let spans = std::mem::take(&mut s.spans);
        let Some(base) = s.base.take().or_else(|| spans.first().map(|span| span.style.clone())) else { return 0 };
        let Some(system) = &s.system else { return 0 };
        let mut block = Shaper::new(&private_layout(system), &text, &spans).block(&s.rows, &base, None);
        s.clusters.clear();
        block.source = Storage::Private(Box::new(base));
        store(s, Rc::new(block))
    })
}

#[ffi_export]
pub fn loom_text_end() -> u32 {
    let _stage = stages::enter(stages::Stage::Shaping);
    STATE.with_borrow_mut(|s| {
        let Some(system) = s.system.clone() else { return 0 };
        let Some(base) = s.base.take().or_else(|| s.spans.first().map(|span| span.style.clone())) else { return 0 };
        finish_block(s, system, base, None)
    })
}

fn store(s: &mut State, block: Rc<Block>) -> u32 {
    s.next = s.next.wrapping_add(1).max(1);
    let id = s.next;
    if let Some(removed) = s.blocks.remove(&id) {
        remove_source(s, id, &removed);
    }
    if let Some(source) = block.source.as_ref() {
        s.texts.insert(source.key, id);
        if block.lines.len() > 2 && let Some(key) = source_key(&source.text, &source.base) {
            s.sources.entry(key).or_default().push(id);
        }
    }
    s.blocks.insert(id, block);
    id
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomTextPiece {
    pub id: u32,
    pub count: u32,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomTextPass {
    pub line: u32,
    pub left: f32,
    pub right: f32,
}

#[ffi_export]
pub fn loom_text_piece(id: u32, start: u32, end: u32, token: bool) -> LoomTextPiece {
    STATE.with_borrow_mut(|s| {
        let Some(source) = s.blocks.get(&id).cloned() else { return LoomTextPiece::default() };
        if matches!(&source.source, Storage::Piece(..)) {
            return LoomTextPiece::default();
        }
        let passes = source.passes(start as usize..end as usize, token);
        if passes.is_empty() {
            return LoomTextPiece::default();
        }
        let count = passes.len() as u32;
        let piece = Block {
            lines: Vec::new(),
            ascent: source.ascent,
            descent: source.descent,
            source: Storage::Piece(source, passes),
        };
        LoomTextPiece { id: store(s, Rc::new(piece)), count }
    })
}

#[ffi_export]
pub fn loom_text_pass(id: u32, index: u32) -> LoomTextPass {
    read(id, |block| {
        let Storage::Piece(_, passes) = &block.source else { return LoomTextPass::default() };
        let Some(pass) = passes.get(index as usize) else { return LoomTextPass::default() };
        let (left, right) = pass.clip.as_ref().map_or((0., 0.), |clip| (clip.start, clip.end));
        LoomTextPass { line: pass.line as u32, left, right }
    })
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct LoomTextCluster {
    pub start: u32,
    pub length: u32,
    pub advance: f32,
    pub color: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomTextFace {
    pub ascent: f32,
    pub descent: f32,
    pub cap_height: f32,
    pub x_height: f32,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct LoomTextExtent {
    pub left: f32,
    pub right: f32,
    pub gap: f32,
}

#[ffi_export]
pub fn loom_text_shape(text: char_p::Ref<'_>, family: char_p::Ref<'_>, size: f32, weight: f32, flags: u32, kern: f32) -> u32 {
    shape_paragraph(text.to_str(), family.to_str(), size, weight, flags, kern)
}

#[ffi_export]
pub fn loom_text_private_shape(text: char_p::Ref<'_>, family: char_p::Ref<'_>, size: f32, weight: f32, flags: u32, kern: f32) -> u32 {
    shape_layout(text.to_str(), family.to_str(), size, weight, flags, kern, true)
}

fn shape_paragraph(text: &str, family: &str, size: f32, weight: f32, flags: u32, kern: f32) -> u32 {
    shape_layout(text, family, size, weight, flags, kern, false)
}

fn shape_layout(text: &str, family: &str, size: f32, weight: f32, flags: u32, kern: f32, private: bool) -> u32 {
    let _stage = stages::enter(stages::Stage::Shaping);
    let Some(system) = system() else { return 0 };
    if text.is_empty() || text.len() > MAX_TEXT {
        return 0;
    }
    let mut style = text_style(family, size, weight, flags, 0, 0., kern);
    add_fallbacks(&mut style.font, text);
    let layout = private.then(|| private_layout(&system));
    shape_spans(layout.as_ref().unwrap_or(&system), text, &[Span { range: 0..text.len(), style }])
}

fn shape_spans(system: &WindowTextSystem, text: &str, spans: &[Span]) -> u32 {
    let shaper = Shaper { system, text, spans, order: ReadingOrder::of(text), has_tabs: text.contains('\t') };
    STATE.with_borrow_mut(|s| {
        shaper.clusters(&mut s.clusters);
        s.clusters.len() as u32
    })
}

#[ffi_export]
pub fn loom_text_cluster(index: u32) -> LoomTextCluster {
    STATE.with_borrow(|s| s.clusters.get(index as usize).copied().unwrap_or_default())
}

#[ffi_export]
pub fn loom_text_breaks(text: char_p::Ref<'_>) -> u32 {
    measure_breaks(text.to_str())
}

fn measure_breaks(text: &str) -> u32 {
    let _stage = stages::enter(stages::Stage::Shaping);
    STATE.with_borrow_mut(|s| {
        let blocks = text.as_bytes().chunks_exact(64).zip(s.broken.as_bytes().chunks_exact(64)).take_while(|(a, b)| a == b).count() * 64;
        let same = blocks + text.bytes().skip(blocks).zip(s.broken.bytes().skip(blocks)).take_while(|(a, b)| a == b).count();
        s.breaks.truncate(s.breaks.partition_point(|(end, _)| *end < same).saturating_sub(2));
        while s.breaks.last().is_some_and(|(end, _)| is_inside_a_text_without_spaces(text, *end)) {
            s.breaks.pop();
        }
        let (start, counted) = s.breaks.last().copied().unwrap_or_default();
        line_breaks(text, start, |end, units| s.breaks.push((end, counted + units)));
        if s.broken != text {
            s.order = None;
            s.broken.clear();
            s.broken.push_str(text);
        }
        s.breaks.len() as u32
    })
}

#[ffi_export]
pub fn loom_text_break(index: u32) -> u32 {
    STATE.with_borrow(|s| s.breaks.get(index as usize).map_or(0, |(_, units)| *units))
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct LoomTextLevel {
    pub end: u32,
    pub level: u8,
    pub paragraph: u8,
}

#[ffi_export]
pub fn loom_text_levels(text: char_p::Ref<'_>) -> u32 {
    measure_levels(text.to_str())
}

fn measure_levels(text: &str) -> u32 {
    let _stage = stages::enter(stages::Stage::Shaping);
    let parts = ReadingOrder::of(text).map_or_else(Vec::new, |order| order.parts(text));
    STATE.with_borrow_mut(|s| {
        s.parts = parts;
        s.parts.len() as u32
    })
}

#[ffi_export]
pub fn loom_text_level(index: u32) -> LoomTextLevel {
    STATE.with_borrow(|s| s.parts.get(index as usize).copied().unwrap_or_default())
}

#[ffi_export]
pub fn loom_text_features(set: u32, tags: char_p::Ref<'_>) {
    let tags = tags.to_str().split(',').map(str::to_owned).collect();
    STATE.with_borrow_mut(|s| {
        s.features.insert(set, tags);
        s.feature_cache.clear();
        s.forget_measured();
    });
}

#[ffi_export]
pub fn loom_text_face(family: char_p::Ref<'_>, size: f32, weight: f32, flags: u32) -> LoomTextFace {
    measure_face(family.to_str(), size, weight, flags)
}

fn measure_face(family: &str, size: f32, weight: f32, flags: u32) -> LoomTextFace {
    let clamped_size = finite(size).clamp(1., 400.);
    let clamped_weight = finite(weight).clamp(100., 900.);
    let key_flags = flags & !6;
    let family_shared = shared_family(family);
    let cache_key = (family_shared.clone(), f32_key(clamped_size), f32_key(clamped_weight), key_flags);
    let cached = STATE.with_borrow(|s| s.system.as_ref().and_then(|_| s.face_metrics.get(&cache_key).copied()));
    if let Some(metrics) = cached {
        return metrics;
    }
    let Some(system) = system() else { return LoomTextFace::default() };
    let font = text_font(family_shared, clamped_weight, key_flags, 0.);
    let id = system.resolve_font(&font);
    let metrics = LoomTextFace {
        ascent: system.ascent(id, px(clamped_size)).into(),
        descent: f32::from(system.descent(id, px(clamped_size))).abs(),
        cap_height: system.cap_height(id, px(clamped_size)).into(),
        x_height: system.x_height(id, px(clamped_size)).into(),
    };
    STATE.with_borrow_mut(|s| {
        if s.face_metrics.len() >= 256 {
            s.face_metrics.clear();
        }
        s.face_metrics.insert(cache_key, metrics);
    });
    metrics
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomTextInk {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[ffi_export]
pub fn loom_text_ink(id: u32, line: u32) -> LoomTextInk {
    let Some(platform) = platform() else { return LoomTextInk::default() };
    read(id, |block| {
        let Some((_, segments, part)) = block.drawing(line as usize) else { return LoomTextInk::default() };
        let mut ink: Option<Bounds<f32>> = None;
        for segment in segments {
            let Some(layout) = &segment.layout else { continue };
            for run in part.runs(layout) {
                let units = platform.font_metrics(run.font_id).units_per_em as f32;
                for glyph in part.glyphs(run) {
                    let size = segment.style(glyph.index).size;
                    let origin = point(segment.x + f32::from(glyph.position.x), f32::from(glyph.position.y));
                    let bounds = if glyph.is_emoji {
                        let params = gpui::RenderGlyphParams {
                            font_id: run.font_id, glyph_id: glyph.id, font_size: px(size), scale_factor: 1.,
                            subpixel_variant: point(0, 0), is_emoji: true, subpixel_rendering: false, dilation: 0,
                        };
                        let Ok(rect) = platform.glyph_raster_bounds(&params) else { continue };
                        rect.map(|v| v.0 as f32)
                    } else {
                        let Ok(rect) = platform.typographic_bounds(run.font_id, glyph.id) else { continue };
                        let mut rect = rect / units * size;
                        rect.origin.y = -rect.bottom();
                        rect
                    };
                    if bounds.is_empty() { continue; }
                    let bounds = Bounds { origin: origin + bounds.origin, ..bounds };
                    ink = Some(ink.map_or(bounds, |previous| previous.union(&bounds)));
                }
            }
        }
        ink.map_or_else(LoomTextInk::default, |rect| LoomTextInk {
            x: rect.origin.x, y: rect.origin.y, width: rect.size.width, height: rect.size.height,
        })
    })
}

#[ffi_export]
pub fn loom_text_free(id: u32) {
    STATE.with_borrow_mut(|s| {
        if let Some(removed) = s.blocks.remove(&id) {
            remove_source(s, id, &removed);
        }
    });
}

fn read<T: Default>(id: u32, f: impl FnOnce(&Block) -> T) -> T {
    block(id).map_or_else(T::default, |b| f(&b))
}

fn read_line<T: Default>(id: u32, line: u32, f: impl FnOnce(&Line) -> T) -> T {
    read(id, |b| b.lines.get(line as usize).map_or_else(T::default, |l| f(l)))
}

pub(crate) fn line_bytes(id: u32, line: u32) -> Range<usize> {
    read_line(id, line, |l| l.row.range.clone())
}

#[ffi_export]
pub fn loom_text_ascent(id: u32) -> f32 {
    read(id, |b| b.line_height()[0])
}

#[ffi_export]
pub fn loom_text_descent(id: u32) -> f32 {
    read(id, |b| b.line_height()[1])
}

#[ffi_export]
pub fn loom_text_line_width(id: u32, line: u32) -> f32 {
    read_line(id, line, |l| l.width)
}

#[ffi_export]
pub fn loom_text_x(id: u32, line: u32, byte: u32) -> f32 {
    read_line(id, line, |l| l.x(byte as usize))
}

#[ffi_export]
pub fn loom_text_extent(id: u32, line: u32, start: u32, end: u32) -> LoomTextExtent {
    read_line(id, line, |l| l.extent(start as usize..end as usize))
}

#[ffi_export]
pub fn loom_text_glyph(id: u32, line: u32, byte: u32) -> LoomTextGlyph {
    read_line(id, line, |l| l.glyph(byte as usize))
}

#[ffi_export]
pub fn loom_text_byte(id: u32, line: u32, x: f32) -> u32 {
    read_line(id, line, |l| l.index(finite(x)) as u32)
}

#[ffi_export]
pub fn loom_text_right_to_left(id: u32, line: u32) -> bool {
    read_line(id, line, |l| l.segments.iter().any(|s| s.rtl))
}

#[ffi_export]
pub fn loom_text_extents(id: u32, line: u32, from: u32, to: u32) -> u32 {
    read_line(id, line, |l| l.extents(from as usize..to as usize).len() as u32)
}

#[ffi_export]
pub fn loom_text_extent_edge(id: u32, line: u32, from: u32, to: u32, index: u32, end: bool) -> f32 {
    read_line(id, line, |l| {
        l.extents(from as usize..to as usize).get(index as usize).map_or(0., |e| if end { e.end } else { e.start })
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn system() -> Rc<WindowTextSystem> {
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        cx.add_empty_window().update(|window, _| window.text_system().clone())
    }

    fn style(weight: f32, kern: f32) -> Style {
        let mut font = font(".SystemUIFont");
        font.weight = FontWeight(weight);
        Style { font, size: 13., color: rgba(255).into(), gap: 0., underline: false, strike: false, kern, attachment: None, raw_flags: 0, asked: Default::default() }
    }

    fn rows(text: &str, width: usize) -> Vec<Row> {
        let mut rows = vec![];
        let mut from = 0;
        for end in text.char_indices().map(|(i, c)| i + c.len_utf8()).filter(|end| end % width < 2 || *end == text.len()) {
            rows.push(Row { range: from..end, cut: None });
            from = end;
        }
        rows
    }

    #[test]
    fn a_mark_after_an_arabic_percent_sign_stands_on_its_left() {
        let system = system();
        for text in ["שלום ١٥٪!", "السعر ١٥٪؛", "(السعر ١٥٪)"] {
            let line = Shaper::new(&system, text, &sized(text, &[(text.len(), 13.)])).shape(0..text.len());
            let percent = text.find('٪').unwrap();
            assert!(line.x(percent + '٪'.len_utf8()) < line.x(percent), "{text}");
        }
    }

    fn breaks(text: &str) -> Vec<usize> {
        let count = loom_text_breaks(std::ffi::CString::new(text).unwrap().as_ref().into());
        (0..count).map(|i| loom_text_break(i) as usize).collect()
    }

    fn whole_breaks(text: &str) -> Vec<usize> {
        let mut ends = vec![];
        line_breaks(text, 0, |_, units| ends.push(units as usize));
        ends
    }

    #[test]
    fn words_may_break_where_core_text_breaks_them() {
        for marked in [
            "see ¦https://¦t.me/¦durov/¦123 ¦now",
            "at ¦https://¦example.com/¦a/¦b-¦c/¦2025/12?¦x=1&y=2 ¦now",
            "path /¦usr/¦2/¦bin ¦and ¦a/¦1 ¦or ¦1/2 ¦or ¦24/7",
            "dates ¦25.12.2025 ¦or ¦2025-12-25 ¦or ¦12/25/2025",
            "the ¦-v ¦and ¦--¦flag ¦and ¦- ¦x ¦and ¦well-¦known",
            "range ¦10–¦15 ¦and ¦a ¦–b ¦and ¦x ¦— ¦y",
            "an ¦arrow ¦-> ¦or ¦=> ¦or ¦<- ¦there",
            "f(x)¦$ ¦and ¦(a)¦% ¦and ¦(12)% ¦and ¦12)$ ¦and ¦[a]¦+b",
            "cost ¦$(5) ¦and ¦$¦(a) ¦and ¦$5 ¦and ¦5$ ¦and ¦100%¦(a)",
            "1.% ¦and ¦1,$ ¦and ¦1/% ¦and ¦a.¦$b",
            "x)\u{301}¦$y ¦and ¦1)\u{301}$ ¦and ¦1/\u{301}$",
            "smile :) ¦and :-) ¦and :¦( and ¦wait ... ¦or ! ¦or ?",
            "( a ) ¦and ¦[ b ] ¦and ¦{ c }",
            "tabs\t:)\t¦and\t¦a",
            "ну ¦-то ¦и ¦кто-¦то ¦-ли",
            "שלום ¦בן-¦אדם ¦אל–¦על ¦תל־¦אביב",
            "قال ¦-نعم ¦و ¦١٢/١٢ ¦ثم ¦٥٪",
            "今¦天¦很¦好，¦我¦们¦走¦吧。¦（好）¦50%",
            "주¦세¦요 ¦-¦네 ¦10%",
            "one\u{a0}two ¦\u{a0}three",
            "-a\n¦-b\n¦c",
            "😀 ¦-¦👍 ¦😀-¦a ¦❤️/¦1",
        ] {
            let parts: Vec<&str> = marked.split('¦').collect();
            let ends: Vec<usize> = (1..=parts.len()).map(|count| parts[..count].concat().encode_utf16().count()).collect();
            assert_eq!(breaks(&parts.concat()), ends, "{marked}");
        }
    }

    #[test]
    fn a_text_grown_from_any_cut_has_the_breaks_of_the_whole_text() {
        let parts = [
            "a", "я", "א", "1", "23", " ", " ", "\u{a0}", "\t", "\n", "/", ".", ",", ":", "-", "–", "־", "(", ")", "[", "]", "$", "%", "№", "!", "…", "\"", "»", "\u{301}", "\u{200b}", "\u{fffc}", "天",
            "。", "ไทย", "가", "😀", "🇷🇺", "https://", "://",
        ];
        let mut seed = 11u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        for _ in 0..4000 {
            let text: String = (0..2 + next(12)).map(|_| parts[next(parts.len())]).collect();
            let whole = whole_breaks(&text);
            for (cut, _) in text.char_indices() {
                assert_eq!(breaks(&text[..cut]), whole_breaks(&text[..cut]), "{:?}", &text[..cut]);
                assert_eq!(breaks(&text), whole, "{text:?} from {cut}");
            }
        }
    }

    #[test]
    fn languages_without_spaces_break_between_their_words() {
        for words in [
            &["เรา", "ไป", "เที่ยว", "ทะเล", "กัน", "ไหม"][..],
            &["ພາສາ", "ລາວ", "ເປັນ", "ພາສາ"],
            &["ភាសាខ្មែរ", "ជា", "ភាសាផ្លូវការ", "របស់", "ប្រទេស", "កម្ពុជា"],
            &["မြန်မာဘာသာ", "စကား", "သည်"],
            &["ภาษา", "ไทย ", "15 ", "วัน"],
            &["ไทย", "👨\u{200d}👩\u{200d}👧", "ไทย"],
            &["ภาษา", "ไทย\u{a0}15\u{a0}วัน"],
            &["ภาษา", "ไทย\u{ad}", "ไทย"],
            &["ดีมา", "กเรา"],
            &["เด็กๆ", "ไป"],
            &["เด็ก ", "ๆ"],
            &["ไทย ", "\u{e31}", "ไทย"],
            &["ไทย\n", "\u{e31}", "ไทย"],
            &["今", "天", "天", "气", "很", "好"],
            &["one ", "two"],
        ] {
            let ends: Vec<usize> = words.iter().scan(0, |end, word| { *end += word.encode_utf16().count(); Some(*end) }).collect();
            assert_eq!(breaks(&words.concat()), ends, "{words:?}");
        }
    }

    #[test]
    fn an_unknown_khmer_word_keeps_its_stacked_letters() {
        for text in ["ឡ្ឡឹឡ្ឡុំឡ្ងឺ", "ខ្ឡឹម្ឡាងឡ្យែ", "ភាសាឡ្ឡឹភាសា"] {
            let letters: Vec<u16> = text.encode_utf16().collect();
            for end in breaks(text) {
                assert_ne!(letters[end - 1], 0x17d2, "{text} at {end}");
                assert!(letters.get(end).is_none_or(|next| !(0x17b6..=0x17d3).contains(next)), "{text} at {end}");
            }
        }
    }

    #[test]
    fn a_growing_thai_text_has_the_breaks_of_the_whole_text_at_every_step() {
        let text = "ok สวัสดีครับวันนี้อากาศดีมาก เราไปเที่ยวทะเลกันไหม 15 ภาษาไทย";
        let grown = text.char_indices().map(|(i, c)| text[..i + c.len_utf8()].to_owned());
        let shrunk = text.char_indices().rev().map(|(i, _)| text[..i].to_owned());
        let edited = text.char_indices().map(|(i, _)| format!("{}ไทย{}", &text[..i], &text[i..]));
        for step in grown.chain(shrunk).chain(edited) {
            assert_eq!(breaks(&step), whole_breaks(&step), "{step}");
        }
    }

    #[test]
    fn tabs_reach_the_stops_of_their_line() {
        let system = system();
        let line = |text: &str, spans: &[Span], row: Row| Shaper::new(&system, text, spans).line(&row, &style(400., 0.));
        let whole = |text: &str| line(text, &sized(text, &[(text.len(), 13.)]), Row { range: 0..text.len(), cut: None });
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");

        let plain = whole("a\tb\tc");
        near(plain.x(2), 28.);
        near(plain.x(4), 56.);
        near(plain.width, 56. + whole("c").width);
        assert_eq!(plain.index(40.), 3);

        let mixed = "ab\tcd\te";
        let spans = sized(mixed, &[(1, 13.), (4, 20.), (7, 9.)]);
        let parts = line(mixed, &spans, Row { range: 0..7, cut: None });
        near(parts.x(3), 28.);
        near(parts.x(6), 56.);

        near(tab_advance(27.999998, 0., false), 28.);
        near(tab_advance(27.999998, 6., true), 22.);
        let far = whole(&"\t".repeat(14));
        near(far.x(12), 336.);
        near(far.x(14), 336.);

        let hebrew = whole("\u{5d0}\t\u{5d1}");
        near(hebrew.width, 28.);
        near(hebrew.x(2), 28. - whole("\u{5d0}").width);
        near(hebrew.x(3), whole("\u{5d1}").width);
        let long = whole("\u{5d0}\t\u{5d1}\u{5d1}\u{5d1}\u{5d1}");
        near(long.x(3), long.width - 28.);
        let hung = whole("\u{5d0}\t  ");
        near(hung.x(3), 0.);
        near(hung.x(5), -whole("\u{5d0}  \u{5d0}").width + 2. * whole("\u{5d0}").width);
        near(hung.width, 28. + hung.x(5));
        near(whole("\u{5d0}\t").width, 28.);
        let text = "\u{5d0}\t\u{5d1}";
        let wrapped = line(text, &sized(text, &[(text.len(), 13.)]), Row { range: 0..3, cut: None });
        near(wrapped.width, whole("\u{5d0}").width);

        let text = "a\tbcdef\tg";
        let cut = line(text, &sized(text, &[(text.len(), 13.)]), Row { range: 0..text.len(), cut: Some(3..6) });
        near(cut.x(2), 28.);
        let open = whole(text);
        near(cut.x(8) - cut.x(6), open.x(8) - open.x(6));
    }

    #[test]
    fn bars_follow_the_rules_of_core_text() {
        let system = system();
        let text = "Strike  ";
        let look = Style { underline: true, strike: true, ..style(400., 0.) };
        let spans = [Span { range: 0..text.len(), style: look.clone() }];
        let line = Shaper::new(&system, text, &spans).line(&Row { range: 0..text.len(), cut: None }, &look);
        let segment = &line.segments[0];
        let bars: Vec<_> = segment.bars(&line, 0..text.len(), &look, &system).collect();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0], [0., segment.width.ceil(), 1., 2.]);
        assert_eq!(bars[1][..2], [0., line.width.ceil()]);
        assert!(bars[1][1] < bars[0][1]);
        assert!((bars[1][3] - bars[1][2] - 13. * STRIKE_WEIGHT).abs() < 0.001);
    }

    fn shown(block: &Block) -> Vec<(Row, f32, Vec<(usize, usize, f32, f32)>)> {
        let segments = |l: &Line| l.segments.iter().map(|s| (s.start, s.len, s.x, s.width)).collect();
        block.lines.iter().map(|l| (l.row.clone(), l.width, segments(l))).collect()
    }

    fn sized(text: &str, parts: &[(usize, f32)]) -> Vec<Span> {
        let mut from = 0;
        parts.iter().map(|&(end, size)| Span { range: std::mem::replace(&mut from, end)..end.min(text.len()), style: Style { size, ..style(400., 0.) } }).collect()
    }

    fn places(line: &Line) -> Vec<(Range<usize>, f32)> {
        let mut places: Vec<_> = line.segments.iter().map(|s| (s.start..s.start + s.len, s.x)).collect();
        places.sort_by(|a, b| a.1.total_cmp(&b.1));
        places
    }

    #[test]
    fn a_character_without_a_glyph_joins_neither_a_line_break_nor_a_tab() {
        for (text, glyphs, expected) in [
            ("bc\r\n\u{2028}\u{5d0}", &[0, 1, 2, 3, 7][..], &[1, 1, 2, 1, 1][..]),
            ("ab\u{2028}\u{5d0}", &[0, 1, 5], &[1, 1, 1, 1]),
            ("\u{5d0}\r\n\u{200f}b", &[0, 2, 3, 7], &[1, 2, 1, 1]),
            ("a\u{2029}\u{2029}\u{5d0}", &[0, 7], &[1, 1, 1, 1]),
            ("a\u{b}\u{c}b", &[0, 3], &[1, 1, 1, 1]),
            ("fi\u{5d0}", &[0, 2], &[2, 1]),
            ("a\t\u{200c}\u{5d0}", &[0, 1, 5], &[1, 1, 1, 1]),
        ] {
            let advances: Vec<_> = glyphs.iter().map(|&at| (at, 7.)).collect();
            let mut clusters = Vec::new();
            clusters_of(text, &advances, Vec::new, &mut clusters);
            let lengths: Vec<u32> = clusters.iter().map(|c| c.length).collect();
            assert_eq!(lengths, expected, "{text:?}");
        }
    }

    #[test]
    fn a_paragraph_break_after_hebrew_keeps_the_following_clusters() {
        let system = system();
        for separator in ["\r\n", "\r", "\u{2029}"] {
            let prefix = format!("שלום{separator}");
            let text = format!("{prefix}AB12");
            let spans = sized(&text, &[(text.len(), 13.)]);
            let shaper = Shaper::new(&system, &text, &spans);
            let mut clusters = Vec::new();
            shaper.clusters(&mut clusters);
            let tail = clusters.iter().filter(|c| c.start as usize >= prefix.encode_utf16().count()).collect::<Vec<_>>();
            assert_eq!(tail.len(), 4, "{text:?}");
            assert!(tail.iter().all(|c| c.advance > 0. && c.length == 1));
        }
    }

    #[test]
    fn a_line_after_a_line_separator_takes_its_own_direction() {
        for separator in ['\u{c}', '\u{2028}'] {
            let text = format!("\u{5d0}{separator}b!");
            let order = ReadingOrder::new(&text);
            assert_eq!(order.paragraphs.iter().map(|p| p.level.number()).collect::<Vec<_>>(), [1, 0], "{text:?}");
            assert!(order.levels[text.len() - 2..].iter().all(|level| level.is_ltr()), "{text:?}");
        }
    }

    #[test]
    fn levels_are_counted_in_the_units_of_the_caller() {
        let parts = |text: &str| {
            let count = loom_text_levels(std::ffi::CString::new(text).unwrap().as_ref().into());
            (0..count).map(|i| loom_text_level(i)).map(|part| (part.end, part.level, part.paragraph)).collect::<Vec<_>>()
        };
        assert!(parts("one 🙂 2").is_empty());
        assert_eq!(parts("🙂 שלום 12\nab"), [(8, 1, 1), (10, 2, 1), (11, 1, 1), (13, 0, 0)]);
        assert!(parts("ab").is_empty());
    }

    #[test]
    fn the_order_of_a_text_is_kept_only_until_the_next_text() {
        let text = c"שלום 12";
        let kept = || STATE.with_borrow(|s| s.order.clone());
        loom_text_breaks(text.into());
        loom_text_levels(text.into());
        let order = kept().unwrap();
        assert!(Rc::ptr_eq(&order, &ReadingOrder::of("שלום 12").unwrap()));
        assert_eq!(ReadingOrder::of("12 שלום").unwrap().paragraphs[0].level, Level::rtl());
        loom_text_levels(c"abc שלום".into());
        assert!(Rc::ptr_eq(&order, &kept().unwrap()));
        loom_text_breaks(c"".into());
        assert!(kept().is_none());
    }

    #[test]
    fn the_reading_order_of_random_texts_matches_the_whole_algorithm() {
        let system = system();
        let plain = "aZ\u{439}\u{65e5}  \0\u{5d0}\u{5e9}\u{645}\u{663}\u{66a}\u{60c}12+$%,:!\t\n\u{c}\r\u{1c}\u{85}\u{2028}\u{2029}\u{301}\u{64b}\u{200d}\u{200e}\u{200f}\u{61c}";
        let brackets = "([)]\u{2329}\u{3009}";
        let controls = "\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}";
        let letters = [plain.to_owned(), format!("{plain}{brackets}"), format!("{plain}{brackets}{controls}")].map(|set| set.chars().collect::<Vec<_>>());
        let mut seed = 1u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        let random = |round: usize| {
            let letters = &letters[round % letters.len()];
            (0..1 + next(40)).map(|_| if next(3) == 0 { 'x' } else { letters[next(letters.len())] }).collect()
        };
        let mut texts: Vec<String> = (0..6000).map(random).collect();
        texts.extend(('\u{590}'..='\u{8ff}').map(|c| format!("x \u{5d0}{c}1 x")));
        texts.extend(('\0'..='\u{ffff}').map(|c| format!("({c}\u{5d0}{c}) {c}")));
        let quiet: Vec<_> = "\u{5d0}\u{5e9}\u{645}\u{60c}\u{66a} +$,:!()[]\0\t\n\u{2029}\u{301}\u{64b}\u{200d}\u{200f}\u{61c}".chars().collect();
        let others: Vec<_> = letters.concat();
        texts.extend((0..6000).map(|_| (0..1 + next(30)).map(|_| if next(30) == 0 { others[next(others.len())] } else { quiet[next(quiet.len())] }).collect()));
        let (mut turned, mut quick) = (0, 0);
        for text in texts {
            quick += usize::from(reads_only_right_to_left(&text));
            let shaper = Shaper::new(&system, &text, &[]);
            let Some(order) = &shaper.order else { continue };
            let (mut start, mut paragraphs) = (0, 0);
            for part in text.split_inclusive(['\u{c}', '\u{2028}']) {
                let whole = BidiInfo::new(part, None);
                assert_eq!(order.levels[start..start + part.len()], whole.levels, "{text:?}");
                paragraphs += whole.paragraphs.len();
                for paragraph in &whole.paragraphs {
                    let shifted = |range: &Range<usize>| start + range.start..start + range.end;
                    assert!(order.paragraphs.contains(&ParagraphInfo { range: shifted(&paragraph.range), level: paragraph.level }), "{text:?}");
                    let mut places: Vec<_> = part.char_indices().map(|(i, _)| i).filter(|i| paragraph.range.contains(i)).collect();
                    places.push(paragraph.range.end);
                    let (a, b) = (places[next(places.len())], places[next(places.len())]);
                    let line = a.min(b)..a.max(b);
                    if line.is_empty() {
                        continue;
                    }
                    let along = |(run, rtl): (Range<usize>, bool)| if rtl { run.rev().collect::<Vec<_>>() } else { run.collect() };
                    let (levels, runs) = whole.visual_runs(paragraph, line.clone());
                    let expected: Vec<_> = runs.into_iter().flat_map(|run| along((shifted(&run), levels[run.start].is_rtl()))).collect();
                    assert_eq!(shaper.visual_runs(&shifted(&line)).into_iter().flat_map(along).collect::<Vec<_>>(), expected, "{text:?} {line:?}");
                    turned += usize::from(paragraph.level.is_ltr() && whole.levels[line].iter().any(|level| level.is_rtl()));
                }
                start += part.len();
            }
            assert_eq!(order.paragraphs.len(), paragraphs, "{text:?}");
        }
        assert!(turned > 1000 && quick > 3000, "{turned} {quick}");
        assert!(!reads_only_right_to_left(""));
    }

    #[test]
    fn changing_the_first_strong_letter_reorders_earlier_lines_in_its_paragraph() {
        let system = system();
        let base = style(400., 0.);
        let layout = |word: &str, known: Option<&Block>| {
            let mut text = String::new();
            let mut rows = Vec::new();
            for line in ["Hi ", "12\n", "(34) ", &format!("... {word}! "), "רו"] {
                let start = text.len();
                text.push_str(line);
                rows.push(Row { range: start..text.len(), cut: None });
            }
            let spans = sized(&text, &[(text.len(), 13.)]);
            let shaper = Shaper::new(&system, &text, &spans);
            let mut block = shaper.block(&rows, &base, known);
            block.source = Storage::Saved(Rc::new(Source { key: 0, order: shaper.order, text, spans, base: base.clone(), is_outdated: Cell::default() }));
            block
        };
        let old = layout("call", None);
        let edited = layout("אב", Some(&old));
        let fresh = layout("אב", None);
        assert_ne!(old.lines[2].x(6), fresh.lines[2].x(6));
        assert_eq!(shown(&edited), shown(&fresh));
        assert!(Rc::ptr_eq(&old.lines[0], &edited.lines[0]));
    }

    #[test]
    fn pieces_of_a_right_to_left_line_stand_from_right_to_left() {
        let system = system();
        let text = "אחד שתיים שלוש";
        let (one, two) = (text.find('ש').unwrap(), text.rfind(' ').unwrap());
        let mut spans = sized(text, &[(one, 13.), (two, 17.), (text.len(), 13.)]);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        assert_eq!(places(&line).into_iter().map(|(range, _)| range).collect::<Vec<_>>(), [two..text.len(), one..two, 0..one]);
        assert_eq!(line.x(0), line.width);
        assert!(line.x(text.len()).abs() < 0.01);
        spans[1].style.attachment = Some(20.);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        let picture = line.extents(one..two);
        assert_eq!(picture.len(), 1);
        assert!((picture[0].end - picture[0].start - 20.).abs() < 0.01);
        assert!((line.extents(0..one)[0].start - picture[0].end).abs() < 0.01);
    }

    #[test]
    fn latin_words_and_numbers_keep_their_order_between_hebrew_ones() {
        let system = system();
        let text = "שלום one two 12 עולם";
        let spans = sized(text, &[(text.len(), 13.)]);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        let at = |word: &str| line.extents(text.find(word).map(|i| i..i + word.len()).unwrap())[0].start;
        assert!(at("עולם") < at("one") && at("one") < at("two") && at("two") < at("12") && at("12") < at("שלום"));
        let text = "one שלום עולם two";
        let spans = sized(text, &[(text.len(), 13.)]);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        let at = |word: &str| line.extents(text.find(word).map(|i| i..i + word.len()).unwrap())[0].start;
        assert!(at("one") < at("עולם") && at("עולם") < at("שלום") && at("שלום") < at("two"));
    }

    #[test]
    fn brackets_around_a_number_face_it_in_a_hebrew_line() {
        let system = system();
        let text = "שלום (4) five";
        let spans = sized(text, &[(text.len(), 13.)]);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        let at = |c: char| line.extents(text.find(c).map(|i| i..i + 1).unwrap())[0].start;
        assert!(at('f') < at(')') && at(')') < at('4') && at('4') < at('('));
        let space = text.rfind(' ').unwrap();
        assert!(line.extents(space..space + 1)[0].start < at(')'));
        assert_eq!((mirrored('('), mirrored('\u{bb}'), mirrored('4')), (')', '\u{ab}', '4'));
    }

    #[test]
    fn signs_between_numbers_face_the_way_they_do_between_hebrew_words() {
        let system = system();
        let sign = |text: &str, sign: char| {
            let spans = sized(text, &[(text.len(), 13.)]);
            let line = Shaper::new(&system, text, &spans).shape(0..text.len());
            let index = text.find(sign).unwrap();
            let glyphs = line.segments.iter().flat_map(|s| s.layout.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs).map(|g| (s.start + g.index, g.id)));
            glyphs.into_iter().find(|(at, _)| *at == index).map(|(_, id)| id)
        };
        for c in ['(', '<', '\u{ab}', '‹', '›', '≤', '≥', '⟨', '4'] {
            let between_words = sign(&format!("אב {c} גד"), c);
            assert!(between_words.is_some());
            assert_eq!(sign(&format!("אב 3 {c} 5"), c), between_words, "{c}");
        }
    }

    #[test]
    fn a_wrapped_right_to_left_text_keeps_its_direction_and_hides_the_space() {
        let system = system();
        let text = "שלום לכולם one two";
        let spans = sized(text, &[(text.len(), 13.)]);
        let shaper = Shaper::new(&system, text, &spans);
        let end = text.find("one").unwrap();
        let first = shaper.shape(0..end - 1);
        let rows = [Row { range: 0..end, cut: None }, Row { range: end..text.len(), cut: None }];
        let block = shaper.block(&rows, &style(400., 0.), None);
        let line = &block.lines[0];
        assert_eq!(line.width, first.width);
        assert!((line.x(0) - line.width).abs() < 0.01);
        assert!(block.lines[1].x(block.lines[1].row.range.start) < 1.);
    }

    #[test]
    fn the_ellipsis_of_a_right_to_left_line_is_on_the_left() {
        let system = system();
        let text = "שלום לכולם וברוכים הבאים";
        let spans = sized(text, &[(text.len(), 13.)]);
        let row = Row { range: 0..text.len(), cut: Some(text.find(' ').unwrap()..text.len()) };
        let line = Shaper::new(&system, text, &spans).line(&row, &style(400., 0.));
        let dots = line.segments.iter().find(|s| s.len == 0).unwrap();
        assert!(dots.x == 0. && line.segments[0].x >= dots.width);
        assert_eq!(line.x(text.len()), 0.);
    }

    #[test]
    fn the_ellipsis_stays_beside_the_words_it_shortens() {
        let system = system();
        let visible = |text: &str, cut: Range<usize>| {
            let spans = sized(text, &[(text.len(), 13.)]);
            let line = Shaper::new(&system, text, &spans).line(&Row { range: 0..text.len(), cut: Some(cut) }, &style(13., 0.));
            let mut segments: Vec<_> = line.segments.iter().collect();
            segments.sort_by(|a, b| a.x.total_cmp(&b.x));
            let mut end = 0.;
            for segment in &segments {
                assert!((segment.x - end).abs() < 0.01, "{text}");
                end = segment.x + segment.width;
            }
            assert!((line.width - end).abs() < 0.01, "{text}");
            segments.iter().map(|s| s.text.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("|")
        };
        assert_eq!(visible("אבגדה long title", 15..21), "long|…|אבגדה");
        assert_eq!(visible("long אבגדה וזחט", 9..24), "long|…|אב");
        assert_eq!(visible("אבגדה 12345", 13..16), "12|…|אבגדה");
        assert_eq!(visible("אבגדה long", 11..15), "…|אבגדה");
        assert_eq!(visible("אבגדה long", 0..13), "…|ng");
        assert_eq!(visible("long אבגדה", 2..11), "lo|דה|…");
        assert_eq!(visible("אבגדה 12345 90", 0..17), "…|90");
        assert_eq!(visible("אבגדה 12345 90", 16..19), "12345|…|אבגדה");
        assert_eq!(visible("price אבגדה 12-34", 5..17), "price|…|12-34");
        assert_eq!(visible("price אבגדה 12-34", 0..17), "12-34|…");
        assert_eq!(visible("אבגדה\nlong text here", 4..23), "…|re|אב");
        assert_eq!(visible("abcdef 123 אבג", 3..11), "abc|…|אבג");
        assert_eq!(visible("one two", 3..7), "one|…");
        assert_eq!(visible("Total שלום 250", 4..14), "Tota|…|250");
        assert_eq!(visible("12 קבצים 34", 3..13), "12|…|34");
        assert_eq!(visible("הזמנה 20245678 בדרך", 14..22), "דרך|202|…|הזמנה");
        assert_eq!(visible("abc אבג\u{2029}דהו xyz", 0..3).replace('\u{2029}', "\n"), visible("abc אבג\nדהו xyz", 0..3));
    }

    #[test]
    fn a_point_in_every_right_to_left_script_finds_the_letter_under_it() {
        let system = system();
        for text in ["שלום a", "\u{1e900}\u{1e901}\u{1e902} a", "\u{10d00}\u{10d01} a", "\u{10900}\u{10901} a", "\u{200f}Hello"] {
            let spans = sized(text, &[(text.len(), 13.)]);
            let line = Shaper::new(&system, text, &spans).shape(0..text.len());
            for (index, c) in text.char_indices().filter(|(_, c)| c.is_alphabetic()) {
                let (next, glyph) = (index + c.len_utf8(), line.glyph(index));
                let quarter = (glyph.right - glyph.left) / 4.;
                let (left, right) = (line.index(glyph.left + quarter), line.index(glyph.right - quarter));
                assert_eq!((left, right), if c.is_ascii() { (index, next) } else { (next, index) }, "{text:?} {c:?}");
            }
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_pair_of_country_letters_is_one_flag_in_color() {
        install(bundled());
        let count = loom_text_shape(c"a🇩🇪🇧🇷 b".into(), c"Segoe UI".into(), 20., 400., 0, 0.);
        let flags: Vec<_> = (0..count).map(|index| loom_text_cluster(index)).filter(|c| c.color && c.advance > 0.).map(|c| (c.start, c.length)).collect();
        assert_eq!(flags, [(1, 4), (5, 4)]);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn country_letters_that_make_no_flag_are_drawn_in_boxes() {
        let system = bundled();
        install(system.clone());
        for (text, drawn) in [
            ("🇭 🇪 🇱 🇱 🇴", "🄷 🄴 🄻 🄻 🄾"),
            ("🇪🇳 and 🇺🇰", "🄴🄽 and 🅄🄺"),
            ("🇩🇪🇧🇷🇷", "🇩🇪🇧🇷🅁"),
            ("🇽🇩🇪 and 🇦", "🅇🇩🇪 and 🄰"),
            ("שלום 🇦 ו 🇩🇪", "שלום 🄰 ו 🇩🇪"),
        ] {
            let mut style = style(400., 0.);
            add_fallbacks(&mut style.font, text);
            let glyphs = |text: &str| {
                let layout = layout_line(&system, text, px(20.), &[plain_run(text.len(), &style.font)]);
                let glyphs = layout.runs.iter().flat_map(|run| run.glyphs.iter().map(|glyph| (run.font_id, glyph.id, glyph.index, glyph.position.x)));
                glyphs.collect::<Vec<_>>()
            };
            assert_eq!(glyphs(text), glyphs(drawn), "{text}");
        }
        let widths = |text: &std::ffi::CStr| (0..loom_text_shape(text.into(), c"Segoe UI".into(), 20., 400., 0, 0.)).map(|index| loom_text_cluster(index).advance).collect::<Vec<_>>();
        assert_eq!(widths(c"🇦 b"), widths(c"🄰 b"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn an_emoji_that_the_font_of_windows_lacks_is_drawn_in_color() {
        install(bundled());
        for emoji in ["🥲", "🫶", "🫶🏻", "🫱🏻\u{200d}🫲🏿", "👍🏻", "👩\u{200d}👩\u{200d}👧", "❤\u{fe0f}"] {
            let text = std::ffi::CString::new(format!("a{emoji}🫠👍🏿 b")).unwrap();
            let count = loom_text_shape(text.as_c_str().into(), c"Segoe UI".into(), 20., 400., 0, 0.);
            let drawn: Vec<_> = (0..count).map(|index| loom_text_cluster(index)).filter(|c| c.color && c.advance > 0.).map(|c| (c.start, c.length)).collect();
            let length = emoji.encode_utf16().count() as u32;
            assert_eq!(drawn, [(1, length), (1 + length, 2), (3 + length, 4)], "{emoji}");
        }
    }

    #[test]
    fn only_color_emoji_are_reported_as_emoji() {
        let system = system();
        let text = "a🐱🐶1é👨\u{200d}👩\u{200d}👧";
        let spans = sized(text, &[(text.len(), 13.)]);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        let emoji: Vec<bool> = text.char_indices().take(6).map(|(index, _)| line.glyph(index).emoji).collect();
        assert_eq!(emoji, [false, true, true, false, false, true]);
        assert!(!line.glyph(text.len()).emoji);
    }

    #[test]
    fn a_point_never_splits_a_letter_of_several_glyphs() {
        let system = system();
        for text in ["नमस्ते", "क्\u{200d}ष a", "a 😀\u{200d}😁 b", "ab\r\ncd", "אב 😀\u{200d}😁 ג"] {
            let spans = sized(text, &[(text.len(), 13.)]);
            let line = Shaper::new(&system, text, &spans).shape(0..text.len());
            let letters: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
            for step in 0..=(line.width * 4.) as usize {
                let x = step as f32 / 4.;
                let found = line.index(x);
                let nearest = letters.iter().map(|&letter| (line.x(letter) - x).abs()).fold(f32::MAX, f32::min);
                assert!(letters.contains(&found), "{text:?} at {x} is split at {found}");
                assert!((line.x(found) - x).abs() <= nearest + 0.01, "{text:?} at {x} is nearer to another letter than {found}");
            }
        }
    }

    #[test]
    fn a_point_finds_the_letter_under_it() {
        let system = system();
        let text = "אבגד abc";
        let spans = sized(text, &[(4, 13.), (text.len(), 18.)]);
        let line = Shaper::new(&system, text, &spans).shape(0..text.len());
        for i in text.char_indices().map(|(i, _)| i).filter(|i| *i != 8 && *i != 9) {
            assert_eq!(line.index(line.x(i)), i);
        }
        assert_eq!(line.index(line.width + 50.), 0);
    }

    #[test]
    fn a_zooming_text_is_rastered_in_quarters_of_a_pixel() {
        for device in [1., 1.25, 2.] {
            let mut sizes = vec![];
            for step in 0..=300 {
                let exact = 14. * (1. - step as f32 / 10_000.);
                assert_eq!(raster_size(exact, false, false, device), px(exact));
                let size = raster_size(exact, true, false, device);
                assert!((f32::from(size) - exact).abs() * device < 0.1251, "{size} instead of {exact} at {device}");
                sizes.push(size);
            }
            sizes.dedup();
            assert!(sizes.len() < 6, "{} sizes at {device}", sizes.len());
        }
        assert!(raster_size(0.001, true, false, 1.) > px(0.));
    }

    #[test]
    fn piece_parts_keep_cluster_owners_and_visual_order() {
        let indices = [0, 1, 1, 4, 7, 5, 6, 9];
        let cut = |range: Range<usize>| parts(indices.iter().copied(), &range);
        assert_eq!(cut(1..2), vec![1..3]);
        assert!(cut(2..4).is_empty());
        assert_eq!(cut(1..5), vec![1..4]);
        assert_eq!(cut(4..7), vec![3..4, 5..7]);
        assert!(cut(4..4).is_empty());
        assert!(cut(7..3).is_empty());
        assert!(cut(20..30).is_empty());
    }

    #[test]
    fn piece_slabs_merge_neighbours_and_ignore_zero_advances() {
        let positions = [(0., false), (8., false), (8., true), (15., true), (24., false)];
        assert_eq!(slabs(positions.into_iter(), 30.), vec![8.0..24.0]);
        let rtl = [(0., true), (9., false), (17., true)];
        assert_eq!(slabs(rtl.into_iter(), 25.), vec![-100_000.0..9.0, 17.0..100_000.0]);
        assert!(slabs([(0., false), (8., false)].into_iter(), 15.).is_empty());
    }

    #[test]
    fn piece_uses_the_original_layout_and_keeps_absolute_indices() {
        let system = bundled();
        let text = "office\nABC مرحبا";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        let rows = [Row { range: 0..6, cut: None }, Row { range: 7..text.len(), cut: None }];
        let source = Rc::new(shaper.block(&rows, &spans[0].style, None));
        let layout = source.lines[0].segments[0].layout.as_ref().unwrap();
        let original = layout.runs.iter().flat_map(|run| run.glyphs.iter()).collect::<Vec<_>>();
        let passes = source.passes(1..4, false);
        assert!(!passes.is_empty());
        assert!(passes.iter().all(|pass| pass.line == 0));
        let view = Block {
            lines: Vec::new(),
            ascent: source.ascent,
            descent: source.descent,
            source: Storage::Piece(source.clone(), passes),
        };
        let Storage::Piece(whole, passes) = &view.source else { panic!() };
        assert!(Rc::ptr_eq(whole, &source));
        let mut actual = Vec::new();
        for index in 0..passes.len() {
            let (_, segments, part) = view.drawing(index).unwrap();
            let kept = segments[0].layout.as_ref().unwrap();
            assert!(Arc::ptr_eq(kept, layout));
            for run in part.runs(kept) {
                for glyph in part.glyphs(run) {
                    actual.push((glyph.index, glyph.id, glyph.position));
                }
            }
        }
        let expected = original.iter().filter(|g| (1..4).contains(&g.index))
            .map(|g| (g.index, g.id, g.position)).collect::<Vec<_>>();
        assert_eq!(actual, expected);
        for index in 1..6 {
            if !original.iter().any(|g| g.index == index) {
                assert!(source.passes(index..index + 1, false).is_empty());
            }
        }
        let second = source.passes(7..10, false);
        assert!(!second.is_empty());
        assert!(second.iter().all(|pass| pass.line == 1));
        assert!(source.passes(6..7, false).is_empty());
        assert!(source.passes(0..0, true).is_empty());
    }

    #[test]
    fn piece_treats_the_truncation_token_separately() {
        let system = system();
        let text = "one two three";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        for cut in [0..8, 3..8, 3..text.len()] {
            let row = Row { range: 0..text.len(), cut: Some(cut.clone()) };
            let block = shaper.block(&[row], &spans[0].style, None);
            let token = block.passes(0..0, true);
            assert_eq!(token.len(), 1);
            assert_eq!(block.lines[0].segments[token[0].segment].len, 0);
            let visible = block.passes(0..text.len(), false);
            assert!(visible.iter().all(|pass| block.lines[0].segments[pass.segment].len > 0));
            assert!(block.passes(cut, false).is_empty());
            assert_eq!(block.passes(0..text.len(), true).len(), visible.len() + 1);
        }
    }

    #[test]
    fn piece_distinguishes_empty_segments_from_tokens() {
        let system = system();
        let text = "x\n\none two three\nz";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        let empty = Row { range: 2..2, cut: None };
        let block = shaper.block(&[empty], &spans[0].style, None);
        assert!(block.passes(0..0, true).is_empty());
        for cut in [3..11, 6..11, 6..16] {
            let row = Row { range: 3..16, cut: Some(cut.clone()) };
            let block = shaper.block(&[row], &spans[0].style, None);
            let tokens = block.passes(0..0, true);
            assert_eq!(tokens.len(), 1);
            let token = &block.lines[0].segments[tokens[0].segment];
            assert_eq!(&*token.text, ELLIPSIS);
            assert!(block.passes(cut.clone(), false).is_empty());
            let suffix = block.passes(11..12, false);
            if cut.end == 16 {
                assert!(suffix.is_empty());
            } else {
                assert!(!suffix.is_empty());
                assert!(suffix.iter().all(|pass| block.lines[0].segments[pass.segment].start == 11));
            }
        }
    }

    #[test]
    fn piece_marks_keep_colours_positions_and_decorations() {
        let system = system();
        install(system.clone());
        let text = "ABCDEF";
        let mut spans = colored(text, &[3]);
        for span in &mut spans {
            span.style.underline = true;
            span.style.strike = true;
        }
        let shaper = Shaper::new(&system, text, &spans);
        let row = Row { range: 0..text.len(), cut: None };
        let source = Rc::new(shaper.block(&[row], &spans[0].style, None));
        let passes = source.passes(2..5, false);
        assert!(passes.iter().any(|p| matches!(p.part, Part::Bars) && p.clip.is_some()));
        let count = passes.len();
        let view = Block {
            lines: Vec::new(),
            ascent: source.ascent,
            descent: source.descent,
            source: Storage::Piece(source.clone(), passes),
        };
        let glyphs = |marks: Vec<Mark>| marks.into_iter().filter_map(|mark| match mark {
            Mark::Glyph { origin, font_id, glyph_id, size, color, .. } => Some((origin, font_id, glyph_id, size, color)),
            Mark::Rect(..) => None,
        }).collect::<Vec<_>>();
        let whole = glyphs(source.marks(0, 12., 30., 2., 0.8, None).unwrap());
        let marks = (0..count).flat_map(|i| view.marks(i, 12., 30., 2., 0.8, None).unwrap()).collect::<Vec<_>>();
        assert_eq!(marks.iter().filter(|mark| matches!(mark, Mark::Rect(..))).count(), 4);
        assert_eq!(glyphs(marks), whole[2..5]);
    }

    #[test]
    fn right_to_left_piece_clips_both_bars_and_leaves_glyph_passes_clean() {
        let system = system();
        install(system.clone());
        let text = "אבגדה";
        let style = Style { underline: true, strike: true, ..style(400., 0.) };
        let spans = [Span { range: 0..text.len(), style }];
        let shaper = Shaper::new(&system, text, &spans);
        let row = Row { range: 0..text.len(), cut: None };
        let source = Rc::new(shaper.block(&[row], &spans[0].style, None));
        let line = &source.lines[0];
        let cut = "אב".len();
        let edge = line.x(cut);
        assert!(edge > 0. && edge < line.width);
        let passes = source.passes(0..cut, false);
        let view = Block {
            lines: Vec::new(),
            ascent: source.ascent,
            descent: source.descent,
            source: Storage::Piece(source.clone(), passes),
        };
        let Storage::Piece(_, passes) = &view.source else { panic!() };
        let mut bars = 0;
        let mut glyphs = 0;
        for (i, pass) in passes.iter().enumerate() {
            for mark in view.marks(i, 0., 20., 1., 1., None).unwrap() {
                match mark {
                    Mark::Rect(bounds, _) => {
                        assert!(matches!(pass.part, Part::Bars));
                        let clip = pass.clip.as_ref().unwrap();
                        assert!((f32::from(bounds.left()).max(clip.start) - edge).abs() < 0.01);
                        assert!((f32::from(bounds.right()).min(clip.end) - line.width.ceil()).abs() < 0.01);
                        bars += 1;
                    }
                    Mark::Glyph { .. } => {
                        assert!(matches!(pass.part, Part::Glyphs(..)));
                        glyphs += 1;
                    }
                }
            }
        }
        assert_eq!(bars, 2);
        assert!(glyphs > 0);
    }

    #[test]
    fn private_text_is_never_looked_up_or_published_by_content() {
        reset();
        install(system());
        let make = |private| {
            loom_text_begin();
            loom_text_span(c"abcdef".into(), c".SystemUIFont".into(), 14., 400., 0, 0xff, 0., 0.);
            loom_text_line(0, 6, false, 0, 0);
            if private { loom_text_private_end() } else { loom_text_end() }
        };
        let shaped = loom_text_private_shape(c"abcdef".into(), c".SystemUIFont".into(), 14., 400., 0, 0.);
        assert!(shaped > 0);
        let first = make(true);
        let held = block(first).unwrap();
        STATE.with_borrow(|s| {
            assert!(s.texts.is_empty() && s.sources.is_empty() && s.recent.is_empty());
            assert!(s.text.is_empty() && s.spans.is_empty() && s.clusters.is_empty());
        });
        let public = make(false);
        let second = make(true);
        let shared = block(public).unwrap();
        assert!(!Rc::ptr_eq(&held, &shared));
        assert!(!Rc::ptr_eq(&block(second).unwrap(), &shared));
        assert!(!Rc::ptr_eq(&block(second).unwrap(), &held));
        let layout = |block: &Block| block.lines[0].segments[0].layout.clone().unwrap();
        assert!(!Arc::ptr_eq(&layout(&held), &layout(&shared)));
        assert!(!Arc::ptr_eq(&layout(&held), &layout(&block(second).unwrap())));
        assert_eq!(loom_text_line_width(first, 0), loom_text_line_width(public, 0));
        let piece = loom_text_piece(second, 1, 4, false);
        assert!(piece.count > 0);
        loom_text_free(first);
        loom_text_free(second);
        loom_text_free(piece.id);
        assert_eq!(Rc::strong_count(&held), 1);
        assert_eq!(count(), 1);
        loom_text_free(public);
        assert_eq!(count(), 0);
    }

    #[test]
    fn piece_handles_are_independent_and_release_their_source() {
        reset();
        install(system());
        loom_text_begin();
        loom_text_span(c"abcdef".into(), c".SystemUIFont".into(), 14., 400., 0, 0xff, 0., 0.);
        loom_text_line(0, 6, false, 0, 0);
        let id = loom_text_end();
        let original = block(id).unwrap();
        let a = loom_text_piece(id, 0, 2, false);
        let b = loom_text_piece(id, 2, 6, false);
        assert_ne!(a.id, b.id);
        assert_eq!(loom_text_piece(id, 2, 2, false).count, 0);
        assert_eq!(loom_text_piece(id, 4, 2, false).count, 0);
        assert_eq!(count(), 3);
        loom_text_free(id);
        assert!(block(a.id).unwrap().marks(0, 0., 20., 1., 1., None).is_some());
        assert_eq!(loom_text_pass(b.id, 0).line, 0);
        loom_text_free(a.id);
        loom_text_free(b.id);
        assert_eq!(Rc::strong_count(&original), 1);
        assert_eq!(count(), 0);
        reset();
    }

    #[test]
    fn a_text_that_grows_keeps_its_first_lines() {
        let system = system();
        let base = style(400., 0.);
        let words = ["one", "שלום", "streaming", "مرحبا", "(12:45)", "layout,", "👩‍👩‍👧", "a-b", "end.\n"];
        let (mut text, mut known, mut kept) = (String::new(), None::<Block>, 0);
        for i in 0..160 {
            text = if i == 120 { text.replacen("streaming", "changed", 3) } else { format!("{text}{} ", words[(i * 5 + i / 7) % words.len()]) };
            let spans = [Span { range: 0..text.len(), style: base.clone() }];
            let shaper = Shaper::new(&system, &text, &spans);
            let rows = rows(&text, 40);
            let mut block = shaper.block(&rows, &base, known.as_ref());
            assert_eq!(shown(&block), shown(&shaper.block(&rows, &base, None)), "{text}");
            kept += known.as_ref().map_or(0, |b| b.lines.iter().zip(&block.lines).filter(|(a, b)| Rc::ptr_eq(a, b)).count());
            block.source = Storage::Saved(Rc::new(Source { key: 0, order: shaper.order, text: text.clone(), spans: spans.into(), base: base.clone(), is_outdated: Cell::default() }));
            known = Some(block);
        }
        assert!(kept > 1000, "{kept}");
    }

    #[test]
    fn clusters_cover_the_text_and_add_up_to_its_width() {
        let system = system();
        let has_emoji = system.all_font_names().iter().any(|name| name.ends_with("Color Emoji") || name == "Segoe UI Emoji");
        if !has_emoji {
            eprintln!("no color emoji font is installed, the color of 👋 is not checked");
        }
        for text in ["Résumé fi 👋🏽 e\u{301}", "שלום, one (12:45)", "مرحبا بالعالم لا", "日本語 a\nb"] {
            for kern in [0., 1.5] {
                let spans = [Span { range: 0..text.len(), style: style(400., kern) }];
                let shaper = Shaper::new(&system, text, &spans);
                let mut clusters = Vec::new();
                shaper.clusters(&mut clusters);
                let mut at = 0;
                for cluster in &clusters {
                    assert_eq!(cluster.start, at, "{text}");
                    at += cluster.length;
                }
                assert_eq!(at as usize, text.encode_utf16().count(), "{text}");
                let width: f32 = clusters.iter().map(|c| c.advance).sum();
                assert!((width - shaper.shape(0..text.len()).width).abs() < 0.01, "{text}");
                if has_emoji || !text.contains('👋') {
                    let colored: Vec<_> = clusters.iter().filter(|c| c.color).map(|c| c.start).collect();
                    assert_eq!(colored, text.find('👋').map(|at| text[..at].encode_utf16().count() as u32).into_iter().collect::<Vec<_>>(), "{text}");
                }
            }
        }
    }

    #[test]
    fn a_cut_line_shows_its_head_the_ellipsis_and_its_tail() {
        let system = system();
        let text = "one two three";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        let row = Row { range: 0..text.len(), cut: Some(3..8) };
        let line = shaper.line(&row, &style(700., 0.));
        let parts: Vec<_> = line.segments.iter().map(|s| (s.start, s.len)).collect();
        assert_eq!(parts, [(0, 3), (3, 0), (8, 5)]);
        assert_eq!(line.segments[1].styles[0].1.font.weight.0, 700.);
        assert_eq!(line.width, line.segments[2].x + line.segments[2].width);
        assert_eq!(line.row, row);
    }

    fn test_layout(glyphs: &[(usize, f32)], width: f32, len: usize) -> LineLayout {
        let runs = vec![gpui::ShapedRun {
            font_id: gpui::FontId(0),
            glyphs: gpui::ShapedGlyphs::from_vec(
                glyphs
                    .iter()
                    .map(|&(index, x)| gpui::ShapedGlyph { id: gpui::GlyphId(1), position: point(px(x), px(0.)), index, is_emoji: false })
                    .collect(),
            ),
        }];
        LineLayout { font_size: px(10.), width: px(width), ascent: px(8.), descent: px(2.), runs, len }
    }

    fn shaped(glyphs: &[(usize, f32)], width: f32, len: usize, kern: f32, rtl: bool) -> Line {
        let layout = spaced(&test_layout(glyphs, width, len), "", px(kern));
        let style = Style {
            font: font("test"),
            size: 10.,
            color: Hsla::default(),
            gap: 0.,
            underline: false,
            strike: false,
            kern,
            attachment: None,
            raw_flags: 0,
            asked: Default::default(),
        };
        let width = layout.width.into();
        let segment = Segment { x: 5., width, start: 0, len, rtl, text: SharedString::default(), layout: Some(Arc::new(layout)), styles: vec![(len, style)], gaps: vec![], clusters: OnceCell::new() };
        Line::new(Row { range: 0..len, cut: None }, width, vec![segment])
    }

    fn edges(line: &Line, bytes: Range<usize>) -> Vec<(f32, f32, u32, bool)> {
        bytes.map(|b| line.glyph(b)).map(|g| (g.left, g.right, g.start, g.backwards)).collect()
    }

    #[test]
    fn glyphs_report_their_edges_and_direction() {
        let line = shaped(&[(0, 0.), (1, 10.), (2, 16.)], 20., 3, 1., false);
        assert_eq!(edges(&line, 0..4), [(5., 16., 0, false), (16., 23., 1, false), (23., 28., 2, false), (28., 28., 3, false)]);
        let line = shaped(&[(4, 0.), (2, 10.), (0, 16.)], 20., 6, 0., true);
        assert_eq!(edges(&line, 0..7), [
            (21., 25., 0, true), (21., 25., 0, true), (15., 21., 2, true), (15., 21., 2, true), (5., 15., 4, true), (5., 15., 4, true), (5., 5., 6, true),
        ]);
        let line = shaped(&[(0, 0.), (1, 6.), (6, 12.), (4, 18.)], 24., 8, 0., false);
        assert_eq!([0, 1, 4, 6].map(|b| line.glyph(b).backwards), [false, false, true, true]);
    }

    #[test]
    fn a_ligature_and_a_mark_are_one_glyph() {
        let line = shaped(&[(0, 0.), (3, 12.), (3, 20.)], 20., 6, 0., false);
        assert_eq!((line.glyph(0).glyphs, line.glyph(3).glyphs, line.glyph(6).glyphs), (1, 2, 0));
        assert_eq!(edges(&line, 0..6), [
            (5., 17., 0, false), (5., 17., 0, false), (5., 17., 0, false), (17., 25., 3, false), (17., 25., 3, false), (17., 25., 3, false),
        ]);
    }

    #[test]
    fn the_ellipsis_of_a_cut_line_gets_no_underline_or_strike() {
        let system = system();
        let text = "one two three";
        let look = Style { underline: true, strike: true, ..style(400., 0.) };
        let spans = [Span { range: 0..text.len(), style: look.clone() }];
        let shaper = Shaper::new(&system, text, &spans);
        let line = shaper.line(&Row { range: 0..text.len(), cut: Some(3..8) }, &look);
        let dots = line.segments.iter().find(|s| s.len == 0).unwrap();
        assert!(dots.bars(&line, 0..0, &dots.styles[0].1, &system).next().is_none());
        let head = &line.segments[0];
        assert_eq!(head.bars(&line, 0..3, &head.styles[0].1, &system).count(), 2);
    }

    #[test]
    fn the_cut_is_the_ellipsis_and_a_trailing_space_keeps_its_width() {
        let system = system();
        let text = "one two three ";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        let line = shaper.line(&Row { range: 0..text.len(), cut: Some(4..text.len()) }, &style(400., 0.));
        let (space, dots) = (line.glyph(3), line.glyph(4));
        assert_eq!((space.right, dots.start), (dots.left, 4));
        assert_eq!((dots.left, dots.right), (line.segments[0].width, line.width));
        assert!(space.left < space.right && dots.left < dots.right);
        assert_eq!((line.glyph(6).left, line.glyph(6).right), (dots.left, dots.left));
        let line = shaper.line(&Row { range: 0..text.len(), cut: None }, &style(400., 0.));
        let space = line.glyph(13);
        assert!((space.left - line.width).abs() <= f32::EPSILON * line.width, "{space:?} {}", line.width);
        assert!(space.right > space.left.max(line.width));
    }

    #[test]
    fn a_caret_stands_between_the_letters_of_a_right_to_left_ligature() {
        for (kern, middle) in [(0., 25.), (2., 28.)] {
            let mut line = shaped(&[(4, 0.), (0, 10.)], 30., 6, kern, true);
            line.segments[0].text = "لام".into();
            assert_eq!([0, 2, 4, 6].map(|byte| line.x(byte)), [35. + kern * 2., middle, 15. + kern, 5.]);
            assert_eq!([0, 2, 4, 6].map(|byte| line.index(line.x(byte))), [0, 2, 4, 6]);
            assert_eq!((line.index(middle + 4.), line.index(middle - 4.)), (2, 2));
        }
    }

    #[test]
    fn a_point_in_spaced_hebrew_finds_the_letter_drawn_there() {
        let system = system();
        let text = "שלום לכולם";
        for kern in [0., 5.] {
            let spans = [Span { range: 0..text.len(), style: style(400., kern) }];
            let line = Shaper::new(&system, text, &spans).shape(0..text.len());
            for (i, c) in text.char_indices() {
                let (right, left) = (line.x(i), line.x(i + c.len_utf8()));
                assert!(right - left > kern, "{c}");
                assert_eq!(line.index(right - (right - left) * 0.25), i, "{c}");
                assert_eq!(line.index(right - (right - left) * 0.75), i + c.len_utf8(), "{c}");
            }
        }
    }

    fn colored(text: &str, changes: &[usize]) -> Vec<Span> {
        let ends = changes.iter().copied().chain([text.len()]);
        let starts = [0].into_iter().chain(changes.iter().copied());
        let color = |i: usize| if i % 2 == 0 { rgba(0x000000ff) } else { rgba(0x3390ecff) };
        starts.zip(ends).enumerate().map(|(i, (start, end))| Span { range: start..end, style: Style { color: color(i).into(), ..style(400., 0.) } }).collect()
    }

    #[test]
    fn the_caret_stands_where_a_right_to_left_character_begins() {
        let (system, text) = (system(), "שלום");
        for kern in [0., 1.5] {
            let line = Shaper::new(&system, text, &[Span { range: 0..text.len(), style: style(400., kern) }]).shape(0..text.len());
            let places: Vec<f32> = text.char_indices().map(|(i, _)| i).chain([text.len()]).map(|i| line.x(i)).collect();
            assert!((places[0] - line.width).abs() < 1. && places[4].abs() < 1., "{places:?} in {}", line.width);
            assert!(places.windows(2).all(|pair| pair[1] < pair[0]), "{places:?}");
            for (i, (byte, _)) in text.char_indices().enumerate() {
                assert_eq!(line.index((places[i] * 3. + places[i + 1]) / 4.), byte);
            }
        }
    }

    #[test]
    fn a_line_of_two_directions_has_a_caret_for_each_part() {
        let system = system();
        let shape = |text: &str| Shaper::new(&system, text, &[Span { range: 0..text.len(), style: style(400., 0.) }]).shape(0..text.len());
        let line = shape("שלום abc");
        assert!((line.x(0) - line.width).abs() < 1.);
        assert!(line.x(9) < 1. && line.x(9) < line.x(10) && line.x(10) < line.x(11) && line.x(11) < line.x(12));
        assert_eq!((line.index(1.), line.index(line.width - 1.)), (9, 0));
        let line = shape("abc שלום");
        assert_eq!(line.x(0), 0.);
        assert!(line.x(4) > line.x(12) && line.x(12) > line.x(3));
    }

    #[test]
    fn a_point_beside_a_line_is_at_the_end_that_is_drawn_there() {
        let system = system();
        for (text, left, right) in [("abc", 0, 3), ("שלום", 8, 0), ("שלום abc", 12, 0), ("abc שלום", 0, 12)] {
            let line = Shaper::new(&system, text, &[Span { range: 0..text.len(), style: style(400., 0.) }]).shape(0..text.len());
            assert_eq!((line.index(-1.), line.index(line.width + 1.)), (left, right), "{text}");
        }
    }

    #[test]
    fn right_to_left_spaces_before_zero_are_inside_the_measured_width() {
        let text = "שלום   ";
        let glyphs = [(10, -11.36), (9, -7.57), (8, -3.79), (6, 0.), (4, 9.42), (2, 12.85), (0, 20.30)];
        let layout = Arc::new(test_layout(&glyphs, 42.46, text.len()));
        for kern in [0., 1.5] {
            let segment = placed(text, 0, true, layout.clone(), vec![(text.len(), style(400., kern))]);
            let line = Line::new(Row { range: 0..text.len(), cut: None }, segment.width, vec![segment]);
            for byte in "שלום".len()..=text.len() {
                assert_eq!(line.index(line.x(byte)), byte);
            }
            let advance: f32 = line.glyphs().iter().map(|(_, width)| width).sum();
            assert!((advance - line.width).abs() < 0.01);
            assert!((line.width - 42.46 - kern * 7.).abs() < 0.01);
            assert!((line.x(8) - 11.36 - kern * 3.).abs() < 0.01);
        }
        assert_eq!(layout.runs[0].glyphs[0].position.x, px(-11.36));
        let normalized = Arc::new(test_layout(&[(2, 0.), (0, 4.)], 14., 3));
        let segment = placed("א ", 0, true, normalized.clone(), vec![(3, style(400., 0.))]);
        assert!(Arc::ptr_eq(&normalized, segment.layout.as_ref().unwrap()));
    }

    #[test]
    fn spaces_to_the_left_of_a_right_to_left_line_keep_their_carets() {
        let system = system();
        let text = "שלום   ";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let line = Shaper::new(&system, text, &spans).line(&Row { range: 0..text.len(), cut: None }, &spans[0].style);
        for byte in "שלום".len()..=text.len() {
            assert_eq!(line.index(line.x(byte)), byte);
        }
        assert_eq!(line.index(line.x(text.len()) - 1.), text.len());
    }

    #[test]
    fn a_text_keeps_its_layout_when_a_highlight_moves() {
        let system = system();
        for text in ["Mara met Ty and the office staff at the station", "Привет, встреча на станции", "مرحبا بالعالم"] {
            let segment = |changes: &[usize]| {
                let spans = colored(text, changes);
                Shaper::new(&system, text, &spans).shape(0..text.len()).segments.remove(0)
            };
            let plain = segment(&[]);
            let layout = plain.layout.clone().unwrap();
            let places: Vec<_> = text.char_indices().map(|(i, _)| i).filter(|i| *i > 0 && layout.runs.iter().any(|r| r.glyphs.iter().any(|g| g.index == *i))).collect();
            assert!(places.len() > 8, "{text}");
            for pair in places.windows(3).map(|p| [p[0], p[2]]) {
                let highlighted = segment(&pair);
                assert!(Arc::ptr_eq(&layout, highlighted.layout.as_ref().unwrap()), "{text} {pair:?}");
                assert_eq!(highlighted.width, plain.width);
                for glyph in layout.runs.iter().flat_map(|r| r.glyphs.iter()) {
                    let accent = highlighted.style(glyph.index).color == rgba(0x3390ecff).into();
                    assert_eq!(accent, (pair[0]..pair[1]).contains(&glyph.index), "{text} {pair:?}");
                }
            }
        }
    }

    #[test]
    fn a_click_on_a_kerned_letter_edge_returns_that_letter() {
        let system = system();
        for gap in [0., 4.] {
            let spans = [Span { range: 0..6, style: Style { gap, ..style(400., 10.) } }, Span { range: 6..12, style: style(400., 10.) }];
            let line = Shaper::new(&system, "iiiiiiWWWWWW", &spans).shape(0..12);
            let found: Vec<_> = (0..=12).map(|byte| line.index(line.x(byte))).collect();
            assert_eq!(found, (0..=12).collect::<Vec<_>>(), "{gap}");
        }
    }

    #[test]
    fn gaps_stand_on_both_sides_of_a_word_in_the_other_direction() {
        let system = system();
        for (text, start, end) in [("אבג 12 דהו", 7, 9), ("one שלום two", 4, 12)] {
            for (attachment, kern) in [(None, 0.), (None, 1.5), (Some(16.), 0.)] {
                let spans = |gap: f32| {
                    let span = |range: Range<usize>, gap: f32, attachment: Option<f32>| Span { range, style: Style { gap, attachment, ..style(400., kern) } };
                    [span(0..start, gap, None), span(start..end, gap, attachment), span(end..text.len(), 0., None)]
                };
                let (bare, padded) = (spans(0.), spans(4.));
                let plain = Shaper::new(&system, text, &bare).shape(0..text.len());
                let line = Shaper::new(&system, text, &padded).shape(0..text.len());
                assert!((line.width - plain.width - 8.).abs() < 0.01, "{text}");
                let (word, was) = (line.extent(start..end), plain.extent(start..end));
                assert!((word.left - was.left - 4.).abs() < 0.01 && (word.right - was.right - 4.).abs() < 0.01, "{text} {word:?} {was:?}");
                assert_eq!((word.gap, was.gap), (4., 0.), "{text}");
                for (index, _) in text.char_indices() {
                    assert_eq!(line.index(line.x(index)), plain.index(plain.x(index)), "{text} {index}");
                }
            }
        }
    }

    #[test]
    fn gaps_part_the_words_on_both_sides_without_splitting_them() {
        let system = system();
        for (text, start, end, is_right_to_left) in [("one two three", 4, 7, false), ("שלום עולם טוב לכולם", 9, 24, true), ("مرحبا بالعالم", 11, 25, true)] {
            for kern in [0., 1.5] {
                let spans = |gap: f32| {
                    let span = |range: Range<usize>, gap: f32| Span { range, style: Style { gap, ..style(400., kern) } };
                    [span(0..start, gap), span(start..end, gap), span(end..text.len(), 0.)].into_iter().filter(|s| !s.range.is_empty()).collect::<Vec<_>>()
                };
                let (bare, padded) = (spans(0.), spans(4.));
                let plain = Shaper::new(&system, text, &bare).shape(0..text.len());
                let shaper = Shaper::new(&system, text, &padded);
                let line = shaper.shape(0..text.len());
                let shapes = |line: &Line| line.segments[0].layout.iter().flat_map(|l| &l.runs).flat_map(|r| r.glyphs.iter()).map(|g| (g.id, g.index)).collect::<Vec<_>>();
                assert_eq!(shapes(&line), shapes(&plain), "{text}");
                assert!((line.width - plain.width - 8.).abs() < 0.01, "{text}");
                let (word, was, first) = (line.extent(start..end), plain.extent(start..end), line.extent(0..start));
                assert!((word.right - word.left - was.right + was.left).abs() < 0.01, "{text}");
                assert_eq!((word.gap, was.gap), (4., 0.), "{text}");
                let between = if is_right_to_left { first.left - word.right } else { word.left - first.right };
                assert!((between - 4.).abs() < 0.01, "{text} {between}");
                for (index, _) in text.char_indices() {
                    assert_eq!(line.index(line.x(index)), plain.index(plain.x(index)), "{text} {index}");
                }
                let cut = shaper.line(&Row { range: 0..text.len(), cut: Some(start + 2..text.len()) }, &style(400., 0.));
                let shown = cut.extent(start..end);
                assert_eq!(shown.gap, 0., "{text}");
                assert_eq!(if is_right_to_left { shown.left } else { shown.right - cut.width }, 0., "{text}");
            }
        }
    }

    #[test]
    fn only_a_color_change_inside_a_glyph_splits_the_text() {
        let system = system();
        let text = "Ty met 👩\u{200d}👩\u{200d}👧 there";
        let inside = text.find('\u{200d}').unwrap() + 3;
        let spans = colored(text, &[1, inside]);
        let shaper = Shaper::new(&system, text, &spans);
        let styles: Vec<_> = spans.iter().map(|s| (s.range.end, s.style.clone())).collect();
        let whole = system.layout_line(SharedString::from(text), px(13.), &runs(&styles, &[]), None);
        assert_eq!(changes_inside_glyphs(&whole, &styles), [inside]);
        let split = system.layout_line(SharedString::from(text), px(13.), &runs(&styles, &[inside]), None);
        assert!(Arc::ptr_eq(&split, shaper.shape(0..text.len()).segments[0].layout.as_ref().unwrap()));
        assert_eq!(split.x_for_index(1), whole.x_for_index(1));
        assert_eq!(split.x_for_index(2), whole.x_for_index(2));
    }

    #[test]
    fn thousands_of_tabs_in_one_line_are_placed_quickly() {
        let system = system();
        for (word, rtl) in [("a\t", false), ("\u{5d0}\t", true)] {
            let text = word.repeat(20_000);
            let ends: Vec<_> = (1..text.len()).filter(|end| end % word.len() == 0).collect();
            let mut spans = colored(&text, &ends);
            for span in &mut spans {
                span.style.gap = 1.;
            }
            let shaper = Shaper::new(&system, &text, &spans);
            let mut segments = shaper.pieces(0..text.len(), rtl);
            let begun = std::time::Instant::now();
            shaper.stop_tabs(0., &mut segments);
            assert!(begun.elapsed() < std::time::Duration::from_secs(1));
        }
    }

    #[test]
    fn thousands_of_colors_in_one_line_are_placed_quickly() {
        let system = system();
        let text = "ab ".repeat(20_000);
        let changes: Vec<_> = (1..text.len()).filter(|i| i % 3 == 1).collect();
        let styles: Vec<_> = colored(&text, &changes).into_iter().map(|s| (s.range.end, s.style)).collect();
        let layout = system.layout_line(SharedString::from(text.clone()), px(13.), &runs(&styles, &[]), None);
        let begun = std::time::Instant::now();
        assert!(changes_inside_glyphs(&layout, &styles).is_empty());
        assert!(begun.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn line_breaks_and_carriage_returns_inside_a_segment_match_spaces_across_run_counts() {
        let system = system();
        let raw = "Mara\rmet\nTy\r\nand the office staff";
        let expected = "Mara met Ty  and the office staff";
        for cuts in [
            &[][..],
            &[5][..],
            &[5, 9, 13][..],
            &[2, 5, 9, 13, 17, 21][..],
        ] {
            let raw_spans = colored(raw, cuts);
            let expected_spans = colored(expected, cuts);
            let raw_styles: Vec<_> = raw_spans.iter().map(|s| (s.range.end, s.style.clone())).collect();
            let expected_styles: Vec<_> = expected_spans.iter().map(|s| (s.range.end, s.style.clone())).collect();
            let raw_shaper = Shaper::new(&system, raw, &raw_spans);
            let expected_shaper = Shaper::new(&system, expected, &expected_spans);
            let raw_segment = raw_shaper.segment(raw, 0, false, raw_styles);
            let expected_segment = expected_shaper.segment(expected, 0, false, expected_styles.clone());
            assert_eq!(raw_segment.len, raw.len());
            assert_eq!(raw_segment.width, expected_segment.width);
            assert!(Arc::ptr_eq(
                raw_segment.layout.as_ref().unwrap(),
                expected_segment.layout.as_ref().unwrap(),
            ));
            let direct = system.layout_line(SharedString::from(expected), px(13.), &runs(&expected_styles, &[]), None);
            assert!(Arc::ptr_eq(expected_segment.layout.as_ref().unwrap(), &direct));
        }
    }

    #[test]
    fn a_point_in_spaced_text_finds_the_letter_drawn_there() {
        let system = system();
        let text = "iiiiiiiiWWWWWWWW";
        let line = |kern: f32| {
            let spans = [Span { range: 0..text.len(), style: style(400., kern) }];
            Shaper::new(&system, text, &spans).shape(0..text.len())
        };
        let spaced = line(5.);
        assert!((spaced.width - line(0.).width - 5. * text.len() as f32).abs() < 0.01);
        for i in 0..text.len() {
            let (left, right) = (spaced.x(i), spaced.x(i + 1));
            assert_eq!(spaced.index(left + (right - left) * 0.25), i);
            assert_eq!(spaced.index(left + (right - left) * 0.75), i + 1);
        }
    }

    #[test]
    fn lam_alef_keeps_the_preceding_join_but_not_a_different_font() {
        let system = system();
        let text = "السلام";
        let cut = "السل".len();
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        assert_eq!(shaper.letter_before(cut), "سل");
        let split = "الس".len();
        let spans = [
            Span { range: 0..split, style: style(700., 0.) },
            Span { range: split..text.len(), style: style(400., 0.) },
        ];
        let shaper = Shaper::new(&system, text, &spans);
        assert_eq!(shaper.letter_before(cut), "ل");
        assert_eq!(shaper.letter_before(split), "");
    }

    #[test]
    fn the_context_after_a_cut_has_two_letters_of_the_same_style() {
        let system = system();
        let text = "عَليكم";
        let cut = "عَ".len();
        let split = "عَل".len();
        for (weight, expected) in [(400., "لي"), (700., "ل")] {
            let spans = [
                Span { range: 0..split, style: style(400., 0.) },
                Span { range: split..text.len(), style: style(weight, 0.) },
            ];
            let shaper = Shaper::new(&system, text, &spans);
            assert_eq!(shaper.letter_after(cut), expected);
        }
        let text = "بم\u{64f}حـ";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        assert_eq!(shaper.letter_after("ب".len()), "م\u{64f}ح");
        assert_eq!(shaper.letter_after(text.len()), "");
    }

    #[test]
    fn vowel_marks_do_not_hide_a_font_change_in_the_joining_context() {
        let system = system();
        let text = "سَلا";
        let cut = "سَل".len();
        let split = "س".len();
        for (weight, expected) in [(400., "سَل"), (700., "ل")] {
            let spans = [
                Span { range: 0..split, style: style(weight, 0.) },
                Span { range: split..text.len(), style: style(400., 0.) },
            ];
            let shaper = Shaper::new(&system, text, &spans);
            assert_eq!(shaper.letter_before(cut), expected);
        }
    }

    #[test]
    fn arabic_letters_stay_joined_where_a_word_is_cut() {
        let system = system();
        let text = "السلام عليكم مُحَمَّد";
        let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
        let shaper = Shaper::new(&system, text, &spans);
        let glyphs = |line: &Line| -> Vec<(usize, u32)> {
            let runs = line.segments.iter().filter(|s| s.len > 0).flat_map(|s| s.layout.iter().map(move |l| (s.start, l)));
            let mut glyphs: Vec<_> = runs.flat_map(|(start, l)| l.runs.iter().flat_map(move |r| r.glyphs.iter().map(move |g| (start + g.index, g.id.0)))).collect();
            glyphs.sort_unstable();
            glyphs
        };
        let whole = glyphs(&shaper.shape(0..text.len()));
        for cut in text.char_indices().map(|(i, _)| i).filter(|&i| i > 0 && whole.iter().any(|(index, _)| *index == i)) {
            let parts = [0..cut, cut..text.len()].map(|range| glyphs(&shaper.shape(range)));
            assert_eq!(parts.concat(), whole, "{cut}");
            let row = Row { range: 0..text.len(), cut: Some(cut..text.len()) };
            assert_eq!(glyphs(&shaper.line(&row, &spans[0].style)), parts[0], "{cut}");
            let widths = [0..cut, cut..text.len(), 0..text.len()].map(|range| shaper.shape(range).width);
            assert!((widths[0] + widths[1] - widths[2]).abs() < 0.01, "{cut}");
        }
    }

    pub fn bundled() -> Rc<WindowTextSystem> {
        bundled_on(gpui_platform::current_text_system())
    }

    #[cfg(target_os = "linux")]
    fn without_system_fonts() -> Arc<dyn PlatformTextSystem> {
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"))
    }

    #[cfg(not(target_os = "linux"))]
    fn without_system_fonts() -> Arc<dyn PlatformTextSystem> {
        gpui_platform::current_text_system()
    }

    pub fn install_bundled() {
        let platform = without_system_fonts();
        STATE.with_borrow_mut(|s| s.platform = Some(platform.clone()));
        install(bundled_on(platform));
    }

    fn bundled_on(platform: Arc<dyn PlatformTextSystem>) -> Rc<WindowTextSystem> {
        let mut cx = TestAppContext::builder().with_text_system(platform).build();
        cx.update(super::super::window::load_fonts);
        cx.add_empty_window().update(|window, _| window.text_system().clone())
    }

    #[test]
    fn a_caret_stands_between_the_letters_of_a_ligature() {
        let system = bundled();
        for text in ["office fix", "e\u{301} fi", "👩\u{200d}👩\u{200d}👧 fi"] {
            let spans = [Span { range: 0..text.len(), style: style(400., 0.) }];
            let line = Shaper::new(&system, text, &spans).shape(0..text.len());
            let letters: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
            for letter in letters.windows(2) {
                let (left, right) = (line.x(letter[0]), line.x(letter[1]));
                assert!(right - left > 1., "{text} {letter:?} {left} {right}");
                assert_eq!(line.index(left + (right - left) * 0.25), letter[0], "{text}");
                assert_eq!(line.index(left + (right - left) * 0.75), letter[1], "{text}");
            }
        }
    }

    #[test]
    fn a_picture_borrows_fonts_only_where_no_window_gave_them() {
        std::thread::spawn(|| {
            assert!(loom_ink_begin());
            assert!(!loom_ink_begin());
            assert!(loom_text_shape(c"Ag".into(), c"IBM Plex Sans".into(), 20., 400., 0, 0.) > 0);
            loom_ink_end();
            assert!(super::system().is_none() && super::platform().is_none());
        })
        .join()
        .unwrap();
        install(bundled());
        assert!(!loom_ink_begin());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn code_has_one_width_for_every_letter() {
        std::thread::spawn(|| {
            assert!(loom_ink_begin());
            if super::shared().generic_font_family(gpui::GenericFontFamily::Monospace).is_none() {
                return;
            }
            let [narrow, wide] = [c"iiii", c"mmmm"].map(|text| {
                let count = loom_text_shape(text.into(), c"DejaVu Sans Mono".into(), 20., 400., 0, 0.);
                (0..count).map(|index| loom_text_cluster(index).advance).sum::<f32>()
            });
            assert!(narrow > 0. && (narrow - wide).abs() < 0.01, "{narrow} {wide}");
        })
        .join()
        .unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_page_keeps_a_text_in_the_font_that_stands_in_for_the_asked_one() {
        use crate::desktop::runtime_render::resources::{Face, Row, Span};
        use loom_render::TableRange;
        super::registered::loom_text_register(concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/IBMPlexSans-Italic.ttf\0").try_into().unwrap());
        install(bundled());
        for (family, weight) in [(".SystemUIFont", 500.), ("IBMPlexSans-Italic", 500.), ("DejaVu Serif", 400.), ("DejaVu Sans Mono", 700.)] {
            let face = Face { family, size: 14., weight, flags: 0, color: 255 };
            let bytes = TableRange { start: 0, count: family.len() as u32 };
            let [first, second] = [(); 2].map(|()| super::batch::prepare(family, face, &[Span { bytes, face, gap: 0., kern: 0., attachment: None }], &[Row { bytes, cut: None }]));
            let chosen = super::text_font(family.into(), weight, 0, 0.);
            STATE.with_borrow(|s| {
                assert!(first != second && Rc::ptr_eq(&s.blocks[&first], &s.blocks[&second]), "{family}");
                let super::Storage::Saved(saved) = &s.blocks[&first].source else { panic!("{family}") };
                for font in [&saved.base.font, &saved.spans[0].style.font] {
                    assert_eq!((&font.family, font.weight, font.style), (&chosen.family, chosen.weight, chosen.style), "{family}");
                }
            });
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn serif_is_a_font_of_the_system_with_a_bold_and_an_italic_face() {
        std::thread::spawn(|| {
            assert!(loom_ink_begin());
            let system = super::shared();
            if system.font_id(&gpui::font("Noto Serif")).is_err() {
                return;
            }
            let faces = [(400., 0), (700., 0), (400., 1)]
                .map(|(weight, flags)| system.font_id(&super::text_font("DejaVu Serif".into(), weight, flags, 0.)).unwrap());
            assert!(faces[0] != faces[1] && faces[0] != faces[2] && faces[1] != faces[2]);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_face_takes_the_features_of_its_set() {
        let system = bundled();
        system.add_fonts(vec![include_bytes!("../../fonts/IBMPlexSans-Regular.ttf").as_slice().into()]).unwrap();
        install(system);
        loom_text_features(1, c"ss01".into());
        loom_text_features(2, c"none,sups".into());
        let width = |text: &std::ffi::CStr, set: u32| -> f32 {
            let count = loom_text_shape(text.into(), c"IBM Plex Sans".into(), 20., 400., set << 16, 0.);
            (0..count).map(|index| loom_text_cluster(index).advance).sum()
        };
        assert!(width(c"aa", 1) > width(c"aa", 0) + 1.);
        assert!(width(c"12", 2) < width(c"12", 0) - 5.);
        assert_eq!(width(c"12", 1), width(c"12", 0));
        assert_eq!(width(c"12", 3), width(c"12", 0));
    }

    #[test]
    fn kerning_follows_every_character() {
        install(bundled());
        let line = |text: &std::ffi::CStr, kern: f32| {
            loom_text_begin();
            loom_text_span(text.into(), c".SystemUIFont".into(), 20., 400., 0, 0xff, 0., kern);
            loom_text_line(0, u32::MAX, false, 0, 0);
            let id = loom_text_end();
            let line = block(id).unwrap().lines[0].clone();
            loom_text_free(id);
            line
        };
        let first_letter = |line: &Line| -> Vec<f32> {
            let glyphs = line.segments[0].layout.iter().flat_map(|l| &l.runs).flat_map(|r| r.glyphs.iter());
            glyphs.filter(|g| g.index == 0).map(|g| g.position.x.into()).collect()
        };
        let (accented, spaced) = (line(c"x\u{301}y", 0.), line(c"x\u{301}y", 4.));
        assert!((spaced.width - accented.width - 8.).abs() < 0.01);
        assert_eq!(first_letter(&spaced), first_letter(&accented));
        let ligature = line(c"fix", 4.);
        assert!(ligature.x(0) < ligature.x(1) && ligature.x(1) < ligature.x(2));
    }

    #[test]
    fn source_index_prefers_matching_base_and_frees_buckets() {
        use std::ffi::CString;

        reset();
        install(system());
        let build = |text: &str, color: u32| {
            let c_text = CString::new(text).unwrap();
            let l1 = text.find('\n').unwrap() as u32;
            let l2 = (text[l1 as usize + 1..].find('\n').unwrap() + l1 as usize + 1) as u32;
            loom_text_begin();
            loom_text_span(c_text.as_c_str().into(), c".SystemUIFont".into(), 14., 400., 0, color, 0., 0.);
            loom_text_line(0, l1, false, 0, 0);
            loom_text_line(l1 + 1, l2, false, 0, 0);
            loom_text_line(l2 + 1, text.len() as u32, false, 0, 0);
            loom_text_end()
        };
        let id_match = build("alpha beta gamma line one\nsecond A\nthird A", 0x111111ff);
        let id_wrong = build("alpha beta gamma line one\nsecond MATCHING LONGER\nthird B", 0xff0000ff);
        let id_next = build("alpha beta gamma line one\nsecond MATCHING LONGER\nthird NEW", 0x111111ff);
        let line0_match = block(id_match).unwrap().lines[0].clone();
        let line0_wrong = block(id_wrong).unwrap().lines[0].clone();
        let line0_next = block(id_next).unwrap().lines[0].clone();
        assert!(Rc::ptr_eq(&line0_match, &line0_next));
        assert!(!Rc::ptr_eq(&line0_wrong, &line0_next));
        assert_eq!(STATE.with_borrow(|s| s.sources.len()), 1);
        assert_eq!(STATE.with_borrow(|s| s.sources.values().map(Vec::len).sum::<usize>()), 3);

        let neg_zero = Style { kern: -0.0, ..style(400., 0.0) };
        let pos_zero = Style { kern: 0.0, ..style(400., 0.0) };
        assert_eq!(source_key("alpha", &neg_zero), source_key("alpha", &pos_zero));

        loom_text_begin();
        loom_text_span(c"single line block".into(), c".SystemUIFont".into(), 14., 400., 0, 0x111111ff, 0., 0.);
        loom_text_line(0, u32::MAX, false, 0, 0);
        let id_single = loom_text_end();
        assert_eq!(STATE.with_borrow(|s| s.sources.values().map(Vec::len).sum::<usize>()), 3);

        loom_text_free(id_single);
        loom_text_free(id_match);
        loom_text_free(id_wrong);
        loom_text_free(id_next);
        assert!(STATE.with_borrow(|s| s.sources.is_empty() && s.blocks.is_empty()));
        reset();
    }

    fn laid_out(parts: &[(&str, Style)], base: &Style, rows: &[Row]) -> u32 {
        loom_text_begin();
        for (part, style) in parts {
            push(part, style.clone());
        }
        STATE.with_borrow_mut(|s| (s.base, s.rows) = (Some(base.clone()), rows.to_vec()));
        loom_text_end()
    }

    #[test]
    fn a_text_that_comes_again_with_the_same_rows_is_the_same_block() {
        reset();
        install(system());
        let text = "one \u{5e9}\u{5dc}\u{5d5}\u{5dd} two three";
        let base = style(400., 0.);
        let cut = |cut: Range<usize>| [Row { range: 0..12, cut: None }, Row { range: 12..text.len(), cut: Some(cut) }];
        let made = |parts: &[(&str, Style)], base: &Style, rows: &[Row]| block(laid_out(parts, base, rows)).unwrap();
        let first = laid_out(&[(text, base.clone())], &base, &cut(15..18));
        let kept = block(first).unwrap();
        let second = laid_out(&[(text, base.clone())], &base, &cut(15..18));
        loom_text_free(first);
        assert!(Rc::ptr_eq(&kept, &block(second).unwrap()));
        assert!(Rc::ptr_eq(&kept, &made(&[(text, base.clone())], &base, &cut(15..18))));
        let red = Style { color: rgba(0xff0000ff).into(), ..base.clone() };
        let slanted = Style { font: Font { style: FontStyle::Italic, ..base.font.clone() }, ..base.clone() };
        let changed = text.replace("two", "six");
        for (parts, other, rows) in [
            (vec![(&text[..14], base.clone()), (&text[14..], red.clone())], &base, cut(15..18)),
            (vec![(text, slanted.clone())], &base, cut(15..18)),
            (vec![(text, base.clone())], &red, cut(15..18)),
            (vec![(text, base.clone())], &slanted, cut(15..18)),
            (vec![(text, base.clone())], &base, cut(15..19)),
            (vec![(&changed, base.clone())], &base, cut(15..18)),
        ] {
            let kept = made(&[(text, base.clone())], &base, &cut(15..18));
            assert!(!Rc::ptr_eq(&kept, &made(&parts, other, &rows)));
        }
        let ids: Vec<_> = STATE.with_borrow(|s| s.blocks.keys().copied().collect());
        for id in ids {
            loom_text_free(id);
        }
        assert!(STATE.with_borrow(|s| s.blocks.is_empty() && s.sources.is_empty() && s.texts.is_empty()));
        reset();
    }

    #[test]
    fn a_text_with_other_rows_keeps_its_reading_order_and_the_rows_that_stay() {
        reset();
        install(system());
        let text = "one \u{5e9}\u{5dc}\u{5d5}\u{5dd} two three";
        let base = style(400., 0.);
        let made = |ends: &[usize]| {
            let rows: Vec<_> = ends.iter().scan(0, |from, end| Some(Row { range: std::mem::replace(from, *end)..*end, cut: None })).collect();
            block(laid_out(&[(text, base.clone())], &base, &rows)).unwrap()
        };
        let (first, second) = (made(&[4, 17, text.len()]), made(&[13, 17, text.len()]));
        let order = |block: &Block| block.source.as_ref().unwrap().order.clone().unwrap();
        assert!(Rc::ptr_eq(&order(&first), &order(&second)));
        let kept: Vec<_> = first.lines.iter().zip(&second.lines).map(|(a, b)| Rc::ptr_eq(a, b)).collect();
        assert_eq!(kept, [false, false, true]);
        reset();
    }

    #[test]
    fn texts_that_change_and_come_again_look_like_new_ones() {
        reset();
        let system = system();
        install(system.clone());
        let looks = |block: &Block| -> Vec<_> {
            let segments = |l: &Line| l.segments.iter().map(|s| (s.start, s.len, s.x, s.width, s.rtl, s.text.clone(), s.styles.clone())).collect::<Vec<_>>();
            block.lines.iter().map(|l| (l.row.clone(), l.width, segments(l))).collect()
        };
        let words = ["one ", "two, ", "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ", "(12) ", "\u{645}\u{631}\u{62d}\u{628}\u{627} ", "end.\n", "\u{442}\u{440}\u{438} "];
        let styles = [style(400., 0.), style(700., 0.), Style { color: rgba(0xff0000ff).into(), ..style(400., 0.) }, Style { gap: 3., ..style(400., 1.) }];
        let mut seed = 7u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        let (mut text, mut look) = (vec!["one "], 0);
        let (mut ids, mut again) = (vec![], 0);
        for _ in 0..1200 {
            match next(8) {
                0 => text.truncate(1 + next(text.len())),
                1 => {
                    let at = next(text.len());
                    text[at] = words[next(words.len())];
                }
                2 => text.extend((0..next(12)).map(|_| words[next(words.len())])),
                3 => look = next(styles.len() * styles.len()),
                _ => {}
            }
            let (head, tail) = text.split_at(text.len() / 2);
            let (head, tail) = (head.concat(), tail.concat());
            let (base, other) = (&styles[look % styles.len()], &styles[look / styles.len()]);
            let whole = format!("{head}{tail}");
            let mut rows = rows(&whole, 24 + 8 * next(2));
            if next(4) == 0 {
                let last = rows.last_mut().unwrap();
                last.cut = Some(last.range.start..last.range.end);
            }
            let known = ids.len();
            ids.push(laid_out(&[(&head, base.clone()), (&tail, other.clone())], base, &rows));
            let made = block(ids[known]).unwrap();
            let mut spans = vec![Span { range: 0..head.len(), style: base.clone() }, Span { range: head.len()..whole.len(), style: other.clone() }];
            spans.retain(|span| !span.range.is_empty());
            let fresh = Shaper::new(&system, &whole, &spans).block(&rows, base, None);
            assert_eq!(looks(&made).len(), rows.len());
            assert!(looks(&made) == looks(&fresh), "{whole:?} {rows:?}");
            again += usize::from(ids[..known].iter().any(|id| Rc::ptr_eq(&block(*id).unwrap(), &made)));
            if ids.len() > 12 {
                loom_text_free(ids.swap_remove(next(ids.len())));
            }
        }
        assert!(again > 200, "{again}");
        for id in ids {
            loom_text_free(id);
        }
        assert!(STATE.with_borrow(|s| s.blocks.is_empty() && s.sources.is_empty() && s.texts.is_empty()));
        reset();
    }

    #[test]
    fn the_line_breaks_of_a_text_that_changes_match_a_new_search() {
        reset();
        let check = |shown: &str| {
            assert_eq!(breaks(shown), whole_breaks(shown), "{shown:?}");
        };
        for shown in ["one two three four", "ones two three four", "one two three four"] {
            check(shown);
        }
        let letters: Vec<char> = concat!(
            "ab \u{439}\u{5d0}\u{5b0}\u{661}12-.,!/([{}])\"'%$\u{ab}\u{bb}\n\r\t\u{85}\u{a0}\u{ad}\u{200b}\u{200d}\u{2060}\u{301}\u{fffc}\u{2026}\u{2014}",
            "\u{e01}\u{e32}\u{e34}\u{1000}\u{102c}\u{65e5}\u{3002}\u{3041}\u{ac00}\u{1100}\u{1161}\u{11a8}\u{1f1fa}\u{1f1e6}\u{1f469}\u{1f3fd}\u{2764}\u{fe0f}"
        ).chars().collect();
        let mut seed = 5u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        let mut text = Vec::<char>::new();
        for _ in 0..20000 {
            match next(24) {
                0 => text.clear(),
                1 => text.truncate(text.len() - next(text.len() + 1)),
                2 | 3 => {
                    let at = next(text.len() + 1);
                    text.insert(at, letters[next(letters.len())]);
                }
                _ => text.extend((0..1 + next(3)).map(|_| letters[next(letters.len())])),
            }
            check(&text.iter().collect::<String>());
        }
        reset();
    }

    #[test]
    fn a_hangul_filler_takes_no_room() {
        install(bundled());
        let shape = |text: &std::ffi::CStr| -> (f32, u32) {
            let count = loom_text_shape(text.into(), c".SystemUIFont".into(), 20., 400., 0, 0.);
            (0..count).map(|index| loom_text_cluster(index)).fold((0., 0), |(advance, length), cluster| (advance + cluster.advance, length + cluster.length))
        };
        assert_eq!(shape(c"\u{3164}"), (0., 1));
        assert_eq!(shape(c"n\u{3164}n"), (shape(c"nn").0, 3));
        assert!(shape(c"\u{1100}\u{1161}").0 > 0.);
        assert!(matches!(clean_line("한국 👨‍👩‍👧 \u{2060}"), Cow::Borrowed(_)));
        assert_eq!(clean_line("a\n\u{3164}"), "a \u{2060}");
        reset();
    }

    #[test]
    fn shape_and_breaks_reuse_buffers_and_reset_frees_capacity() {
        reset();
        install(system());
        let long_text = c"The quick brown fox jumps over the lazy dog and keeps going across many words.";
        let short_text = c"Short words here.";
        let count_long = loom_text_shape(long_text.into(), c".SystemUIFont".into(), 14., 400., 0, 0.);
        assert!(count_long > 20);
        let (clusters_ptr, clusters_cap) = STATE.with_borrow(|s| (s.clusters.as_ptr(), s.clusters.capacity()));
        let count_short = loom_text_shape(short_text.into(), c".SystemUIFont".into(), 14., 400., 0, 0.);
        assert!(count_short > 0 && count_short < count_long);
        assert_eq!(STATE.with_borrow(|s| (s.clusters.as_ptr(), s.clusters.capacity())), (clusters_ptr, clusters_cap));

        let breaks_long = loom_text_breaks(long_text.into());
        assert!(breaks_long > 5);
        let (breaks_ptr, breaks_cap) = STATE.with_borrow(|s| (s.breaks.as_ptr(), s.breaks.capacity()));
        let breaks_short = loom_text_breaks(short_text.into());
        assert!(breaks_short > 0 && breaks_short < breaks_long);
        assert_eq!(STATE.with_borrow(|s| (s.breaks.as_ptr(), s.breaks.capacity())), (breaks_ptr, breaks_cap));

        loom_text_begin();
        loom_text_span(long_text.into(), c".SystemUIFont".into(), 14., 400., 0, 0x000000ff, 0., 0.);
        loom_text_line(0, 20, false, 0, 0);
        loom_text_line(20, 40, false, 0, 0);
        loom_text_line(40, u32::MAX, false, 0, 0);
        let stale = loom_text_end();
        assert!(STATE.with_borrow(|s| !s.blocks.is_empty() && !s.sources.is_empty()));

        reset();
        STATE.with_borrow(|s| {
            assert!(s.system.is_some());
            assert_eq!(s.blocks.capacity(), 0);
            assert_eq!(s.sources.capacity(), 0);
            assert_eq!(s.text.capacity(), 0);
            assert_eq!(s.spans.capacity(), 0);
            assert_eq!(s.rows.capacity(), 0);
            assert_eq!(s.clusters.capacity(), 0);
            assert_eq!(s.breaks.capacity(), 0);
            assert!(s.base.is_none());
        });

        loom_text_begin();
        loom_text_span(short_text.into(), c".SystemUIFont".into(), 14., 400., 0, 0x000000ff, 0., 0.);
        loom_text_line(0, u32::MAX, false, 0, 0);
        let current = loom_text_end();
        loom_text_free(stale);
        assert!(block(current).is_some());
        loom_text_free(current);
    }

    #[test]
    fn trimmed_line_matches_reshaped_width_without_reshaping() {
        let system = bundled();
        system.add_fonts(vec![include_bytes!("../../fonts/IBMPlexSans-Regular.ttf").as_slice().into()]).unwrap();
        let make_style = |family: &str, size: f32, weight: f32, gap: f32, kern: f32| {
            let mut f = font(SharedString::from(family.to_owned()));
            f.weight = FontWeight(weight);
            Style { font: f, size, color: rgba(255).into(), gap, underline: false, strike: false, kern, attachment: None, raw_flags: 0, asked: Default::default() }
        };
        let reference = |shaper: &Shaper<'_>, row: &Row| {
            let rtl = shaper.opens_right_to_left(row.range.start);
            let mut line = shaper.shape(row.range.clone());
            let ink = shaper.trimmed(row.range.clone());
            if ink != row.range {
                let width = shaper.shape(ink).width;
                if rtl {
                    shift_segments(&mut line.segments, width - line.width);
                }
                return Line::new(line.row, width, line.segments);
            }
            line
        };
        let check = |name: &str, text: &str, spans: &[Span], rows: &[Row]| {
            let base = spans[0].style.clone();
            let shaper = Shaper::new(&system, text, spans);
            for row in rows {
                let got = shaper.line(row, &base);
                let exp = reference(&shaper, row);
                assert!((got.width - exp.width).abs() < 1e-4, "{name}: width {} vs {}", got.width, exp.width);
                assert_eq!(got.row, exp.row, "{name}: row");
                assert_eq!(got.segments.len(), exp.segments.len(), "{name}: segments");
                for (a, b) in got.segments.iter().zip(&exp.segments) {
                    assert_eq!((a.start, a.len, a.x, a.width), (b.start, b.len, b.x, b.width), "{name}: seg");
                }
                assert_eq!(
                    (got.reach_left, got.reach_top, got.reach_right, got.reach_bottom),
                    (exp.reach_left, exp.reach_top, exp.reach_right, exp.reach_bottom),
                    "{name}: reach"
                );
                for (byte, _) in text[row.range.clone()].char_indices() {
                    let i = row.range.start + byte;
                    assert!((got.x(i) - exp.x(i)).abs() < 1e-4, "{name}: x({i})");
                }
                assert!((got.x(row.range.end) - exp.x(row.range.end)).abs() < 1e-4, "{name}: x(end)");
            }
        };
        for fam in [".SystemUIFont", "IBM Plex Sans"] {
            for kern in [0., 1.5] {
                let st = make_style(fam, 14., 400., 0., kern);
                for text in [
                    "Hello world ",
                    "Multiple spaces   ",
                    "Tab end\t",
                    "Carriage\r\n",
                    "Line break\n",
                    "nbsp\u{00A0}",
                    "Emoji 😀 ",
                    "Привет мир ",
                    "Γεια σου ",
                    "日本語 ",
                    "   ",
                    "שלום ",
                    "שלום   ",
                    "مرحبا ",
                    "שלום one ",
                    "one שלום ",
                    "first line \nשלום ",
                ] {
                    let spans = [Span { range: 0..text.len(), style: st.clone() }];
                    let rows = if let Some(nl) = text.find('\n').filter(|&i| i + 1 < text.len()) {
                        vec![Row { range: 0..nl + 1, cut: None }, Row { range: nl + 1..text.len(), cut: None }]
                    } else {
                        vec![Row { range: 0..text.len(), cut: None }]
                    };
                    check(&format!("{fam}:{kern}:{text:?}"), text, &spans, &rows);
                }
            }
        }
        let st = make_style(".SystemUIFont", 14., 400., 0., 0.);
        check(
            "color_before_space",
            "Hello world ",
            &[
                Span { range: 0..11, style: st.clone() },
                Span { range: 11..12, style: Style { color: rgba(0xff0000ff).into(), ..st.clone() } },
            ],
            &[Row { range: 0..12, cut: None }],
        );
        check(
            "size_before_space",
            "Hello world ",
            &[
                Span { range: 0..11, style: st.clone() },
                Span { range: 11..12, style: make_style(".SystemUIFont", 18., 400., 0., 0.) },
            ],
            &[Row { range: 0..12, cut: None }],
        );
        check(
            "gap_at_ink_end",
            "Hello world ",
            &[
                Span { range: 0..11, style: make_style(".SystemUIFont", 14., 400., 5., 0.) },
                Span { range: 11..12, style: st.clone() },
            ],
            &[Row { range: 0..12, cut: None }],
        );
        check(
            "gap_after_ink_end",
            "Hello world ",
            &[Span { range: 0..12, style: make_style(".SystemUIFont", 14., 400., 5., 0.) }],
            &[Row { range: 0..12, cut: None }],
        );
        check(
            "gap_both_spans",
            "Hello world ",
            &[
                Span { range: 0..6, style: make_style(".SystemUIFont", 14., 400., 4., 0.) },
                Span { range: 6..12, style: make_style(".SystemUIFont", 14., 400., 5., 0.) },
            ],
            &[Row { range: 0..12, cut: None }],
        );
        check(
            "attachment_before_space",
            "Hi X ",
            &[
                Span { range: 0..3, style: st.clone() },
                Span { range: 3..4, style: Style { attachment: Some(20.), ..st.clone() } },
                Span { range: 4..5, style: st.clone() },
            ],
            &[Row { range: 0..5, cut: None }],
        );
        check(
            "attachment_space",
            "Hi   ",
            &[
                Span { range: 0..2, style: st.clone() },
                Span { range: 2..5, style: Style { attachment: Some(20.), ..st.clone() } },
            ],
            &[Row { range: 0..5, cut: None }],
        );
        check(
            "attachment_straddling_ink_end",
            "Hi X ",
            &[
                Span { range: 0..3, style: st.clone() },
                Span { range: 3..5, style: Style { attachment: Some(20.), ..st.clone() } },
            ],
            &[Row { range: 0..5, cut: None }],
        );
        let rtl_text = "שלום\none ";
        check(
            "rtl_paragraph_ltr_row_gap",
            rtl_text,
            &[
                Span { range: 0.."שלום\n".len(), style: st.clone() },
                Span { range: "שלום\n".len().."שלום\none".len(), style: make_style(".SystemUIFont", 14., 400., 5., 0.) },
                Span { range: "שלום\none".len()..rtl_text.len(), style: st.clone() },
            ],
            &[Row { range: "שלום\n".len()..rtl_text.len(), cut: None }],
        );
        let text_a = "one two A ";
        let st_arial = make_style("Arial", 14., 400., 0., 0.);
        let spans_a = [Span { range: 0..text_a.len(), style: st_arial.clone() }];
        let sh = Shaper::new(&system, text_a, &spans_a);
        let line_a = sh.line(&Row { range: 0..text_a.len(), cut: None }, &st_arial);
        let space_a = line_a.glyph(text_a.len() - 1);
        assert!((space_a.left - line_a.width).abs() <= f32::EPSILON * line_a.width, "{space_a:?} {}", line_a.width);
        assert!(space_a.right > space_a.left.max(line_a.width));
        let text_tab = "שלום\t  ";
        let spans_tab = [Span { range: 0..text_tab.len(), style: st.clone() }];
        let line_tab = Shaper::new(&system, text_tab, &spans_tab).line(&Row { range: 0..text_tab.len(), cut: None }, &st);
        let reach = (line_tab.reach_left, line_tab.reach_top, line_tab.reach_right, line_tab.reach_bottom);
        assert!(line_tab.segments.iter().any(|s| s.x < 0.), "the trailing spaces hang out on the left");
        let fresh = Line::new(line_tab.row, line_tab.width, line_tab.segments);
        assert_eq!(reach, (fresh.reach_left, fresh.reach_top, fresh.reach_right, fresh.reach_bottom), "tab: reach");
        let line_rtl_ws = shaper_rtl_ws(&system, "שלום\n   ", &st);
        assert_eq!(line_rtl_ws.width, 0.);
    }

    fn shaper_rtl_ws(system: &WindowTextSystem, text: &str, st: &Style) -> Line {
        let spans = [Span { range: 0..text.len(), style: st.clone() }];
        let shaper = Shaper::new(system, text, &spans);
        let start = text.find('\n').unwrap() + 1;
        shaper.line(&Row { range: start..text.len(), cut: None }, st)
    }
}

#[cfg(all(test, feature = "capture"))]
mod painted_emoji_tests {
    use super::*;
    use gpui::{AppContext, Bounds, Context, IntoElement, Render, Styled, TestAppContext, canvas, size};
    use std::ffi::CStr;

    struct Label {
        text: &'static CStr,
        color: u32,
        opacity: f32,
        zoom: Option<f32>,
    }

    impl Render for Label {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let Label { text, color, opacity, zoom } = *self;
            let paint = move |_, _, window: &mut Window, cx: &mut App| {
                install(window.text_system().clone());
                loom_text_begin();
                loom_text_span(text.into(), c".SystemUIFont".into(), 20., 400., 0, color, 0., 0.);
                loom_text_line(0, u32::MAX, false, 0, 0);
                let id = loom_text_end();
                if let Some(block) = block(id) {
                    block.paint(0, 4., 28., zoom.unwrap_or(1.), zoom.is_some(), opacity, None, window, cx);
                }
                loom_text_free(id);
            };
            canvas(|_, _, _| {}, paint).size_full()
        }
    }

    fn pixels(text: &'static CStr, color: u32, opacity: f32) -> Vec<u8> {
        shot(Label { text, color, opacity, zoom: None })
    }

    fn shot(label: Label) -> Vec<u8> {
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).with_renderer_factory(gpui_platform::current_headless_renderer).build();
        let window = cx.open_headless_window(size(px(80.), px(40.)), |_, cx| cx.new(|_| label)).unwrap();
        cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        cx.capture_screenshot(window.into()).unwrap().into_bytes()
    }

    #[test]
    fn transparent_emoji_are_not_painted() {
        let blank = pixels(c" ", 0xff, 1.);
        assert_ne!(pixels(c"👋", 0xff, 1.), blank);
        let hidden = [pixels(c"👋", 0, 1.), pixels(c"👋", 0xff, 0.)];
        assert_eq!(hidden.map(|shown| shown != blank), [false, false]);
    }

    #[test]
    fn the_emoji_of_a_zooming_text_change_every_half_pixel() {
        let zoomed = |scale| shot(Label { text: c"👋", color: 0xff, opacity: 1., zoom: Some(scale) });
        let picture = zoomed(1.);
        assert!(zoomed(1.005) == picture);
        assert!(zoomed(1.03) != picture);
    }

    #[test]
    fn clipped_rich_lines_cull_offscreen_and_match_direct_paint() {
        use gpui::ContentMask;
        use std::ffi::CString;

        enum Mode {
            Blank,
            AllViaBlock,
            VisibleDirect,
            OffscreenOnly,
            SingleVisibleRed,
        }

        struct SceneView {
            mode: Mode,
        }

        fn paint_line_direct(block: &Block, index: usize, x: f32, baseline: f32, window: &mut Window) {
            let line = &block.lines[index];
            for s in &line.segments {
                let Some(layout) = &s.layout else { continue };
                let mut from = 0;
                for (end, style) in &s.styles {
                    for bar in s.bars(line, from..*end, style, window.text_system()) {
                        window.paint_quad(fill(placed_bar(bar, x, baseline, 1.), style.color));
                    }
                    from = *end;
                }
                for run in &layout.runs {
                    for glyph in run.glyphs.iter() {
                        let style = s.style(glyph.index);
                        let gx = s.x + f32::from(glyph.position.x);
                        let origin = point(px(x + gx), px(baseline + f32::from(glyph.position.y)));
                        let side = px(style.size);
                        let result = if !glyph.is_emoji {
                            window.paint_glyph(spot(origin, side, window.scale_factor()), run.font_id, glyph.id, side, style.color)
                        } else if style.color.a > 0. {
                            window.paint_emoji(emoji_spot(origin, window.scale_factor()), run.font_id, glyph.id, side)
                        } else {
                            Ok(())
                        };
                        result.unwrap();
                    }
                }
            }
        }

        impl Render for SceneView {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let mode = match self.mode {
                    Mode::Blank => 0,
                    Mode::AllViaBlock => 1,
                    Mode::VisibleDirect => 2,
                    Mode::OffscreenOnly => 3,
                    Mode::SingleVisibleRed => 4,
                };
                let paint = move |_, _, window: &mut Window, cx: &mut App| {
                    if mode == 0 {
                        return;
                    }
                    install(window.text_system().clone());
                    let rows = [
                        ("TOP OFFSCREEN", 0xff0000ff, 6),
                        ("Partial top 👋", 0x112233ff, 2),
                        ("Middle rich 👋", 0x224466ff, 4),
                        ("Partial bot 👋", 0x331144ff, 6),
                        ("BOT OFFSCREEN", 0xff0000ff, 6),
                    ];
                    let mut ranges = Vec::new();
                    loom_text_begin();
                    let mut pos = 0u32;
                    for (text, color, flags) in rows {
                        let c = CString::new(text).unwrap();
                        loom_text_span(c.as_c_str().into(), c".SystemUIFont".into(), 18., 400., flags, color, 0., 0.);
                        let end = pos + text.len() as u32;
                        loom_text_line(pos, end, false, 0, 0);
                        ranges.push((pos, end));
                        pos = end;
                    }
                    let id = loom_text_end();
                    let blk = block(id).unwrap();
                    let clip = Bounds::new(point(px(0.), px(62.)), size(px(220.), px(64.)));
                    let baselines = [24., 68., 98., 128., 220.];
                    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                        match mode {
                            1 => {
                                for (i, &baseline) in baselines.iter().enumerate() {
                                    blk.paint(i, 12., baseline, 1., false, 1., None, window, cx);
                                }
                            }
                            2 => {
                                for i in 1..=3 {
                                    paint_line_direct(&blk, i, 12., baselines[i], window);
                                }
                            }
                            3 => {
                                blk.paint(0, 12., baselines[0], 1., false, 1., None, window, cx);
                                blk.paint(4, 12., baselines[4], 1., false, 1., None, window, cx);
                            }
                            4 => {
                                blk.paint(0, 12., baselines[2], 1., false, 1., None, window, cx);
                            }
                            _ => {}
                        }
                    });
                    loom_text_free(id);
                };
                canvas(|_, _, _| {}, paint).size_full()
            }
        }

        let render = |mode: Mode| {
            let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).with_renderer_factory(gpui_platform::current_headless_renderer).build();
            let window = cx.open_headless_window(size(px(240.), px(240.)), |_, cx| cx.new(|_| SceneView { mode })).unwrap();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
            cx.capture_screenshot(window.into()).unwrap().into_bytes()
        };

        let blank = render(Mode::Blank);
        let all_via_block = render(Mode::AllViaBlock);
        let visible_direct = render(Mode::VisibleDirect);
        let offscreen_only = render(Mode::OffscreenOnly);
        let visible_red = render(Mode::SingleVisibleRed);

        assert_ne!(all_via_block, blank);
        assert_eq!(all_via_block, visible_direct);
        assert_eq!(offscreen_only, blank);
        assert_ne!(visible_red, blank);
    }

    #[test]
    fn a_line_painted_in_runs_looks_like_its_letters() {
        struct Lines {
            in_runs: bool,
            zoom: Option<f32>,
        }

        impl Render for Lines {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let Lines { in_runs, zoom } = *self;
                let (scale, zooms) = (zoom.unwrap_or(1.), zoom.is_some());
                let paint = move |_, _, window: &mut Window, cx: &mut App| {
                    install(window.text_system().clone());
                    let rows: [&[(&CStr, f32, u32, u32, f32)]; 4] = [
                        &[(c"Plain letters", 400., 0, 0x112233ff, 0.)],
                        &[(c"Red ", 400., 2, 0xff0000ff, 0.), (c"bold ", 700., 0, 0x00aa0080, 0.), (c"blue \u{1f44b} end", 400., 4, 0x0000ffff, 0.)],
                        &[(c"\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}", 400., 0, 0x331144ff, 0.)],
                        &[(c"Spaced ", 400., 0, 0x224466ff, 1.3), (c"\u{1f44b}\u{1f600}", 400., 0, 0x22446640, 1.3), (c"\u{1f600}", 400., 0, 0x22446600, 1.3)],
                    ];
                    for (row, spans) in rows.into_iter().enumerate() {
                        loom_text_begin();
                        for &(text, weight, flags, color, kern) in spans {
                            loom_text_span(text.into(), c".SystemUIFont".into(), 17., weight, flags, color, 0., kern);
                        }
                        loom_text_line(0, u32::MAX, false, 0, 0);
                        let id = loom_text_end();
                        let block = block(id).unwrap();
                        for (column, (opacity, ink)) in [(1., None), (0.6, None), (0.8, Some(Hsla::from(rgba(0xcc6600c0))))].into_iter().enumerate() {
                            let (x, baseline) = (3.3 + column as f32 * 150., 20.4 + row as f32 * 26.7);
                            if in_runs {
                                block.paint(0, x, baseline, scale, zooms, opacity, ink, window, cx);
                                continue;
                            }
                            window.paint_layer(|window| {
                                for s in &block.lines[0].segments {
                                    s.paint_bars(&block.lines[0], &s.styles, x, baseline, scale, opacity, ink, window);
                                    for run in &s.layout.as_ref().unwrap().runs {
                                        for glyph in run.glyphs.iter() {
                                            s.paint_glyph(run.font_id, glyph, x, baseline, scale, zooms, opacity, ink, window);
                                        }
                                    }
                                }
                            });
                        }
                        loom_text_free(id);
                    }
                };
                canvas(|_, _, _| {}, paint).size_full()
            }
        }

        let shot = |in_runs, zoom| {
            let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).with_renderer_factory(gpui_platform::current_headless_renderer).build();
            let window = cx.open_headless_window(size(px(430.), px(120.)), |_, cx| cx.new(|_| Lines { in_runs, zoom })).unwrap();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx)).unwrap();
            cx.capture_screenshot(window.into()).unwrap().into_bytes()
        };
        for zoom in [None, Some(1.03)] {
            let runs = shot(true, zoom);
            assert!(runs.chunks(4).any(|pixel| pixel != &runs[..4]));
            assert_eq!(runs, shot(false, zoom));
        }
    }

    #[test]
    fn right_to_left_fast_path_matches_ascii_and_rtl_scripts() {
        assert!(!right_to_left(""));
        assert!(!right_to_left("Hello, Loom 123!"));
        assert!(!right_to_left("Привет мир 🙂"));
        assert!(right_to_left("שלום"));
        assert!(right_to_left("hello مرحبا"));
    }

    #[test]
    fn cached_emoji_rasterizes_once_and_respects_bounds_and_invalidation() {
        use gpui::{FontMetrics, FontRun, NoopTextSystem, Size, TextRenderingMode, UNSMOOTHED_GLYPH};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingEmojiSystem {
            inner: NoopTextSystem,
            bounds_calls: AtomicUsize,
            raster_calls: AtomicUsize,
            side: i32,
        }

        impl CountingEmojiSystem {
            fn new(side: i32) -> Arc<Self> {
                Arc::new(Self {
                    inner: NoopTextSystem::new(),
                    bounds_calls: AtomicUsize::new(0),
                    raster_calls: AtomicUsize::new(0),
                    side,
                })
            }

            fn counts(&self) -> (usize, usize) {
                (
                    self.bounds_calls.load(Ordering::Relaxed),
                    self.raster_calls.load(Ordering::Relaxed),
                )
            }
        }

        impl PlatformTextSystem for CountingEmojiSystem {
            fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
                self.inner.add_fonts(fonts)
            }

            fn all_font_names(&self) -> Vec<String> {
                self.inner.all_font_names()
            }

            fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
                self.inner.font_id(descriptor)
            }

            fn font_metrics(&self, font_id: FontId) -> FontMetrics {
                self.inner.font_metrics(font_id)
            }

            fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Bounds<f32>> {
                self.inner.typographic_bounds(font_id, glyph_id)
            }

            fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Size<f32>> {
                self.inner.advance(font_id, glyph_id)
            }

            fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
                self.inner.glyph_for_char(font_id, ch)
            }

            fn glyph_raster_bounds(&self, _params: &RenderGlyphParams) -> gpui::Result<Bounds<DevicePixels>> {
                self.bounds_calls.fetch_add(1, Ordering::Relaxed);
                Ok(Bounds::new(
                    point(DevicePixels(1), DevicePixels(-self.side)),
                    size(DevicePixels(self.side), DevicePixels(self.side)),
                ))
            }

            fn rasterize_glyph(
                &self,
                params: &RenderGlyphParams,
                raster_bounds: Bounds<DevicePixels>,
            ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
                self.raster_calls.fetch_add(1, Ordering::Relaxed);
                let count = (raster_bounds.size.width.0 * raster_bounds.size.height.0) as usize;
                let tag = (params.glyph_id.0 & 0xff) as u8;
                let mut pixels = Vec::with_capacity(count * 4);
                for _ in 0..count {
                    pixels.extend_from_slice(&[200, 100, tag, 128]);
                }
                Ok((raster_bounds.size, pixels))
            }

            fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
                self.inner.layout_line(text, font_size, runs)
            }

            fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
                self.inner.recommended_rendering_mode(font_id, font_size)
            }
        }

        let params = |glyph: u32| RenderGlyphParams {
            font_id: FontId(1),
            glyph_id: GlyphId(glyph),
            font_size: px(19.),
            subpixel_variant: point(0, 0),
            scale_factor: 1.,
            is_emoji: true,
            subpixel_rendering: false,
            dilation: UNSMOOTHED_GLYPH,
        };

        std::thread::spawn(move || {
            reset();
            let first = CountingEmojiSystem::new(4);
            STATE.with_borrow_mut(|s| s.set_platform(first.clone()));
            let key = params(42);
            let a = emoji(&key).unwrap();
            let b = emoji(&key).unwrap();
            assert_eq!(a, b);
            assert_eq!(a.1[..4], [100, 50, 21, 128]);
            assert_eq!(first.counts(), (1, 1));

            let other = emoji(&params(43)).unwrap();
            assert_ne!(other.1, a.1);
            assert_eq!(first.counts(), (2, 2));

            STATE.with_borrow_mut(|s| s.set_platform(first.clone()));
            assert_eq!(emoji(&key).unwrap(), a);
            assert_eq!(first.counts(), (2, 2));

            STATE.with_borrow_mut(State::forget_measured);
            assert_eq!(emoji(&key).unwrap(), a);
            assert_eq!(first.counts(), (3, 3));

            reset();
            assert_eq!(emoji(&key).unwrap(), a);
            assert_eq!(first.counts(), (4, 4));

            let second = CountingEmojiSystem::new(4);
            STATE.with_borrow_mut(|s| s.set_platform(second.clone()));
            assert_eq!(emoji(&key).unwrap(), a);
            assert_eq!(second.counts(), (1, 1));

            for glyph in 100..400 {
                assert!(emoji(&params(glyph)).is_some());
            }
            let before_evicted = second.counts();
            assert!(emoji(&key).is_some());
            assert_eq!(second.counts(), (before_evicted.0 + 1, before_evicted.1 + 1));

            let medium = CountingEmojiSystem::new(200);
            STATE.with_borrow_mut(|s| s.set_platform(medium.clone()));
            assert!(emoji(&key).is_some());
            for glyph in 500..514 {
                assert!(emoji(&params(glyph)).is_some());
            }
            let before_byte_evicted = medium.counts();
            assert!(emoji(&key).is_some());
            assert_eq!(medium.counts(), (before_byte_evicted.0 + 1, before_byte_evicted.1 + 1));

            let huge = CountingEmojiSystem::new(300);
            STATE.with_borrow_mut(|s| s.set_platform(huge.clone()));
            assert!(emoji(&key).is_some());
            assert!(emoji(&key).is_some());
            assert_eq!(huge.counts(), (2, 2));
            reset();
        })
        .join()
        .unwrap();
    }
}

#[cfg(feature = "desktop")]
#[path = "../../../../rust/render/text_batch.rs"]
pub(super) mod batch;
