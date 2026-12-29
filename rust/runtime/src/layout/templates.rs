use super::box_model::{Insets, Size};
use super::page::{
    BINDING, CONTENT_INSETS, GLASS_WAVE, ID, LINEAR, LINE_WIDTH, STEPS, TEXT, VALUE,
    VERTICAL, affects_layout, hash_value, input, insets, label, steps, writes_text,
};
use super::style::{Input, LayoutStyle, flag};
use super::tree::{EMPTY_REVEAL, Kind, NIL, Tree};
use crate::display::{Effects, Ink, MotionLimits, Paint, Pose, Theme};
use crate::hashing::WordHasher;
use crate::model::{NodeId, PropertyValue, StringId, Value};
use crate::session::{EvaluatedProperty, Session};
use crate::values::Result;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

const CORNER_RADIUS: u16 = 19;
const IMAGE: u16 = 29;
const MARKDOWN: u16 = 67;
const MATCHED_GEOMETRY: u16 = 73;
const SVG: u16 = 112;
const SPANS: u16 = 125;
const IMAGE_FADE: u16 = 127;
const TEXT_MORPH: u16 = 149;
const POINTER_COLOR: u16 = 250;
const FLIPS: u16 = 258;
const DYN_PAINT: u8 = 1 << 0;
const DYN_POSE: u8 = 1 << 1;
const DYN_CONTENT: u8 = 1 << 2;
const DYN_EFFECTS: u8 = 1 << 3;
const DYN_OTHER: u8 = 1 << 4;
const DYN_FONT: u8 = 1 << 5;

const SEEN_TRANSITION: u8 = 1 << 0;
const SEEN_MATCHED: u8 = 1 << 1;
const SEEN_VALUE: u8 = 1 << 2;
const SEEN_NAME: u8 = 1 << 4;
const SEEN_TARGET: u8 = 1 << 5;
const SEEN_INSETS: u8 = 1 << 6;

const SLOT_EMPTY: u32 = 0;
const SLOT_FALLBACK: u32 = u32::MAX;
const DYN_EFFECTS_CAP: usize = 16;
const DYN_EFFECTS_MAX_KEY: usize = 2048;
const DYN_EFFECTS_KEY_BUDGET: usize = 32_768;

struct CachedEffects {
    hash: u64,
    key_start: u32,
    key_len: u16,
    effects: Option<Arc<Effects>>,
}

pub(super) struct FastDescribed {
    pub(super) transition: Option<StringId>,
    pub(super) matched_id: Option<StringId>,
    pub(super) effects: Option<Arc<Effects>>,
    pub(super) style_id: u32,
    pub(super) content: u64,
    pub(super) font: u64,
    pub(super) value: f64,
    pub(super) insets: [f64; 2],
    pub(super) paint: Paint,
    pub(super) pose: Pose,
    pub(super) pose_still: bool,
    pub(super) has_text_morph: bool,
    pub(super) has_watched_key: bool,
    pub(super) has_image_fade: bool,
    pub(super) has_hidden_words: bool,
    pub(super) dynamic_layer: bool,
    pub(super) name: u32,
    pub(super) target: u32,
}

struct NodeTemplate {
    prop_count: u16,
    kind: Kind,
    style_id: u32,
    paint: Paint,
    pose: Pose,
    pose_still: bool,
    has_text_morph: bool,
    has_watched_key: bool,
    has_image_fade: bool,
    has_hidden_words: bool,
    dynamic_layer: bool,
    content_hasher: WordHasher,
    content_hash: u64,
    font_hasher: WordHasher,
    font_hash: u64,
    transition: Option<StringId>,
    matched_id: Option<StringId>,
    name: u32,
    target: u32,
    value: f64,
    insets: [f64; 2],
    const_has_effects: bool,
    const_effects_cacheable: bool,
    const_effects_cached: bool,
    const_effects: Option<Arc<Effects>>,
    fx_dyn_start: u32,
    fx_dyn_len: u16,
    fx_dyn_cacheable: bool,
    fx_text_check: bool,
    dyn_effects_first: Option<CachedEffects>,
    dyn_effects: Vec<CachedEffects>,
    dyn_start: u32,
    dyn_len: u16,
    dyn_flags: u8,
}

pub(super) struct NodeTemplates {
    slots: Vec<u32>,
    templates: Vec<NodeTemplate>,
    dyn_indices: Vec<u16>,
    fx_dyn_indices: Vec<u16>,
    fx_keys: Vec<u8>,
    fx_scratch: Vec<u8>,
    doc_tag: (usize, usize, usize),
    limits: MotionLimits,
}

impl Default for NodeTemplates {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            templates: Vec::new(),
            dyn_indices: Vec::new(),
            fx_dyn_indices: Vec::new(),
            fx_keys: Vec::new(),
            fx_scratch: Vec::new(),
            doc_tag: (0, 0, 0),
            limits: MotionLimits::TRUSTED,
        }
    }
}

impl NodeTemplates {
    pub(super) fn sync_doc(&mut self, tree: &mut Tree, tag: (usize, usize, usize)) -> bool {
        if self.doc_tag != tag {
            self.clear(tree);
            self.doc_tag = tag;
            return true;
        }
        false
    }

    pub(super) fn sync_limits(&mut self, tree: &mut Tree, limits: MotionLimits) {
        if self.limits != limits {
            self.clear(tree);
            self.limits = limits;
        }
    }

