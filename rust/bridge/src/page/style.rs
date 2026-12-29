use super::{LoomBridgeAnswer, bytes, frame::Writer};
use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    controls::{drops::DropKinds, named_anchor, page::elastic_edges},
    layout::{
        page::affects_layout,
        style::{Align, AlignCode, Input},
        tree::Kind,
    },
};

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

#[repr(C)]
pub(crate) struct Extent {
    length: f64,
    percent: f64,
}

impl Default for Extent {
    fn default() -> Self {
        Self {
            length: f64::NAN,
            percent: f64::NAN,
        }
    }
}

pub(crate) fn extent(text: &str) -> Extent {
    let value = Input::Text(text);
    let percent = value.percent();
    Extent {
        length: if percent.is_nan() {
            value.length()
        } else {
            f64::NAN
        },
        percent,
    }
}

pub(crate) fn coordinate(value: f64, length: bool) -> f64 {
    if length {
        Input::Double(value).length()
    } else {
        Input::Double(value).finite()
    }
}

pub(crate) fn node(text: &str) -> u8 {
    NodeKind::named(text).map_or(u8::MAX, |kind| kind as u8)
}

pub(crate) fn property(text: &str) -> u16 {
    PropKey::named(text).map_or(u16::MAX, |key| key as u16)
}

pub(crate) fn aliases(_: u64, _: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let mut writer = Writer(Vec::new());
        writer.count(PropKey::aliases().len())?;
        for &(name, key) in PropKey::aliases() {
            writer.string(name)?;
            writer.u32(key as u32)?;
        }
        Some(writer.0)
    })
}

fn property_key(id: u16) -> Option<PropKey> {
    const COUNT: usize = PropKey::ALL[PropKey::ALL.len() - 1] as usize + 1;
    const KEYS: [Option<PropKey>; COUNT] = {
        let mut table = [None; COUNT];
        let mut i = 0;
        while i < PropKey::ALL.len() {
            let key = PropKey::ALL[i];
            table[key as usize] = Some(key);
            i += 1;
        }
        table
    };
    KEYS.get(id as usize).copied().flatten()
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Edges {
    top: f64,
    leading: f64,
    bottom: f64,
    trailing: f64,
}

pub(crate) fn edges(id: u16, value: f64, sides: Edges) -> Edges {
    use loom_runtime::layout::box_model::Insets;
    let Edges {
        top,
        leading,
        bottom,
        trailing,
    } = sides;
    let Insets {
        top,
        leading,
        bottom,
        trailing,
    } = Input::Double(value).insets(
        id,
        Insets {
            top,
            leading,
            bottom,
            trailing,
        },
    );
    Edges {
        top,
        leading,
        bottom,
        trailing,
    }
}

pub(crate) fn count(id: u16, value: Option<isize>) -> isize {
    match property_key(id) {
        Some(PropKey::Columns) => value.unwrap_or(2).clamp(1, 64),
        Some(PropKey::PlaceholderLines) => value.unwrap_or(1).max(0),
        _ => value.unwrap_or(0).max(0),
    }
}

pub(crate) fn scalar(id: u16, n: f64) -> f64 {
    use PropKey::*;
    use loom_runtime::layout::style::or;
    let Some(key) = property_key(id) else {
        return f64::NAN;
    };
    let value = Input::Double(n).finite();
    match key {
        Value | MinValue => or(n, 0.),
        MaxValue => or(n, 1.),
        Opacity | Speed | Scale | ScaleX | ScaleY | PressScale => or(value, 1.),
        PressOpacity => or(value, 0.6),
        MinCellWidth | CellHeight | FirstLineIndent | GlassGroup => value.max(0.),
        Kerning => or(value, 0.).clamp(-100., 100.),
        ZIndex => n.min(1000.).max(-1000.),
        FontSize | Font => value.clamp(0., 1000.),
        Knob if value > 0. => value,
        Knob => f64::NAN,
        DragThreshold => value.clamp(0., f64::INFINITY),
        LongPressDelay => value.clamp(0., 10.),
        _ => or(value, 0.),
    }
}

pub(crate) fn short_text<R: Default>(
    head: u64,
    tail: u64,
    length: usize,
    read: impl FnOnce(&str) -> R,
) -> R {
    let first = head.to_be_bytes();
    let mut bytes = [0; 16];
    let name = match length {
        0..=8 => &first[8 - length..],
        9..=16 => {
            bytes[..8].copy_from_slice(&first);
            bytes[length - 8..length].copy_from_slice(&tail.to_be_bytes());
            &bytes[..length]
        }
        _ => return R::default(),
    };
    str::from_utf8(name).map(read).unwrap_or_default()
}

#[inline]
pub(crate) fn choice(id: u16, name: &str) -> u8 {
    let Some(key) = property_key(id) else {
        return 0;
    };
    match key {
        PropKey::ContentTransition => match name {
            "" => 1,
            "textMorph" => 3,
            _ => 0,
        },
        PropKey::Align => alignment(name),
        PropKey::TextAlign => text_alignment(name),
        PropKey::LayoutDirection => loom_runtime::layout::style::direction(name),
        PropKey::Elastic => elastic(name),
        PropKey::Truncation => truncation(name),
        PropKey::FontDesign => design(name),
        PropKey::Monospaced => u8::from(name == "digits"),
        PropKey::StrikeStyle => u8::from(name == "legacy"),
        PropKey::Selectable => u8::from(name == "all"),
        PropKey::RenderingMode => u8::from(name == "original"),
        PropKey::HitShape => u8::from(name == "circle"),
        PropKey::StripWheel => u8::from(name == "pass"),
        _ => 0,
    }
}

pub(crate) fn crossfade(seconds: f64, present: bool, boolean: bool) -> f64 {
    if !present || boolean && seconds != 0. {
        0.2
    } else {
        seconds.max(0.)
    }
}

pub(crate) fn markdown(enabled: bool, links: bool, custom: bool) -> u8 {
    match (enabled, links, custom) {
        (false, _, _) => 0,
        (_, true, _) => 1,
        (_, _, true) => 2,
        _ => 3,
    }
}

fn truncation(text: &str) -> u8 {
    match text {
        "middle" => 1,
        "head" | "start" => 2,
        "balance" => 3,
        "clip" => 4,
        _ => 0,
    }
}

pub(crate) fn property_flags(id: u16) -> u8 {
    let Some(key) = property_key(id) else {
        return 0;
    };
    u8::from(key.is_internal())
        | u8::from(key.is_slot_target()) << 1
        | u8::from(affects_layout(id)) << 2
}

pub(crate) fn kind_flags(id: u8) -> u16 {
    use Kind::*;
    let Some(kind) = Kind::from_code(id) else {
        return 0;
    };
    let insets = matches!(
        kind,
        Divider | Image | Spinner | Svg | Media | Segments | Toggle | Progress | ColorPicker
    );
    let rounds = !matches!(
        kind,
        Divider
            | Toggle
            | ColorPicker
            | Progress
            | Slider
            | StepSlider
            | RadialProgress
            | InfiniteProgress
            | VoiceBlob
            | PieChart
            | FireTimer
            | Chart
            | ChartPreview
            | ChartLegend
            | GlassWave
    );
    u16::from(kind.transparent())
        | u16::from(kind.is_input() && kind != TextField) << 1
        | u16::from(matches!(kind, Scroll | HScroll)) << 2
        | u16::from(kind.needs_layer(|| false)) << 3
        | u16::from(kind.needs_layer(|| true)) << 4
        | u16::from(insets) << 5
        | u16::from(rounds) << 6
        | u16::from(matches!(kind, Toggle | StepSlider)) << 7
        | u16::from(matches!(kind, TimePicker | CodeField | KeyEntry)) << 8
        | u16::from(kind.row() || kind == HScroll) << 9
        | u16::from(kind == Fits) << 10
        | u16::from(kind == Slider) << 11
        | u16::from(kind == StepSlider) << 12
}

fn text_alignment(text: &str) -> u8 {
    Align::text(text) as u8 | u8::from(text == "natural") << 2
}

fn elastic(text: &str) -> u8 {
    let (top, bottom) = elastic_edges(text);
    u8::from(!top) << 1 | u8::from(!bottom)
}

pub(crate) fn drop_kinds(input: &[u8]) -> u8 {
    super::input::packet(input, |value| Some(DropKinds::parse(value).bits()))
        .unwrap_or(DropKinds::ALL.bits())
}

fn alignment(text: &str) -> u8 {
    AlignCode::new(Input::Text(text)).bits()
}

pub(crate) fn anchor(text: &str, rtl: bool) -> u8 {
    let p = named_anchor(text, rtl);
    (p.x * 2.) as u8 | ((p.y * 2.) as u8) << 2
}

#[derive(Default)]
struct FeatureSets {
    names: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u16>,
}

impl FeatureSets {
    fn intern(&mut self, name: String) -> u16 {
        if let Some(&id) = self.ids.get(name.as_str()) {
            return id;
        }
        let id = self.names.len() + 1;
        if name.is_empty() || id >= FEATURE_CAPACITY {
            return 0;
        }
        let name = Arc::<str>::from(name);
        self.names.push(name.clone());
        self.ids.insert(name, id as u16);
        id as u16
    }
}

const FEATURE_CAPACITY: usize = 1024;
static FEATURES: LazyLock<Mutex<FeatureSets>> = LazyLock::new(Default::default);

fn tags(value: loom_runtime::session::Input<'_>) -> Option<String> {
    use loom_runtime::session::Input;
    let mut joined = String::new();
    let mut add = |tag: &str| {
        if tag.len() == 4
            && tag.bytes().all(|b| b.is_ascii_alphanumeric())
            && !joined.split(',').any(|known| known == tag)
        {
            if !joined.is_empty() {
                joined.push(',');
            }
            joined.push_str(tag);
        }
    };
    match value {
        Input::Text(text) => {
            for tag in text.split(',') {
                add(tag.trim_matches(|c| {
                    matches!(
                        c,
                        '\t' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                            ..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
                    )
                }));
            }
        }
        Input::List(items) => {
            for item in items {
                if let Input::Text(tag) = item {
                    add(tag);
                }
            }
        }
        _ => return None,
    }
    Some(joined)
}

pub(crate) fn features(input: &[u8]) -> u16 {
    super::input::packet(input, tags)
        .filter(|s| !s.is_empty())
        .and_then(|name| Some(FEATURES.lock().ok()?.intern(name)))
        .unwrap_or(0)
}

pub(crate) fn feature_names(id: u16) -> LoomBridgeAnswer {
    bytes(|| {
        let sets = FEATURES.lock().ok()?;
        Some(
            sets.names
                .get(id.checked_sub(1)? as usize)?
                .as_bytes()
                .to_vec(),
        )
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Inherited {
    style: bool,
    size: bool,
    weight: bool,
    mono: bool,
    digits: bool,
    family: bool,
    features: bool,
    height: bool,
    design: bool,
}

#[repr(C)]
pub(crate) struct Font {
    style: bool,
    size: bool,
    weight: bool,
    mono: bool,
    fixed: bool,
    digits: bool,
    family: u8,
    design: u8,
    features: u16,
    height: u16,
}

pub(crate) fn inherited(child: Font) -> Inherited {
    Inherited {
        style: !child.style,
        size: !child.style && !child.size,
        weight: !child.style && !child.weight,
        mono: !child.mono,
        digits: !child.mono && !child.digits,
        family: !child.fixed && child.family == 0,
        features: child.features == 0,
        height: child.height == 0,
        design: child.design == 0,
    }
}

pub(crate) fn line_height(value: f64, points: bool, positive: bool) -> u16 {
    if positive && (!value.is_finite() || value <= 0.) {
        return 0;
    }
    let scale = if points { 16. } else { 1000. };
    let bits = (value * scale).round().min(32767.).max(1.) as u16;
    bits | if points { 0x8000 } else { 0 }
}

pub(crate) fn read_height(bits: u16, points: bool) -> f64 {
    if bits == 0 || (bits & 0x8000 != 0) != points {
        return f64::NAN;
    }
    f64::from(bits & 0x7fff) / if points { 16. } else { 1000. }
}

fn design(name: &str) -> u8 {
    match name {
        "default" => 1,
        "rounded" => 2,
        "serif" => 3,
        "monospaced" | "mono" => 4,
        "app" => 5,
        _ => 0,
    }
}

#[test]
fn features_keep_order_and_only_trim_a_comma_list() {
    use loom_runtime::session::Input::{Int, List, Text};
    assert_eq!(
        tags(Text(" cv09 ,ss02,cv09,ss03\n,☃a")).as_deref(),
        Some("cv09,ss02")
    );
    assert_eq!(
        tags(List(&[
            Text(" ss01"),
            Text("liga"),
            Int(1),
            Text("ss02"),
            Text("liga")
        ]))
        .as_deref(),
        Some("liga,ss02")
    );
    let mut sets = FeatureSets::default();
    assert_eq!(sets.intern(String::new()), 0);
    for n in 1..FEATURE_CAPACITY {
        assert_eq!(sets.intern(format!("{n:04}")), n as u16);
    }
    assert_eq!(sets.intern("liga".into()), 0);
    assert_eq!(sets.intern("0001".into()), 1);
}

#[test]
fn property_rules_distinguish_missing_zero_and_unbounded_values() {
    use PropKey::*;
    for &key in PropKey::ALL {
        assert_eq!(property_key(key as u16), Some(key));
    }
    assert_eq!(property_key(u16::MAX), None);
    assert_eq!(scalar(Opacity as u16, f64::NAN), 1.);
    assert_eq!(scalar(Opacity as u16, 0.), 0.);
    assert_eq!(scalar(ScaleY as u16, f64::INFINITY), 1.);
    assert_eq!(scalar(MaxValue as u16, f64::INFINITY), f64::INFINITY);
    assert_eq!(scalar(MaxValue as u16, f64::NAN), 1.);
    assert_eq!(scalar(Kerning as u16, -230.), -100.);
    assert_eq!(scalar(LongPressDelay as u16, 20.), 10.);
    assert!(scalar(LongPressDelay as u16, f64::NAN).is_nan());
    assert!(scalar(Knob as u16, -1.).is_nan());
    assert_eq!(count(Columns as u16, None), 2);
    assert_eq!(count(Columns as u16, Some(0)), 1);
    assert_eq!(count(Columns as u16, Some(199)), 64);
    assert_eq!(count(PlaceholderLines as u16, None), 1);
    assert_eq!(count(PlaceholderLines as u16, Some(-3)), 0);
    assert_eq!(line_height(-1., false, true), 0);
    assert_eq!(line_height(-1., false, false), 1);
    assert_eq!(read_height(line_height(19.5, true, true), true), 19.5);
    assert!(read_height(line_height(1.2, false, true), true).is_nan());
    assert_eq!(read_height(line_height(1.2, false, true), false), 1.2);
}

pub(crate) fn row_estimate(estimate: f64) -> f64 {
    if estimate > 0.0 { estimate } else { loom_runtime::layout::rows::DEFAULT_ROW }
}

pub(crate) fn row_height(height: f64, estimate: f64, header: f64, grid: bool) -> f64 {
    let fallback = if grid && header > 0.0 { header } else { row_estimate(estimate) };
    loom_runtime::layout::rows::known(height, fallback)
}

pub(crate) fn scrolls(kind: u8, pager: bool, disabled: bool, width: f64, height: f64, content_width: f64, content_height: f64) -> bool {
    match Kind::from_code(kind) {
        Some(Kind::Scroll) => content_height > height,
        Some(Kind::HScroll) => !(pager && disabled) && content_width > width,
        _ => false,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Invalidation {
    pub ancestors: bool,
    pub descendants: bool,
    pub root: bool,
}

pub(crate) fn invalidate(subtree: bool, root: bool) -> Invalidation {
    Invalidation { ancestors: !subtree, descendants: subtree, root: root && subtree }
}

pub(crate) fn place_child(kind: u8, hidden: bool) -> u8 {
    if hidden {
        0
    } else if Kind::from_code(kind).is_some_and(Kind::transparent) {
        1
    } else {
        2
    }
}

#[test]
fn host_layout_distinguishes_hidden_rows_and_measured_zero() {
    assert_eq!(place_child(Kind::Text as u8, true), 0);
    assert_eq!(place_child(Kind::Group as u8, true), 0);
    assert_eq!(place_child(Kind::Group as u8, false), 1);
    assert_eq!(place_child(Kind::Text as u8, false), 2);
    assert_eq!(row_height(-0.0, 80.0, 33.0, true).to_bits(), (-0.0f64).to_bits());
    assert_eq!(row_height(0.0, 80.0, 33.0, true), 33.0);
    assert_eq!(row_height(0.0, 80.0, 33.0, false), 80.0);
    assert_eq!(row_height(0.0, 0.0, 0.0, false), 44.0);
    assert!(scrolls(Kind::Scroll as u8, false, true, 10., 10., 1., 20.));
    assert!(!scrolls(Kind::HScroll as u8, true, true, 10., 10., 20., 20.));
    assert!(scrolls(Kind::HScroll as u8, true, false, 10., 10., 20., 20.));
    assert!(invalidate(true, true).root);
    assert!(!invalidate(true, false).root);
    assert!(invalidate(false, false).ancestors);
}

#[test]
fn pager_clamps_the_selected_index_before_reading_the_child() {
    use loom_runtime::layout::tree::Tree;
    for (value, index) in [(f64::NAN, 0), (f64::NEG_INFINITY, 0), (-2.1, 0), (1.9, 1), (f64::INFINITY, 3)] {
        assert_eq!(Tree::page_index(value, 4), index);
        assert_eq!(Tree::page_index(value, 0), 0);
    }
}

pub(crate) fn order_rows(indices: &[i64], order: &mut [usize]) -> bool {
    if indices.len() != order.len() || indices.is_sorted() {
        return false;
    }
    for (i, slot) in order.iter_mut().enumerate() {
        *slot = i;
    }
    order.sort_unstable_by_key(|&i| (indices[i], i));
    true
}

#[test]
fn realized_rows_keep_equal_indices_and_skip_an_ordered_projection() {
    let mut order = [0; 5];
    assert!(order_rows(&[3, 1, 1, 4, -1], &mut order));
    assert_eq!(order, [4, 1, 2, 0, 3]);
    assert!(!order_rows(&[-1, 1, 1, 3, 4], &mut order));
    assert_eq!(order, [4, 1, 2, 0, 3]);
}

pub(crate) fn pointers(kind: u8, hover: bool, cursor: bool, actions: bool, markup: bool, selectable: bool) -> u8 {
    let code = Kind::from_code(kind);
    let text = code == Some(Kind::Text);
    u8::from(hover)
        | u8::from(cursor || code == Some(Kind::StepSlider)) << 1
        | u8::from(text && markup) << 2
        | u8::from(text && selectable) << 3
        | u8::from(actions) << 4
}

pub(crate) fn rtl_align(value: u8, natural: bool) -> u8 {
    if natural { return value; }
    match value {
        0 => Align::End as u8,
        2 => Align::Start as u8,
        _ => value,
    }
}

#[test]
fn pointers_separate_text_flags_from_view_actions() {
    assert_eq!(pointers(Kind::Text as u8, true, true, true, true, true), 31);
    assert_eq!(pointers(Kind::Rect as u8, true, true, true, true, true), 19);
    assert_eq!(pointers(Kind::StepSlider as u8, false, false, false, false, false), 2);
    assert_eq!(pointers(Kind::Slider as u8, false, false, false, true, true), 0);
    for value in 0..4 {
        assert_eq!(rtl_align(value, true), value);
        assert_eq!(rtl_align(rtl_align(value, false), false), value);
    }
}

pub(crate) fn toggle(id: u16, missing: bool, enabled: bool) -> bool {
    use PropKey::*;
    match property_key(id) {
        Some(Backface | TakesFocus | Focusable) => !missing && !enabled,
        Some(WindowPointerPress | HoldsFirst | ScrollIndicators) => missing || enabled,
        _ => enabled,
    }
}

pub(crate) fn layers(enabled: bool, in_scroll: bool) -> u8 {
    u8::from(enabled) | (u8::from(enabled && in_scroll) << 1)
}

pub(crate) fn radius(numeric: bool, number: f64, missing: bool, truth: bool) -> f64 {
    use loom_runtime::controls::{batch::MorphRadius, page::resolve_radius};
    match resolve_radius(numeric.then_some(number), missing || truth) {
        Some(MorphRadius::Fixed(value)) => value,
        Some(MorphRadius::Auto) => f64::NAN,
        None => -1.,
    }
}

#[test]
fn optional_modifiers_distinguish_missing_and_false() {
    use PropKey::*;
    for key in [TakesFocus, Focusable, Backface] {
        assert!(!toggle(key as u16, true, false));
        assert!(toggle(key as u16, false, false));
        assert!(!toggle(key as u16, false, true));
    }
    for key in [WindowPointerPress, HoldsFirst, ScrollIndicators] {
        assert!(toggle(key as u16, true, false));
        assert!(!toggle(key as u16, false, false));
        assert!(toggle(key as u16, false, true));
    }
    assert_eq!(layers(false, true), 0);
    assert_eq!(layers(true, false), 1);
    assert_eq!(layers(true, true), 3);
    assert_eq!(radius(true, -1., false, true), 0.);
    assert_eq!(radius(true, f64::NAN, false, false), 0.);
    assert!(radius(false, 0., true, false).is_nan());
    assert_eq!(radius(false, 0., false, false), -1.);
    assert_eq!(choice(ContentTransition as u16, "textMorph"), 3);
    assert_eq!(choice(ContentTransition as u16, ""), 1);
    assert_eq!(choice(ContentTransition as u16, "morph"), 0);
}