    pub(super) fn clear(&mut self, tree: &mut Tree) {
        for template in self.templates.drain(..) {
            tree.release_style_id(template.style_id);
        }
        self.slots.clear();
        self.dyn_indices.clear();
        self.fx_dyn_indices.clear();
        self.fx_keys.clear();
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn describe_fast(
        &mut self,
        session: &Session<'_>,
        theme: &mut Theme,
        const_inks: &mut Vec<[Ink; 2]>,
        tree: &mut Tree,
        node_id: NodeId,
        kind: Kind,
        props: &[EvaluatedProperty],
        limits: &MotionLimits,
    ) -> Result<Option<FastDescribed>> {
        let index = node_id.0 as usize;
        let mut slot = self.slots.get(index).copied().unwrap_or(SLOT_EMPTY);
        if slot == SLOT_EMPTY {
            slot = self.ensure(session, theme, const_inks, tree, node_id, kind)?;
        }
        if slot == SLOT_EMPTY || slot == SLOT_FALLBACK {
            return Ok(None);
        }
        let template = &mut self.templates[(slot - 1) as usize];
        if template.kind != kind || template.prop_count as usize != props.len() {
            return Ok(None);
        }
        eval_template(
            session,
            theme,
            const_inks,
            template,
            &self.dyn_indices,
            &self.fx_dyn_indices,
            &mut self.fx_keys,
            &mut self.fx_scratch,
            props,
            limits,
        )
        .map(Some)
    }

    #[cold]
    fn ensure(
        &mut self,
        session: &Session<'_>,
        theme: &mut Theme,
        const_inks: &mut Vec<[Ink; 2]>,
        tree: &mut Tree,
        node_id: NodeId,
        kind: Kind,
    ) -> Result<u32> {
        let index = node_id.0 as usize;
        if index >= self.slots.len() {
            let count = session.document().tree.nodes.len();
            if index >= count {
                return Ok(SLOT_FALLBACK);
            }
            self.slots.resize(count, SLOT_EMPTY);
        }
        let fx_start = self.fx_dyn_indices.len();
        let built = build_template(
            session,
            theme,
            const_inks,
            tree,
            node_id,
            kind,
            &mut self.dyn_indices,
            &mut self.fx_dyn_indices,
        );
        let slot = match built {
            Ok(Some(built)) => {
                if self.templates.is_empty() && session.has_lazy_rows() {
                    self.templates.reserve(self.slots.len().div_ceil(2).min(64));
                }
                self.templates.push(built);
                self.templates.len() as u32
            }
            Ok(None) => {
                self.fx_dyn_indices.truncate(fx_start);
                SLOT_FALLBACK
            }
            Err(err) => {
                self.fx_dyn_indices.truncate(fx_start);
                return Err(err);
            }
        };
        self.slots[index] = slot;
        Ok(slot)
    }
}

fn is_font_key(key: u16) -> bool {
    matches!(key, 24..=26 | 53 | 107 | 108 | 172 | 256)
}

fn touches_style(kind: Kind, key: u16) -> bool {
    LayoutStyle::handles(key)
        || (key == 227 && matches!(kind, Kind::SearchField | Kind::TokenField))
        || (key == STEPS && matches!(kind, Kind::Segments | Kind::StepSlider))
        || (key == SVG && kind == Kind::Svg)
        || (key == GLASS_WAVE && kind == Kind::GlassWave)
}

fn paint_bit(key: u16) -> u16 {
    match key {
        17 => 1 << 0,
        18 => 1 << 1,
        19 => 1 << 2,
        20 => 1 << 3,
        21 => 1 << 4,
        22 => 1 << 5,
        28 => 1 << 6,
        42 => 1 << 7,
        50 => 1 << 8,
        109 => 1 << 9,
        112 => 1 << 10,
        174 => 1 << 11,
        182 => 1 << 12,
        201 => 1 << 13,
        237 => 1 << 14,
        _ => 0,
    }
}

fn pose_bit(key: u16) -> u8 {
    match key {
        44 => 1 << 0,
        45 => 1 << 1,
        46 => 1 << 2,
        47 => 1 << 3,
        146 => 1 << 4,
        147 => 1 << 5,
        258 => 1 << 6,
        _ => 0,
    }
}

fn build_template(
    session: &Session<'_>,
    theme: &mut Theme,
    const_inks: &mut Vec<[Ink; 2]>,
    tree: &mut Tree,
    node_id: NodeId,
    kind: Kind,
    dyn_indices: &mut Vec<u16>,
    fx_dyn_indices: &mut Vec<u16>,
) -> Result<Option<NodeTemplate>> {
    if matches!(kind, Kind::Chart | Kind::ChartLegend | Kind::GlassWave) {
        return Ok(None);
    }
    let doc = session.document();
    let Some(doc_node) = doc.tree.node(node_id) else {
        return Ok(None);
    };
    let Some(doc_props) = doc_node.properties.slice(&doc.tree.properties) else {
        return Ok(None);
    };
    if doc_props.len() > u16::MAX as usize {
        return Ok(None);
    }
    let values = session.values();
    let mut paint = Paint::default();
    let mut pose = Pose::default();
    let mut style = LayoutStyle::default();
    let mut style_touched = false;
    let mut content_hasher = WordHasher::default();
    let mut font_hasher = WordHasher::default();
    let mut transition = None;
    let mut matched_id = None;
    let mut value = 0.0;
    let mut edges = [0.0; 2];
    let (mut name, mut target) = (NIL, EMPTY_REVEAL);
    let mut const_has_effects = matches!(
        kind,
        Kind::PieChart
            | Kind::Slider
            | Kind::Progress
            | Kind::Toggle
            | Kind::InfiniteProgress
            | Kind::RadialProgress
            | Kind::ColorPicker
            | Kind::FireTimer
            | Kind::VoiceBlob
            | Kind::Segments
            | Kind::CodeField
    );
    let special_effects_kind = const_has_effects;
    let (mut is_vertical, mut is_line, mut has_width) = (false, false, false);
    let mut has_text_morph = false;
    let mut has_watched_key = false;
    let mut has_image_fade = false;
    let mut has_hidden_words = false;
    let mut effects_dynamic = false;
    let mut fx_text_check = false;
    let mut has_any_dynamic = false;
    let mut dynamic_layer = false;
    let mut dyn_flags = 0u8;
    let mut seen_other = 0u8;
    let mut seen_paint = 0u16;
    let mut seen_pose = 0u8;
    let dyn_start = dyn_indices.len();
    let fx_dyn_start = fx_dyn_indices.len();
    let mut node_has_corners = false;
    let mut node_uses_id = false;
    let mut node_uses_image = false;
    let mut node_uses_value = false;
    let mut node_text_keyframes = false;
    for prop in doc_props {
        if matches!(prop.value, PropertyValue::Action(_)) {
            continue;
        }
        match prop.key {
            109 => node_has_corners = true,
            82 => {
                node_uses_id = true;
                if kind == Kind::Particles {
                    node_uses_image = true;
                }
            }
            153 | 219 => node_uses_id = true,
            140 if kind == Kind::Image => node_uses_value = true,
            72 if kind == Kind::Text => node_text_keyframes = true,
            _ => {}
        }
    }

    for (idx, prop) in doc_props.iter().enumerate() {
        dynamic_layer |= prop.key == 199
            || (matches!(prop.key, 17 | 21..=23 | 44..=47 | 174)
                && matches!(prop.value, PropertyValue::Expression(_)));
        match prop.value {
            PropertyValue::Action(_) => continue,
            PropertyValue::Constant(raw) => {
                if prop.key == POINTER_COLOR {
                    dyn_indices.truncate(dyn_start);
                    return Ok(None);
                }
                if prop.key == TEXT_MORPH {
                    has_watched_key = true;
                    if kind == Kind::Text {
                        has_text_morph = true;
                    }
                }
                if kind == Kind::Text && matches!(prop.key, SPANS | MARKDOWN) {
                    has_hidden_words = true;
                }
                if kind == Kind::Image && prop.key == IMAGE_FADE {
                    has_image_fade = true;
                }
                if Paint::has_color(prop.key) {
                    if seen_paint & paint_bit(prop.key) != 0 {
                        dyn_indices.truncate(dyn_start);
                        return Ok(None);
                    }
                    paint.apply_color(theme, const_inks, values, prop.key, raw)?;
                    continue;
                }
                if is_font_key(prop.key) {
                    prop.key.hash(&mut font_hasher);
                    hash_value(values, raw, &mut font_hasher, 0)?;
                }
                let v = input(values, raw)?;
                const_has_effects |= Effects::triggers(kind, prop.key, raw, v);
                is_vertical |= prop.key == VERTICAL && v.truthy();
                has_width |= prop.key == LINE_WIDTH && v.double().is_some();
                is_line |= prop.key == LINEAR && v != Input::Null;
                if Pose::has(prop.key) {
                    if seen_pose & pose_bit(prop.key) != 0 {
                        dyn_indices.truncate(dyn_start);
                        return Ok(None);
                    }
                    pose.apply(prop.key, v);
                } else if Paint::has(prop.key) {
                    if seen_paint & paint_bit(prop.key) != 0 {
                        dyn_indices.truncate(dyn_start);
                        return Ok(None);
                    }
                    paint.apply(prop.key, v);
                }
                match prop.key {
                    227 if matches!(kind, Kind::SearchField | Kind::TokenField) => {
                        style.set_flag(flag::BARE_SEARCH, v.truthy());
                        style_touched = true;
                    }
                    51 => {
                        if seen_other & SEEN_TRANSITION != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        transition = if let Value::String(id) = raw { Some(id) } else { None };
                    }
                    73 => {
                        if seen_other & SEEN_MATCHED != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        matched_id = if let Value::String(id) = raw { Some(id) } else { None };
                    }
                    VALUE => {
                        if seen_other & SEEN_VALUE != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        value = v.double().unwrap_or(0.0);
                    }
                    BINDING => {
                        if seen_other & SEEN_VALUE != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        value = v.double().unwrap_or(0.0);
                        if writes_text(kind) {
                            values.text(raw)?.hash(&mut content_hasher);
                        }
                    }
                    ID => {
                        if seen_other & SEEN_NAME != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        name = label(&values.text(raw)?).unwrap_or(NIL);
                    }
                    TEXT if kind == Kind::HScroll => {
                        if seen_other & SEEN_TARGET != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        target = label(&values.text(raw)?).unwrap_or(EMPTY_REVEAL);
                        target.hash(&mut content_hasher);
                    }
                    CONTENT_INSETS => {
                        if seen_other & SEEN_INSETS != 0 {
                            dyn_indices.truncate(dyn_start);
                            return Ok(None);
                        }
                        edges = insets(values, raw)?;
                    }
                    38..=40 | 290 => {}
                    STEPS if matches!(kind, Kind::Segments | Kind::StepSlider) => {
                        let (count, titled) = steps(values, raw)?;
                        style.leaf.width = count as f64;
                        style.set_flag(flag::TITLED, titled);
                        style_touched = true;
                        if kind == Kind::Segments {
                            prop.key.hash(&mut content_hasher);
                            hash_value(values, raw, &mut content_hasher, 0)?;
                        }
                    }
                    _ if style.apply(prop.key, v) => style_touched = true,
                    _ if !affects_layout(prop.key) => {}
                    _ => {
                        prop.key.hash(&mut content_hasher);
                        hash_value(values, raw, &mut content_hasher, 0)?;
                    }
                }
            }
            PropertyValue::Expression(_) | PropertyValue::Binding(_) => {
                if prop.key == POINTER_COLOR {
                    dyn_indices.truncate(dyn_start);
                    return Ok(None);
                }
                has_any_dynamic = true;
                if prop.key == TEXT_MORPH {
                    has_watched_key = true;
                    if kind == Kind::Text {
                        has_text_morph = true;
                    }
                }
                if kind == Kind::Text && matches!(prop.key, SPANS | MARKDOWN) {
                    has_hidden_words = true;
                }
                if kind == Kind::Image && prop.key == IMAGE_FADE {
                    has_image_fade = true;
                }
                if prop.key == MATCHED_GEOMETRY {
                    const_has_effects = true;
                } else if Effects::has(prop.key)
                    || (prop.key == CORNER_RADIUS && node_has_corners)
                    || (prop.key == ID && node_uses_id)
                    || (prop.key == IMAGE && node_uses_image)
                    || (prop.key == VALUE && node_uses_value)
                {
                    effects_dynamic = true;
                    if !special_effects_kind {
                        fx_dyn_indices.push(idx as u16);
                    }
                }
                if node_text_keyframes && matches!(prop.key, 0 | 37 | 67 | 125 | 244) {
                    fx_text_check = true;
                }
                if touches_style(kind, prop.key) {
                    dyn_indices.truncate(dyn_start);
                    return Ok(None);
                }
                if prop.key == FLIPS && matches!(kind, Kind::Toggle | Kind::StepSlider | Kind::Slider) {
                    dyn_indices.truncate(dyn_start);
                    return Ok(None);
                }
                if kind == Kind::Slider && matches!(prop.key, VERTICAL | LINE_WIDTH | LINEAR) {
                    dyn_indices.truncate(dyn_start);
                    return Ok(None);
                }
                let mut prop_flags = 0u8;
                if Paint::has_color(prop.key) {
                    prop_flags |= DYN_PAINT;
                    seen_paint |= paint_bit(prop.key);
                } else {
                    if is_font_key(prop.key) {
                        prop_flags |= DYN_FONT;
                    }
                    if Effects::has(prop.key) {
                        prop_flags |= DYN_EFFECTS;
                    }
                    if Pose::has(prop.key) {
                        prop_flags |= DYN_POSE;
                        seen_pose |= pose_bit(prop.key);
                    } else if Paint::has(prop.key) {
                        prop_flags |= DYN_PAINT;
                        seen_paint |= paint_bit(prop.key);
                    }
                    match prop.key {
                        51 => {
                            prop_flags |= DYN_OTHER;
                            seen_other |= SEEN_TRANSITION;
                        }
                        73 => {
                            prop_flags |= DYN_OTHER;
                            seen_other |= SEEN_MATCHED;
                        }
                        VALUE => {
                            prop_flags |= DYN_OTHER;
                            seen_other |= SEEN_VALUE;
                        }
                        BINDING => {
                            prop_flags |= DYN_OTHER;
                            seen_other |= SEEN_VALUE;
                            if writes_text(kind) {
                                prop_flags |= DYN_CONTENT;
                            }
                        }
                        ID => {
                            prop_flags |= DYN_OTHER;
                            seen_other |= SEEN_NAME;
                        }
                        TEXT if kind == Kind::HScroll => {
                            prop_flags |= DYN_OTHER | DYN_CONTENT;
                            seen_other |= SEEN_TARGET;
                        }
                        CONTENT_INSETS => {
                            prop_flags |= DYN_OTHER;
                            seen_other |= SEEN_INSETS;
                        }
                        38..=40 | 290 => {}
                        _ if !affects_layout(prop.key) => {}
                        _ => {
                            prop_flags |= DYN_CONTENT;
                        }
                    }
                }
                if prop_flags != 0 {
                    dyn_flags |= prop_flags;
                    dyn_indices.push(idx as u16);
                }
            }
        }
    }

    pose.flips |=
        matches!(kind, Kind::Toggle | Kind::StepSlider) || kind == Kind::Slider && !is_vertical;
    paint.insets = match kind {
        Kind::Image => style.padding != Insets::default(),
        Kind::Divider
        | Kind::Spinner
        | Kind::Svg
        | Kind::Media
        | Kind::Segments
        | Kind::Toggle
        | Kind::Progress
        | Kind::ColorPicker => true,
        Kind::Slider => !is_vertical && !(has_width && is_line),
        _ => false,
    };
    if kind == Kind::Svg {
        let picture = doc.vectors().get(paint.vector as usize);
        style.leaf = picture.map_or_else(Size::default, |p| Size {
            width: p.width as f64,
            height: p.height as f64,
        });
        style_touched = true;
    }
    let style_id = if style_touched {
        tree.intern_derived_style(style.derived())
    } else {
        tree.intern_default_style()
    };
    let pose_still = pose.is_still();
    let content_hash = content_hasher.finish();
    let font_hash = font_hasher.finish();
    let dyn_len = (dyn_indices.len() - dyn_start) as u16;
    let fx_dyn_len = (fx_dyn_indices.len() - fx_dyn_start) as u16;
    let const_effects_cacheable = const_has_effects
        && !effects_dynamic
        && !fx_text_check
        && !(special_effects_kind && has_any_dynamic);
    let fx_dyn_cacheable =
        !special_effects_kind && !const_effects_cacheable && (fx_dyn_len > 0 || fx_text_check);
    Ok(Some(NodeTemplate {
        prop_count: doc_props.len() as u16,
        kind,
        style_id,
        paint,
        pose,
        pose_still,
        has_text_morph,
        has_watched_key,
        has_image_fade,
        has_hidden_words,
        dynamic_layer,
        content_hasher,
        content_hash,
        font_hasher,
        font_hash,
        transition,
        matched_id,
        name,
        target,
        value,
        insets: edges,
        const_has_effects,
        const_effects_cacheable,
        const_effects_cached: false,
        const_effects: None,
        fx_dyn_start: fx_dyn_start as u32,
        fx_dyn_len,
        fx_dyn_cacheable,
        fx_text_check,
        dyn_effects_first: None,
        dyn_effects: Vec::new(),
        dyn_start: dyn_start as u32,
        dyn_len,
        dyn_flags,
    }))
}

fn push_fx_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> bool {
    if out.len().saturating_add(bytes.len()) > DYN_EFFECTS_MAX_KEY {
        return false;
    }
    out.extend_from_slice(bytes);
    true
}

fn encode_fx_value(
    values: crate::values::Values<'_>,
    value: Value,
    out: &mut Vec<u8>,
    depth: usize,
) -> Result<bool> {
    if depth > 32 {
        return Ok(false);
    }
    match value {
        Value::Null => Ok(push_fx_bytes(out, &[0])),
        Value::Bool(false) => Ok(push_fx_bytes(out, &[1])),
        Value::Bool(true) => Ok(push_fx_bytes(out, &[2])),
        Value::Int(n) => Ok(push_fx_bytes(out, &[3]) && push_fx_bytes(out, &n.to_le_bytes())),
        Value::Double(d) => {
            Ok(push_fx_bytes(out, &[4]) && push_fx_bytes(out, &d.to_bits().to_le_bytes()))
        }
        Value::String(id) => {
            let s = values.key(id)?;
            let bytes = s.as_bytes();
            let Ok(len) = u32::try_from(bytes.len()) else {
                return Ok(false);
            };
            Ok(push_fx_bytes(out, &[5])
                && push_fx_bytes(out, &len.to_le_bytes())
                && push_fx_bytes(out, bytes))
        }
        Value::List(range) => {
            if !push_fx_bytes(out, &[6]) || !push_fx_bytes(out, &range.count.to_le_bytes()) {
                return Ok(false);
            }
            for &item in values.list(range)? {
                if !encode_fx_value(values, item, out, depth + 1)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::Record(id) => {
            let (keys, items) = values.record(id)?;
            let Ok(count) = u32::try_from(keys.len()) else {
                return Ok(false);
            };
            if !push_fx_bytes(out, &[7]) || !push_fx_bytes(out, &count.to_le_bytes()) {
                return Ok(false);
            }
            for (&k, &item) in keys.iter().zip(items) {
                let name = values.key(k)?;
                let bytes = name.as_bytes();
                let Ok(len) = u32::try_from(bytes.len()) else {
                    return Ok(false);
                };
                if !push_fx_bytes(out, &len.to_le_bytes())
                    || !push_fx_bytes(out, bytes)
                    || !encode_fx_value(values, item, out, depth + 1)?
                {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::Spans(_) => Ok(false),
    }
}

fn props_have_text(values: crate::values::Values<'_>, props: &[EvaluatedProperty]) -> bool {
    const TEXTS: [u16; 4] = [0, 37, 67, 244];
    props.iter().filter(|p| p.action.is_none()).any(|p| match p.value {
        Value::Null => false,
        Value::String(id) if TEXTS.contains(&p.key) => {
            values.string(id).is_ok_and(|text| !text.is_empty())
        }
        _ => TEXTS.contains(&p.key) || p.key == 125,
    })
}

fn reuse_idle_effects(
    t: &mut NodeTemplate,
    fx_keys: &mut [u8],
    needle: &[u8],
    hash: u64,
    next: Effects,
) -> Arc<Effects> {
    for entry in t
        .dyn_effects
        .iter_mut()
        .rev()
        .chain(&mut t.dyn_effects_first)
    {
        if usize::from(entry.key_len) == needle.len()
            && let Some(own) = entry.effects.as_mut()
            && Arc::strong_count(own) == 1
            && let Some(slot) = Arc::get_mut(own)
        {
            *slot = next;
            let start = entry.key_start as usize;
            fx_keys[start..start + needle.len()].copy_from_slice(needle);
            entry.hash = hash;
            return Arc::clone(own);
        }
    }
    Arc::new(next)
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn read_template_effects(
    t: &mut NodeTemplate,
    has_effects: bool,
    values: crate::values::Values<'_>,
    theme: &mut Theme,
    fx_dyn_indices: &[u16],
    fx_keys: &mut Vec<u8>,
    fx_scratch: &mut Vec<u8>,
    props: &[EvaluatedProperty],
    limits: &MotionLimits,
) -> Result<Option<Arc<Effects>>> {
    if t.const_effects_cacheable {
        if !t.const_effects_cached {
            t.const_effects = Effects::read(values, theme, t.kind, props, limits)?.map(Arc::new);
            t.const_effects_cached = true;
        }
        return Ok(t.const_effects.clone());
    }
    if !has_effects {
        return Ok(None);
    }
    if t.fx_dyn_cacheable {
        fx_scratch.clear();
        let mut ok = true;
        if t.fx_text_check {
            ok = push_fx_bytes(fx_scratch, &[u8::from(props_have_text(values, props))]);
        }
        if ok {
            let start = t.fx_dyn_start as usize;
            for &idx in &fx_dyn_indices[start..start + t.fx_dyn_len as usize] {
                let prop = &props[idx as usize];
                if !push_fx_bytes(fx_scratch, &prop.key.to_le_bytes())
                    || !encode_fx_value(values, prop.value, fx_scratch, 0)?
                {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let mut hasher = WordHasher::default();
            fx_scratch.as_slice().hash(&mut hasher);
            let hash = hasher.finish();
            let needle = fx_scratch.as_slice();
            if let Some(first) = &t.dyn_effects_first {
                let s = first.key_start as usize;
                let e = s + usize::from(first.key_len);
                if first.hash == hash && &fx_keys[s..e] == needle {
                    return Ok(first.effects.clone());
                }
            }
            for entry in &t.dyn_effects {
                let s = entry.key_start as usize;
                let e = s + usize::from(entry.key_len);
                if entry.hash == hash && &fx_keys[s..e] == needle {
                    return Ok(entry.effects.clone());
                }
            }
            let effects = Effects::read(values, theme, t.kind, props, limits)?;
            let can_store = (t.dyn_effects_first.is_none()
                || t.dyn_effects.len() < DYN_EFFECTS_CAP - 1)
                && fx_keys.len().saturating_add(needle.len()) <= DYN_EFFECTS_KEY_BUDGET;
            if !can_store {
                return Ok(effects.map(|next| reuse_idle_effects(t, fx_keys, needle, hash, next)));
            }
            let effects = effects.map(Arc::new);
            if let (Ok(key_start), Ok(key_len)) =
                (u32::try_from(fx_keys.len()), u16::try_from(needle.len()))
            {
                fx_keys.extend_from_slice(needle);
                let entry = CachedEffects {
                    hash,
                    key_start,
                    key_len,
                    effects: effects.clone(),
                };
                if t.dyn_effects_first.is_none() {
                    t.dyn_effects_first = Some(entry);
                } else {
                    t.dyn_effects.push(entry);
                }
            }
            return Ok(effects);
        }
    }
    Ok(Effects::read(values, theme, t.kind, props, limits)?.map(Arc::new))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn eval_template(
    session: &Session<'_>,
    theme: &mut Theme,
    const_inks: &mut Vec<[Ink; 2]>,
    t: &mut NodeTemplate,
    dyn_indices: &[u16],
    fx_dyn_indices: &[u16],
    fx_keys: &mut Vec<u8>,
    fx_scratch: &mut Vec<u8>,
    props: &[EvaluatedProperty],
    limits: &MotionLimits,
) -> Result<FastDescribed> {
    let values = session.values();
    if t.dyn_len == 0 {
        let effects = read_template_effects(
            t,
            t.const_has_effects,
            values,
            theme,
            fx_dyn_indices,
            fx_keys,
            fx_scratch,
            props,
            limits,
        )?;
        let mut paint = t.paint;
        paint.apply_effects(effects.as_deref());
        return Ok(FastDescribed {
            transition: t.transition,
            matched_id: t.matched_id,
            effects,
            style_id: t.style_id,
            content: t.content_hash,
            font: t.font_hash,
            value: t.value,
            insets: t.insets,
            paint,
            pose: t.pose,
            pose_still: t.pose_still,
            has_text_morph: t.has_text_morph,
            has_watched_key: t.has_watched_key,
            has_image_fade: t.has_image_fade,
            has_hidden_words: t.has_hidden_words,
            dynamic_layer: t.dynamic_layer,
            name: t.name,
            target: t.target,
        });
    }

    let start = t.dyn_start as usize;
    let slice = &dyn_indices[start..start + t.dyn_len as usize];

    if t.dyn_flags == DYN_CONTENT {
        let mut hasher = t.content_hasher;
        for &idx in slice {
            let prop = &props[idx as usize];
            prop.key.hash(&mut hasher);
            hash_value(values, prop.value, &mut hasher, 0)?;
        }
        let effects = read_template_effects(
            t,
            t.const_has_effects,
            values,
            theme,
            fx_dyn_indices,
            fx_keys,
            fx_scratch,
            props,
            limits,
        )?;
        let mut paint = t.paint;
        paint.apply_effects(effects.as_deref());
        return Ok(FastDescribed {
            transition: t.transition,
            matched_id: t.matched_id,
            effects,
            style_id: t.style_id,
            content: hasher.finish(),
            font: t.font_hash,
            value: t.value,
            insets: t.insets,
            paint,
            pose: t.pose,
            pose_still: t.pose_still,
            has_text_morph: t.has_text_morph,
            has_watched_key: t.has_watched_key,
            has_image_fade: t.has_image_fade,
            has_hidden_words: t.has_hidden_words,
            dynamic_layer: t.dynamic_layer,
            name: t.name,
            target: t.target,
        });
    }

    let mut paint = t.paint;
    let mut pose = t.pose;
    let mut hasher = t.content_hasher;
    let mut font_hasher = t.font_hasher;
    let mut transition = t.transition;
    let mut matched_id = t.matched_id;
    let mut value = t.value;
    let mut edges = t.insets;
    let mut name = t.name;
    let mut target = t.target;
    let mut has_effects = t.const_has_effects;
    let check_paint = t.dyn_flags & DYN_PAINT != 0;
    let check_pose = t.dyn_flags & DYN_POSE != 0;
    let check_effects = t.dyn_flags & DYN_EFFECTS != 0;
    let check_other = t.dyn_flags & DYN_OTHER != 0;
    let check_content = t.dyn_flags & DYN_CONTENT != 0;
    let check_font = t.dyn_flags & DYN_FONT != 0;

    for &idx in slice {
        let prop = &props[idx as usize];
        if check_paint && paint.apply_color(theme, const_inks, values, prop.key, prop.value)? {
            continue;
        }
        if check_font && is_font_key(prop.key) {
            prop.key.hash(&mut font_hasher);
            hash_value(values, prop.value, &mut font_hasher, 0)?;
        }
        let v = input(values, prop.value)?;
        if check_effects {
            has_effects |= Effects::triggers(t.kind, prop.key, prop.value, v);
        }
        if check_pose && Pose::has(prop.key) {
            pose.apply(prop.key, v);
        } else if check_paint {
            paint.apply(prop.key, v);
        }
        if check_other {
            match prop.key {
                51 => {
                    transition = if let Value::String(id) = prop.value {
                        Some(id)
                    } else {
                        None
                    };
                    continue;
                }
                73 => {
                    matched_id = if let Value::String(id) = prop.value {
                        Some(id)
                    } else {
                        None
                    };
                    continue;
                }
                VALUE => {
                    value = v.double().unwrap_or(0.0);
                    continue;
                }
                BINDING => {
                    value = v.double().unwrap_or(0.0);
                    if writes_text(t.kind) {
                        values.text(prop.value)?.hash(&mut hasher);
                    }
                    continue;
                }
                ID => {
                    name = label(&values.text(prop.value)?).unwrap_or(NIL);
                    continue;
                }
                TEXT if t.kind == Kind::HScroll => {
                    target = label(&values.text(prop.value)?).unwrap_or(EMPTY_REVEAL);
                    target.hash(&mut hasher);
                    continue;
                }
                CONTENT_INSETS => {
                    edges = insets(values, prop.value)?;
                    continue;
                }
                _ => {}
            }
        }
        if check_content && affects_layout(prop.key) {
            prop.key.hash(&mut hasher);
            hash_value(values, prop.value, &mut hasher, 0)?;
        }
    }

    let effects = read_template_effects(
        t,
        has_effects,
        values,
        theme,
        fx_dyn_indices,
        fx_keys,
        fx_scratch,
        props,
        limits,
    )?;
    paint.apply_effects(effects.as_deref());
    let pose_still = if check_pose { pose.is_still() } else { t.pose_still };
    let content = if check_content { hasher.finish() } else { t.content_hash };
    let font = if check_font { font_hasher.finish() } else { t.font_hash };
    Ok(FastDescribed {
        transition,
        matched_id,
        effects,
        style_id: t.style_id,
        content,
        font,
        value,
        insets: edges,
        paint,
        pose,
        pose_still,
        has_text_morph: t.has_text_morph,
        has_watched_key: t.has_watched_key,
        has_image_fade: t.has_image_fade,
        has_hidden_words: t.has_hidden_words,
        dynamic_layer: t.dynamic_layer,
        name,
        target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_hex(hex: &str) -> Vec<u8> {
        hex.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn layout_style_handles_matches_apply_for_all_keys() {
        for key in 0..512u16 {
            let mut style = LayoutStyle::default();
            assert_eq!(
                LayoutStyle::handles(key),
                style.apply(key, Input::Null),
                "mismatch for key {key}"
            );
        }
    }

    #[test]
    fn paint_and_pose_bitmasks_cover_every_handled_key_uniquely() {
        let mut seen_paint = 0u16;
        let mut seen_pose = 0u8;
        for key in 0..512u16 {
            let pb = paint_bit(key);
            assert_eq!(
                pb != 0,
                Paint::has_color(key) || Paint::has(key),
                "paint mismatch for key {key}"
            );
            if pb != 0 {
                assert_eq!(pb.count_ones(), 1);
                assert_eq!(seen_paint & pb, 0, "duplicate paint bit for key {key}");
                seen_paint |= pb;
            }
            let ob = pose_bit(key);
            assert_eq!(ob != 0, Pose::has(key), "pose mismatch for key {key}");
            if ob != 0 {
                assert_eq!(ob.count_ones(), 1);
                assert_eq!(seen_pose & ob, 0, "duplicate pose bit for key {key}");
                seen_pose |= ob;
            }
        }
    }

    #[test]
    fn a_computed_flip_never_takes_the_own_flip_of_a_control() {
        use crate::binary::DecodeProfile;
        use crate::document::decode;
        use crate::layout::page::describe;
        use crate::model::{Node, NodeTable, Property, SlotId, TableRange, Trust};

        let data = parse_hex(include_str!("../../tests/fixtures/nested-lists.txt").trim_end());
        let mut flipped = Vec::new();
        for kind in (0..=u8::MAX).filter_map(Kind::from_code) {
            let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
            (doc.handlers, doc.sources, doc.root) = (Vec::new(), Vec::new(), NodeId(0));
            doc.tree = NodeTable {
                nodes: vec![Node {
                    kind: kind as u8,
                    locals: 0,
                    properties: TableRange { start: 0, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                }],
                children: Vec::new(),
                properties: vec![Property { key: FLIPS, value: PropertyValue::Binding(SlotId(0)) }],
            };
            let Ok(session) = Session::open(doc, Trust::App) else { continue };
            let mut props = session.instances()[0].properties.slice(session.properties()).unwrap().to_vec();
            assert_eq!((props.len(), props[0].key), (1, FLIPS));
            props[0].value = Value::Bool(false);
            let (mut theme, mut inks) = (Theme::standard(false), Vec::new());
            let limits = &MotionLimits::TRUSTED;
            let slow = describe(0, &session, &mut theme, &mut inks, kind, &props, limits).unwrap();
            let (mut tree, mut templates) = (Tree::default(), NodeTemplates::default());
            let fast = templates
                .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), kind, &props, limits)
                .unwrap();
            assert!(fast.is_none_or(|fast| fast.pose == slow.pose), "{kind:?}");
            if slow.pose.flips {
                flipped.push(kind);
            }
        }
        for kind in [Kind::Toggle, Kind::StepSlider, Kind::Slider] {
            assert!(flipped.contains(&kind), "{kind:?}");
        }
    }

    #[test]
    fn template_fast_path_matches_describe_across_fixtures_and_themes() {
        use crate::binary::DecodeProfile;
        use crate::document::decode;
        use crate::layout::page::describe;
        use crate::model::Trust;

        let scroll_pages = include_str!("../../tests/fixtures/scroll-requests.txt");
        let nested = include_str!("../../tests/fixtures/nested-lists.txt");
        let fixtures: Vec<Vec<u8>> = scroll_pages
            .lines()
            .filter_map(|line| line.strip_prefix("page ").filter(|h| h.starts_with("4c4f")))
            .chain([nested.trim_end()])
            .map(parse_hex)
            .collect();

        let mut fast_hits = 0usize;
        for (page_index, data) in fixtures.iter().enumerate() {
            let doc = decode(data, DecodeProfile::Bundled).unwrap();
            let session = Session::open(doc, Trust::App).unwrap();
            let mut tree = Tree::default();
            let mut templates = NodeTemplates::default();
            let doc_ref = session.document();
            templates.sync_doc(
                &mut tree,
                (
                    doc_ref.tree.nodes.len(),
                    doc_ref.tree.properties.len(),
                    doc_ref.vectors().len(),
                ),
            );
            for dark in [false, true] {
                let mut theme_fast = Theme::standard(dark);
                let mut theme_slow = Theme::standard(dark);
                let mut inks_fast = Vec::new();
                let mut inks_slow = Vec::new();
                templates.clear(&mut tree);
                for (inst_index, inst) in session.instances().iter().enumerate() {
                    let kind = Kind::from_code(inst.kind).unwrap_or(Kind::Group);
                    let props = inst.properties.slice(session.properties()).unwrap();
                    let Some(fast) = templates
                        .describe_fast(
                            &session,
                            &mut theme_fast,
                            &mut inks_fast,
                            &mut tree,
                            inst.node,
                            kind,
                            props,
                            &MotionLimits::TRUSTED,
                        )
                        .unwrap()
                    else {
                        continue;
                    };
                    fast_hits += 1;
                    let slow = describe(
                        inst_index,
                        &session,
                        &mut theme_slow,
                        &mut inks_slow,
                        kind,
                        props,
                        &MotionLimits::TRUSTED,
                    )
                    .unwrap();
                    let expected_style = if slow.style_touched {
                        slow.style.derived()
                    } else {
                        LayoutStyle::default().derived()
                    };
                    assert_eq!(
                        *tree.style_by_id(fast.style_id),
                        expected_style,
                        "style mismatch page={page_index} dark={dark} inst={inst_index}"
                    );
                    assert_eq!(fast.paint, slow.paint);
                    assert_eq!(fast.pose, slow.pose);
                    assert_eq!(fast.pose_still, slow.pose.is_still());
                    assert_eq!(fast.effects.as_deref(), slow.effects.as_ref());
                    assert_eq!(fast.transition, slow.transition);
                    assert_eq!(fast.matched_id, slow.matched_id);
                    assert_eq!(fast.name, slow.name);
                    assert_eq!(fast.target, slow.target);
                    assert_eq!(fast.value.to_bits(), slow.value.to_bits());
                    assert_eq!(
                        fast.insets.map(f64::to_bits),
                        slow.insets.map(f64::to_bits)
                    );
                }
            }
            templates.clear(&mut tree);
        }
        assert!(fast_hits > 0);
    }

    #[test]
    fn static_effects_cache_shares_arc_and_invalidates_on_limits_change() {
        use crate::binary::DecodeProfile;
        use crate::document::decode;
        use crate::model::{Node, NodeTable, Property, TableRange, Trust};

        let data = parse_hex(include_str!("../../tests/fixtures/nested-lists.txt").trim_end());
        let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
        (doc.handlers, doc.sources, doc.root) = (Vec::new(), Vec::new(), NodeId(0));
        doc.tree = NodeTable {
            nodes: vec![
                Node {
                    kind: Kind::Rect as u8,
                    locals: 0,
                    properties: TableRange { start: 0, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                },
                Node {
                    kind: Kind::Image as u8,
                    locals: 0,
                    properties: TableRange { start: 1, count: 2 },
                    children: TableRange { start: 0, count: 0 },
                },
            ],
            children: Vec::new(),
            properties: vec![
                Property { key: 77, value: PropertyValue::Constant(Value::Double(200.0)) },
                Property { key: IMAGE_FADE, value: PropertyValue::Constant(Value::Double(0.2)) },
                Property { key: TEXT_MORPH, value: PropertyValue::Constant(Value::Bool(true)) },
            ],
        };
        let session = Session::open(doc, Trust::App).unwrap();
        let props0 = session.instances()[0].properties.slice(session.properties()).unwrap();
        let (mut theme, mut inks) = (Theme::standard(false), Vec::new());
        let (mut tree, mut templates) = (Tree::default(), NodeTemplates::default());

        let first = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), Kind::Rect, props0, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        let second = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), Kind::Rect, props0, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        let fx1 = first.effects.as_ref().unwrap();
        let fx2 = second.effects.as_ref().unwrap();
        assert!(Arc::ptr_eq(fx1, fx2));
        assert_eq!(fx1.blur, 200.0);
        assert!(!first.has_watched_key);
        assert!(!first.has_image_fade);

        templates.sync_limits(&mut tree, MotionLimits::UNTRUSTED);
        let clamped = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), Kind::Rect, props0, &MotionLimits::UNTRUSTED)
            .unwrap()
            .unwrap();
        let fx3 = clamped.effects.as_ref().unwrap();
        assert!(!Arc::ptr_eq(fx1, fx3));
        assert_eq!(fx3.blur, MotionLimits::UNTRUSTED.blur);

        let props1 = [
            EvaluatedProperty { key: IMAGE_FADE, value: Value::Double(0.2), action: None, binding: None },
            EvaluatedProperty { key: TEXT_MORPH, value: Value::Bool(true), action: None, binding: None },
        ];
        let img = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(1), Kind::Image, &props1, &MotionLimits::UNTRUSTED)
            .unwrap()
            .unwrap();
        assert!(img.has_watched_key);
        assert!(img.has_image_fade);
        templates.clear(&mut tree);
    }

    #[test]
    fn effects_cache_ignores_unused_dynamic_id_and_shares_dynamic_values() {
        use crate::binary::DecodeProfile;
        use crate::document::decode;
        use crate::model::{ExprId, Node, NodeTable, Property, TableRange, Trust};

        let data = parse_hex(include_str!("../../tests/fixtures/nested-lists.txt").trim_end());
        let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
        (doc.handlers, doc.sources, doc.root) = (Vec::new(), Vec::new(), NodeId(0));
        doc.tree = NodeTable {
            nodes: vec![
                Node {
                    kind: Kind::Rect as u8,
                    locals: 0,
                    properties: TableRange { start: 0, count: 2 },
                    children: TableRange { start: 0, count: 0 },
                },
                Node {
                    kind: Kind::Rect as u8,
                    locals: 0,
                    properties: TableRange { start: 2, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                },
            ],
            children: Vec::new(),
            properties: vec![
                Property { key: 77, value: PropertyValue::Constant(Value::Double(12.0)) },
                Property { key: ID, value: PropertyValue::Expression(ExprId(0)) },
                Property { key: 77, value: PropertyValue::Expression(ExprId(0)) },
            ],
        };
        let session = Session::open(doc, Trust::App).unwrap();
        let (mut theme, mut inks) = (Theme::standard(false), Vec::new());
        let (mut tree, mut templates) = (Tree::default(), NodeTemplates::default());

        let props_id_a = [
            EvaluatedProperty { key: 77, value: Value::Double(12.0), action: None, binding: None },
            EvaluatedProperty { key: ID, value: Value::Int(1), action: None, binding: None },
        ];
        let props_id_b = [
            EvaluatedProperty { key: 77, value: Value::Double(12.0), action: None, binding: None },
            EvaluatedProperty { key: ID, value: Value::Int(2), action: None, binding: None },
        ];
        let a = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), Kind::Rect, &props_id_a, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        let b = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), Kind::Rect, &props_id_b, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(a.effects.as_ref().unwrap(), b.effects.as_ref().unwrap()));

        let dyn_a = [EvaluatedProperty { key: 77, value: Value::Double(6.0), action: None, binding: None }];
        let dyn_b = [EvaluatedProperty { key: 77, value: Value::Double(14.0), action: None, binding: None }];
        let r1 = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(1), Kind::Rect, &dyn_a, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        let r2 = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(1), Kind::Rect, &dyn_b, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        let r3 = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(1), Kind::Rect, &dyn_a, &MotionLimits::TRUSTED)
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(r1.effects.as_ref().unwrap(), r3.effects.as_ref().unwrap()));
        assert!(!Arc::ptr_eq(r1.effects.as_ref().unwrap(), r2.effects.as_ref().unwrap()));
        assert_eq!(r1.effects.as_ref().unwrap().blur, 6.0);
        assert_eq!(r2.effects.as_ref().unwrap().blur, 14.0);
        templates.clear(&mut tree);
    }

    #[test]
    fn a_full_template_cache_reuses_only_idle_gradient_slots() {
        use crate::binary::DecodeProfile;
        use crate::document::decode;
        use crate::model::{Node, NodeTable, Property, SlotId, TableRange, Trust};
        use crate::session::{Event, Input};

        let data = parse_hex(include_str!("../../tests/fixtures/nested-lists.txt").trim_end());
        let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
        (doc.handlers, doc.sources, doc.root) = (Vec::new(), Vec::new(), NodeId(0));
        doc.tree = NodeTable {
            nodes: vec![Node {
                kind: Kind::Circle as u8,
                locals: 0,
                properties: TableRange { start: 0, count: 1 },
                children: TableRange { start: 0, count: 0 },
            }],
            children: Vec::new(),
            properties: vec![Property {
                key: 75,
                value: PropertyValue::Binding(SlotId(0)),
            }],
        };
        let mut session = Session::open(doc, Trust::App).unwrap();
        let (mut theme, mut inks) = (Theme::standard(false), Vec::new());
        let (mut tree, mut templates) = (Tree::default(), NodeTemplates::default());
        let limits = &MotionLimits::TRUSTED;
        let mut read = |angle: usize, color: &str| {
            let colors = [Input::Text(color), Input::Text("#ff0000")];
            let fields = [
                ("angle", Input::Int(angle as i64)),
                ("colors", Input::List(&colors)),
            ];
            session
                .step(&[Event::Set(SlotId(0), Input::Record(&fields))])
                .unwrap();
            let props = session.instances()[0]
                .properties
                .slice(session.properties())
                .unwrap();
            let expected =
                Effects::read(session.values(), &mut theme, Kind::Circle, props, limits).unwrap();
            let effects = templates
                .describe_fast(
                    &session,
                    &mut theme,
                    &mut inks,
                    &mut tree,
                    NodeId(0),
                    Kind::Circle,
                    props,
                    limits,
                )
                .unwrap()
                .unwrap()
                .effects
                .unwrap();
            assert!(effects.gradient.is_some());
            assert_eq!(Some(effects.as_ref()), expected.as_ref());
            effects
        };
        let mut active: Vec<_> = (0..DYN_EFFECTS_CAP).map(|i| read(i, "#00ff00")).collect();
        let first = active.remove(0);
        let hot = Arc::as_ptr(&first);
        drop(first);
        let weak = Arc::downgrade(&active.pop().unwrap());
        let idle = active.pop().unwrap();
        let address = Arc::as_ptr(&idle);
        drop(idle);
        for i in 0..DYN_EFFECTS_CAP * 2 {
            read(100 + i, "#00ff00");
            assert_eq!(Arc::as_ptr(&read(0, "#00ff00")), hot);
        }
        let another_size = read(75, "accent");
        let replacement = read(90, "#00ff00");
        assert_eq!(Arc::as_ptr(&replacement), address);
        assert!(Arc::ptr_eq(&replacement, &read(90, "#00ff00")));
        assert!(Arc::ptr_eq(&active[0], &read(1, "#00ff00")));
        assert!(Arc::ptr_eq(
            &weak.upgrade().unwrap(),
            &read(DYN_EFFECTS_CAP - 1, "#00ff00")
        ));
        assert!(!Arc::ptr_eq(&another_size, &read(75, "accent")));
        assert!(!Arc::ptr_eq(
            &replacement,
            &read(DYN_EFFECTS_CAP - 2, "#00ff00")
        ));
        let key_size = templates.fx_scratch.len();
        assert_eq!(templates.fx_keys.len(), key_size * DYN_EFFECTS_CAP);
        templates.clear(&mut tree);
    }

    #[test]
    fn has_hidden_words_tracks_spans_and_markdown_on_text() {
        use crate::binary::DecodeProfile;
        use crate::document::decode;
        use crate::model::{Node, NodeTable, Property, SlotId, TableRange, Trust};

        let data = parse_hex(include_str!("../../tests/fixtures/nested-lists.txt").trim_end());
        let mut doc = decode(&data, DecodeProfile::Bundled).unwrap();
        (doc.handlers, doc.sources, doc.root) = (Vec::new(), Vec::new(), NodeId(0));
        doc.tree = NodeTable {
            nodes: vec![
                Node {
                    kind: Kind::Text as u8,
                    locals: 0,
                    properties: TableRange { start: 0, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                },
                Node {
                    kind: Kind::Text as u8,
                    locals: 0,
                    properties: TableRange { start: 1, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                },
                Node {
                    kind: Kind::Text as u8,
                    locals: 0,
                    properties: TableRange { start: 2, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                },
                Node {
                    kind: Kind::Rect as u8,
                    locals: 0,
                    properties: TableRange { start: 1, count: 1 },
                    children: TableRange { start: 0, count: 0 },
                },
            ],
            children: Vec::new(),
            properties: vec![
                Property { key: TEXT, value: PropertyValue::Binding(SlotId(0)) },
                Property { key: SPANS, value: PropertyValue::Binding(SlotId(0)) },
                Property { key: MARKDOWN, value: PropertyValue::Binding(SlotId(0)) },
            ],
        };
        let session = Session::open(doc, Trust::App).unwrap();
        let (mut theme, mut inks) = (Theme::standard(false), Vec::new());
        let (mut tree, mut templates) = (Tree::default(), NodeTemplates::default());
        let limits = &MotionLimits::TRUSTED;
        let plain_props = [EvaluatedProperty { key: TEXT, value: Value::Null, action: None, binding: None }];
        let spans_props = [EvaluatedProperty { key: SPANS, value: Value::Null, action: None, binding: None }];
        let md_props = [EvaluatedProperty { key: MARKDOWN, value: Value::Null, action: None, binding: None }];
        let plain = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(0), Kind::Text, &plain_props, limits)
            .unwrap()
            .unwrap();
        let with_spans = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(1), Kind::Text, &spans_props, limits)
            .unwrap()
            .unwrap();
        let with_md = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(2), Kind::Text, &md_props, limits)
            .unwrap()
            .unwrap();
        let rect_spans = templates
            .describe_fast(&session, &mut theme, &mut inks, &mut tree, NodeId(3), Kind::Rect, &spans_props, limits)
            .unwrap()
            .unwrap();
        assert!(!plain.has_hidden_words);
        assert!(with_spans.has_hidden_words);
        assert!(with_md.has_hidden_words);
        assert!(!rect_spans.has_hidden_words);
        templates.clear(&mut tree);
    }
}
