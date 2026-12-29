use super::box_model::{Insets, Size};
use crate::hashing::WordHasher;
use std::hash::Hasher;

pub const NONE: f64 = f64::NAN;
pub const COORDINATE: f64 = 1e7;

pub mod key {
    pub const SPACING: u16 = 1;
    pub const ALIGN: u16 = 2;
    pub const PADDING: u16 = 3;
    pub const PADDING_H: u16 = 4;
    pub const PADDING_V: u16 = 5;
    pub const PADDING_TOP: u16 = 6;
    pub const PADDING_BOTTOM: u16 = 7;
    pub const PADDING_LEADING: u16 = 8;
    pub const PADDING_TRAILING: u16 = 9;
    pub const WIDTH: u16 = 10;
    pub const HEIGHT: u16 = 11;
    pub const MIN_WIDTH: u16 = 12;
    pub const MAX_WIDTH: u16 = 13;
    pub const MIN_HEIGHT: u16 = 14;
    pub const MAX_HEIGHT: u16 = 15;
    pub const GROW: u16 = 16;
    pub const COLUMNS: u16 = 34;
    pub const HIDDEN: u16 = 41;
    pub const ASPECT: u16 = 52;
    pub const PRIORITY: u16 = 57;
    pub const JUSTIFY: u16 = 60;
    pub const ANCHOR: u16 = 85;
    pub const MASK_CONTENT: u16 = 97;
    pub const COMPACT: u16 = 98;
    pub const PIXEL_CENTER: u16 = 99;
    pub const MARGIN: u16 = 100;
    pub const MARGIN_H: u16 = 101;
    pub const MARGIN_V: u16 = 102;
    pub const MARGIN_TOP: u16 = 103;
    pub const MARGIN_BOTTOM: u16 = 104;
    pub const MARGIN_LEADING: u16 = 105;
    pub const MARGIN_TRAILING: u16 = 106;
    pub const ALIGN_SELF: u16 = 111;
    pub const COUNTER: u16 = 131;
    pub const TRUNCATION: u16 = 139;
    pub const SCENE3D: u16 = 162;
    pub const NODE3D: u16 = 163;
    pub const PANEL3D: u16 = 165;
    pub const CEIL_SHARES: u16 = 187;
    pub const PAGER: u16 = 192;
    pub const ROW_SPACING: u16 = 195;
    pub const MIN_CELL_WIDTH: u16 = 196;
    pub const CELL_HEIGHT: u16 = 197;
    pub const FIRST_LINE_INDENT: u16 = 216;
    pub const PIXEL_SNAP: u16 = 252;
    pub const LAYOUT_DIRECTION: u16 = 257;
    pub const ALIGNS_OVERFLOW: u16 = 262;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input<'a> {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    Text(&'a str),
    Aggregate { empty: bool },
}

impl Input<'_> {
    pub fn double(self) -> Option<f64> {
        match self {
            Input::Bool(v) => Some(v as u8 as f64),
            Input::Int(v) => Some(v as f64),
            Input::Double(v) => Some(v),
            Input::Text(t) => crate::number::parse_double(t),
            _ => None,
        }
    }

    pub fn int(self) -> Option<i64> {
        match self {
            Input::Bool(v) => Some(v as i64),
            Input::Int(v) => Some(v),
            Input::Double(v) => (v.is_finite() && v.abs() < 9.2e18).then_some(v as i64),
            Input::Text(t) => t.parse().ok(),
            _ => None,
        }
    }

    pub fn truthy(self) -> bool {
        match self {
            Input::Null => false,
            Input::Bool(v) => v,
            Input::Int(v) => v != 0,
            Input::Double(v) => v != 0.0,
            Input::Text(t) => !t.is_empty(),
            Input::Aggregate { empty } => !empty,
        }
    }

    pub fn finite(self) -> f64 {
        match self.double() {
            Some(v) if v.is_finite() => v.clamp(-COORDINATE, COORDINATE),
            _ => NONE,
        }
    }

    pub fn length(self) -> f64 {
        if let Input::Text("infinity" | "fill" | "inf") = self {
            return f64::INFINITY;
        }
        match self.double() {
            Some(f64::INFINITY) => f64::INFINITY,
            Some(v) if !v.is_nan() => v.clamp(-COORDINATE, COORDINATE),
            _ => NONE,
        }
    }

    pub fn percent(self) -> f64 {
        match self {
            Input::Text(t) => match t.strip_suffix('%').and_then(crate::number::parse_double) {
                Some(n) if n.is_finite() && n >= 0.0 => n.min(1000.0) / 100.0,
                _ => NONE,
            },
            _ => NONE,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Input::Text(t) => Some(t),
            _ => None,
        }
    }

    fn or_zero(self) -> f64 {
        or(self.finite(), 0.0)
    }
}

#[inline(always)]
pub fn or(value: f64, otherwise: f64) -> f64 {
    if value.is_nan() { otherwise } else { value }
}

#[inline(always)]
pub fn max(a: f64, b: f64) -> f64 {
    if b >= a { b } else { a }
}

#[inline(always)]
pub fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Align {
    Start = 0,
    #[default]
    Center = 1,
    End = 2,
    Stretch = 3,
}

pub fn direction(name: &str) -> u8 {
    match name {
        "leftToRight" | "ltr" => 1,
        "rightToLeft" | "rtl" => 2,
        _ => 0,
    }
}

impl Align {
    pub fn text(name: &str) -> Self {
        match name {
            "center" | "middle" => Self::Center,
            "trailing" | "bottom" | "end" => Self::End,
            "stretch" | "fill" => Self::Stretch,
            _ => Self::Start,
        }
    }

    fn from_bits(bits: u8) -> Self {
        match bits & 3 {
            0 => Align::Start,
            1 => Align::Center,
            2 => Align::End,
            _ => Align::Stretch,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlignCode(u8);

impl AlignCode {
    pub const NONE: AlignCode = AlignCode(0);
    const BASELINE: u8 = 0x10;

    pub fn bits(self) -> u8 { self.0 }

    pub fn new(input: Input) -> Self {
        let mut code = 0x80;
        match input {
            Input::Null => return Self::NONE,
            Input::Text(t) => {
                if matches!(t, "firstBaseline" | "baseline" | "lastBaseline") {
                    code |= Self::BASELINE;
                }
                let lower;
                let known = matches!(t, "leading" | "trailing" | "top" | "bottom" | "center" | "stretch");
                let t = if known || !t.bytes().any(|b| b.is_ascii_uppercase() || b >= 128) {
                    t
                } else {
                    lower = t.to_lowercase();
                    &lower
                };
                let [x, y] = match t {
                    "" => [Align::Start; 2],
                    "center" | "middle" => [Align::Center; 2],
                    "stretch" | "fill" => [Align::Stretch; 2],
                    _ => {
                        let any = |names: [&str; 3]| names.iter().any(|n| t.contains(n));
                        [
                            if any(["leading", "start", "left"]) {
                                Align::Start
                            } else if any(["trailing", "end", "right"]) {
                                Align::End
                            } else {
                                Align::Center
                            },
                            if t.contains("top") {
                                Align::Start
                            } else if t.contains("bottom") {
                                Align::End
                            } else {
                                Align::Center
                            },
                        ]
                    }
                };
                code |= x as u8 | (y as u8) << 2;
            }
            _ => code |= Align::Center as u8 | (Align::Center as u8) << 2,
        }
        AlignCode(code)
    }

    #[inline(always)]
    pub fn own(self, axis: usize) -> Option<Align> {
        (self.0 != 0).then(|| Align::from_bits(self.0 >> (axis * 2)))
    }

    #[inline(always)]
    pub fn axis(self, axis: usize) -> Align {
        if self.0 == 0 { Align::Center } else { Align::from_bits(self.0 >> (axis * 2)) }
    }

    fn baseline(self) -> bool {
        self.0 & Self::BASELINE != 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Justify {
    #[default]
    Center,
    Start,
    SpaceBetween,
    End,
    CenterNamed,
}

pub mod flag {
    pub const HIDDEN: u32 = 1;
    pub const MASK: u32 = 1 << 1;
    pub const FRACTIONAL: u32 = 1 << 2;
    pub const PIXEL_CENTER: u32 = 1 << 3;
    pub const ROUND_CENTER: u32 = 1 << 4;
    pub const ROUND_CENTER_X: u32 = 1 << 5;
    pub const PIXEL_SHARES: u32 = 1 << 6;
    pub const CEIL_SHARES: u32 = 1 << 7;
    pub const OVERFLOW: u32 = 1 << 8;
    pub const GRID: u32 = 1 << 9;
    pub const COUNTER: u32 = 1 << 10;
    pub const PAGER: u32 = 1 << 11;
    pub const COMPACT: u32 = 1 << 12;
    pub const TITLED: u32 = 1 << 13;
    pub const DISC: u32 = 1 << 14;
    pub const SCENE3D: u32 = 1 << 15;
    pub const PANEL3D: u32 = 1 << 16;
    pub const NODE3D: u32 = 1 << 17;
    pub const ANCHOR_BOTTOM: u32 = 1 << 18;
    pub const BALANCE: u32 = 1 << 19;
    pub const LTR: u32 = 1 << 20;
    pub const RTL: u32 = 1 << 21;
    pub const BASELINE: u32 = 1 << 22;
    pub const MARGIN: u32 = 1 << 23;
    pub const BOX: u32 = 1 << 24;
    pub const SHARE_W: u32 = 1 << 25;
    pub const SHARE_H: u32 = 1 << 26;
    pub const FLEX_W: u32 = 1 << 27;
    pub const FLEX_H: u32 = 1 << 28;
    pub const LIMIT_W: u32 = 1 << 29;
    pub const LIMIT_H: u32 = 1 << 30;
    pub const BARE_SEARCH: u32 = 1 << 31;
    pub const DERIVED: u32 =
        BASELINE | MARGIN | BOX | SHARE_W | SHARE_H | FLEX_W | FLEX_H | LIMIT_W | LIMIT_H;
}

#[derive(Clone, Copy, Debug)]
pub struct LayoutStyle {
    pub flags: u32,
    pub align: AlignCode,
    pub align_self: AlignCode,
    pub justify: Justify,
    pub columns: u8,
    pub width: f64,
    pub height: f64,
    pub min_width: f64,
    pub max_width: f64,
    pub min_height: f64,
    pub max_height: f64,
    pub padding: Insets,
    pub margin: Insets,
    pub width_share: f64,
    pub height_share: f64,
    pub spacing: f64,
    pub grow: f64,
    pub aspect: f64,
    pub priority: f64,
    pub row_spacing: f64,
    pub min_cell_width: f64,
    pub cell_height: f64,
    pub first_line_indent: f64,
    pub leaf: Size,
}

const WORDS: usize = 27;

impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            flags: 0,
            align: AlignCode::NONE,
            align_self: AlignCode::NONE,
            justify: Justify::Center,
            columns: 2,
            width: NONE,
            height: NONE,
            min_width: NONE,
            max_width: NONE,
            min_height: NONE,
            max_height: NONE,
            padding: Insets::default(),
            margin: Insets::default(),
            width_share: NONE,
            height_share: NONE,
            spacing: NONE,
            grow: 0.0,
            aspect: NONE,
            priority: 0.0,
            row_spacing: NONE,
            min_cell_width: 0.0,
            cell_height: 0.0,
            first_line_indent: 0.0,
            leaf: Size::default(),
        }
    }
}

impl PartialEq for LayoutStyle {
    fn eq(&self, other: &Self) -> bool {
        self.words() == other.words()
    }
}

impl LayoutStyle {
    #[inline(always)]
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    fn set(&mut self, flag: u32, on: bool) {
        if on { self.flags |= flag } else { self.flags &= !flag }
    }

    pub fn set_flag(&mut self, flag: u32, on: bool) {
        self.set(flag & !flag::DERIVED, on);
    }

    pub fn parent_change(&self, next: &Self, vertical_parent: bool) -> super::tree::ParentChange {
        use super::tree::ParentChange;
        let differs = |a: f64, b: f64| a != b && !(a.is_nan() && b.is_nan());
        let flags = self.flags ^ next.flags;
        if flags & flag::HIDDEN != 0 {
            return ParentChange::Visibility;
        }
        let read_above = flags & (flag::MASK | flag::FRACTIONAL | flag::COUNTER) != 0
            || self.align_self != next.align_self
            || self.margin != next.margin
            || differs(self.grow, next.grow)
            || differs(self.priority, next.priority)
            || differs(self.max_width, next.max_width)
            || differs(self.max_height, next.max_height)
            || differs(self.width, next.width)
            || differs(self.width_share, next.width_share)
            || differs(self.height, next.height)
            || differs(self.height_share, next.height_share)
            || differs(self.min_height, next.min_height)
            || !vertical_parent && differs(self.min_width, next.min_width);
        if read_above { ParentChange::Placement } else { ParentChange::None }
    }

    fn words(&self) -> [u64; WORDS] {
        let codes = [self.align.0, self.align_self.0, self.justify as u8, self.columns];
        let bits = |v: f64| if v.is_nan() { u64::MAX } else { v.to_bits() };
        [
            self.flags as u64 | (u32::from_le_bytes(codes) as u64) << 32,
            bits(self.width),
            bits(self.height),
            bits(self.min_width),
            bits(self.max_width),
            bits(self.min_height),
            bits(self.max_height),
            bits(self.padding.top),
            bits(self.padding.leading),
            bits(self.padding.bottom),
            bits(self.padding.trailing),
            bits(self.margin.top),
            bits(self.margin.leading),
            bits(self.margin.bottom),
            bits(self.margin.trailing),
            bits(self.width_share),
            bits(self.height_share),
            bits(self.spacing),
            bits(self.grow),
            bits(self.aspect),
            bits(self.priority),
            bits(self.row_spacing),
            bits(self.min_cell_width),
            bits(self.cell_height),
            bits(self.first_line_indent),
            bits(self.leaf.width),
            bits(self.leaf.height),
        ]
    }

    #[inline(always)]
    pub(crate) fn handles(key: u16) -> bool {
        matches!(
            key,
            key::SPACING
                | key::ALIGN
                | key::PADDING
                | key::PADDING_H
                | key::PADDING_V
                | key::PADDING_TOP
                | key::PADDING_BOTTOM
                | key::PADDING_LEADING
                | key::PADDING_TRAILING
                | key::WIDTH
                | key::HEIGHT
                | key::MIN_WIDTH
                | key::MAX_WIDTH
                | key::MIN_HEIGHT
                | key::MAX_HEIGHT
                | key::GROW
                | key::COLUMNS
                | key::ROW_SPACING
                | key::MIN_CELL_WIDTH
                | key::CELL_HEIGHT
                | key::HIDDEN
                | key::ASPECT
                | key::PRIORITY
                | key::JUSTIFY
                | key::ANCHOR
                | key::MASK_CONTENT
                | key::COMPACT
                | key::PIXEL_CENTER
                | key::MARGIN
                | key::MARGIN_H
                | key::MARGIN_V
                | key::MARGIN_TOP
                | key::MARGIN_BOTTOM
                | key::MARGIN_LEADING
                | key::MARGIN_TRAILING
                | key::ALIGN_SELF
                | key::COUNTER
                | key::TRUNCATION
                | key::SCENE3D
                | key::NODE3D
                | key::PANEL3D
                | key::CEIL_SHARES
                | key::PAGER
                | key::FIRST_LINE_INDENT
                | key::PIXEL_SNAP
                | key::LAYOUT_DIRECTION
                | key::ALIGNS_OVERFLOW
        )
    }

    pub fn apply(&mut self, key: u16, v: Input) -> bool {
        match key {
            key::SPACING => self.spacing = v.finite(),
            key::ALIGN => self.align = AlignCode::new(v),
            key::PADDING => self.padding = Insets::all(v.or_zero()),
            key::PADDING_H => {
                self.padding.leading = v.or_zero();
                self.padding.trailing = self.padding.leading;
            }
            key::PADDING_V => {
                self.padding.top = v.or_zero();
                self.padding.bottom = self.padding.top;
            }
            key::PADDING_TOP => self.padding.top = v.or_zero(),
            key::PADDING_BOTTOM => self.padding.bottom = v.or_zero(),
            key::PADDING_LEADING => self.padding.leading = v.or_zero(),
            key::PADDING_TRAILING => self.padding.trailing = v.or_zero(),
            key::WIDTH => {
                self.width_share = v.percent();
                self.width = if self.width_share.is_nan() { v.length() } else { NONE };
            }
            key::HEIGHT => {
                self.height_share = v.percent();
                self.height = if self.height_share.is_nan() { v.length() } else { NONE };
            }
            key::MIN_WIDTH => self.min_width = v.length(),
            key::MAX_WIDTH => self.max_width = v.length(),
            key::MIN_HEIGHT => self.min_height = v.length(),
            key::MAX_HEIGHT => self.max_height = v.length(),
            key::GROW => self.grow = or(v.finite(), v.truthy() as u8 as f64),
            key::COLUMNS => {
                self.columns = v.int().unwrap_or(2).clamp(1, 64) as u8;
                self.set(flag::GRID, true);
            }
            key::ROW_SPACING => self.row_spacing = v.finite(),
            key::MIN_CELL_WIDTH => {
                self.min_cell_width = max(0.0, v.or_zero());
                self.set(flag::GRID, true);
            }
            key::CELL_HEIGHT => self.cell_height = max(0.0, v.or_zero()),
            key::HIDDEN => self.set(flag::HIDDEN, v.truthy()),
            key::ASPECT => self.aspect = v.finite(),
            key::PRIORITY => self.priority = v.or_zero(),
            key::JUSTIFY => {
                self.justify = match v.text().unwrap_or("") {
                    "start" | "top" | "leading" => Justify::Start,
                    "spaceBetween" => Justify::SpaceBetween,
                    "end" | "bottom" | "trailing" => Justify::End,
                    "center" => Justify::CenterNamed,
                    _ => Justify::Center,
                }
            }
            key::ANCHOR => self.set(flag::ANCHOR_BOTTOM, v.text() == Some("bottom")),
            key::MASK_CONTENT => self.set(flag::MASK, v.truthy()),
            key::COMPACT => self.set(flag::COMPACT, v.truthy()),
            key::PIXEL_CENTER => {
                self.set(flag::PIXEL_CENTER, v.truthy());
                self.set(flag::ROUND_CENTER, v.text() == Some("round"));
                self.set(flag::ROUND_CENTER_X, v.text() == Some("roundX"));
                self.set(flag::PIXEL_SHARES, v.text() == Some("shares"));
            }
            key::MARGIN => self.margin = Insets::all(v.or_zero()),
            key::MARGIN_H => {
                self.margin.leading = v.or_zero();
                self.margin.trailing = self.margin.leading;
            }
            key::MARGIN_V => {
                self.margin.top = v.or_zero();
                self.margin.bottom = self.margin.top;
            }
            key::MARGIN_TOP => self.margin.top = v.or_zero(),
            key::MARGIN_BOTTOM => self.margin.bottom = v.or_zero(),
            key::MARGIN_LEADING => self.margin.leading = v.or_zero(),
            key::MARGIN_TRAILING => self.margin.trailing = v.or_zero(),
            key::ALIGN_SELF => {
                self.align_self = match v {
                    Input::Text(_) => AlignCode::new(v),
                    _ => AlignCode::NONE,
                }
            }
            key::COUNTER => self.set(flag::COUNTER, v.truthy()),
            key::TRUNCATION => self.set(flag::BALANCE, v.text() == Some("balance")),
            key::SCENE3D => self.set(flag::SCENE3D, v != Input::Null),
            key::NODE3D => self.set(flag::NODE3D, v != Input::Null),
            key::PANEL3D => self.set(flag::PANEL3D, v != Input::Null),
            key::CEIL_SHARES => self.set(flag::CEIL_SHARES, v.truthy()),
            key::PAGER => self.set(flag::PAGER, v.truthy()),
            key::FIRST_LINE_INDENT => self.first_line_indent = max(0.0, v.or_zero()),
            key::PIXEL_SNAP => self.set(flag::FRACTIONAL, v == Input::Bool(false)),
            key::LAYOUT_DIRECTION => {
                let direction = direction(v.text().unwrap_or(""));
                self.set(flag::LTR, direction == 1);
                self.set(flag::RTL, direction == 2);
            }
            key::ALIGNS_OVERFLOW => self.set(flag::OVERFLOW, v.truthy()),
            _ => return false,
        }
        true
    }

    pub(super) fn derived(mut self) -> Self {
        let margin = self.margin != Insets::default();
        let infinite = |a: f64, b: f64| a == f64::INFINITY || b == f64::INFINITY;
        self.set(flag::BASELINE, self.align.baseline());
        self.set(flag::MARGIN, margin);
        self.set(flag::BOX, margin || !self.width_share.is_nan() || !self.height_share.is_nan());
        self.set(flag::SHARE_W, self.width_share < 1.0);
        self.set(flag::SHARE_H, self.height_share < 1.0);
        self.set(flag::FLEX_W, self.grow > 0.0 || infinite(self.width, self.max_width));
        self.set(flag::FLEX_H, self.grow > 0.0 || infinite(self.height, self.max_height));
        self.set(
            flag::LIMIT_W,
            self.width.is_finite() || !self.width_share.is_nan() || !self.max_width.is_nan(),
        );
        self.set(
            flag::LIMIT_H,
            self.height.is_finite() || !self.height_share.is_nan() || !self.max_height.is_nan(),
        );
        self
    }

    #[inline(always)]
    pub fn boxed(&self) -> bool {
        self.has(flag::BOX)
    }

    #[inline(always)]
    pub fn accepts_width_range(&self, text: bool) -> bool {
        self.width.is_nan()
            && self.max_width.is_nan()
            && self.aspect.is_nan()
            && if text {
                !self.boxed()
            } else {
                self.width_share.is_nan() && self.height_share.is_nan()
            }
    }

    pub fn height_free(&self) -> bool {
        self.height.is_nan() && self.max_height.is_nan() && !self.has(flag::BOX | flag::COUNTER)
    }

    pub fn reuses_text_width(&self) -> bool {
        !self.has(flag::COUNTER) && self.first_line_indent == 0.0
    }

    pub fn natural_text(&self) -> bool {
        self.width.is_nan() && self.max_width.is_nan() && !self.boxed() && self.reuses_text_width()
    }

    pub fn fills_column(&self) -> bool {
        self.width.is_nan() && or(self.width_share, 1.0) >= 1.0
    }

    pub fn fills_box(&self) -> bool {
        self.max_width == f64::INFINITY
            && self.max_height == f64::INFINITY
            && self.width.is_nan()
            && self.height.is_nan()
            && self.aspect.is_nan()
            && !self.boxed()
    }
}

const VACANT: u32 = u32::MAX;

#[derive(Default)]
pub struct StyleTable {
    styles: Vec<LayoutStyle>,
    words: Vec<[u64; WORDS]>,
    uses: Vec<u32>,
    hashes: Vec<u64>,
    buckets: Vec<u32>,
    free: Vec<u32>,
    default_id: Option<u32>,
    fractional: bool,
}

impl StyleTable {
    #[inline(always)]
    pub fn get(&self, id: u32) -> &LayoutStyle {
        &self.styles[id as usize]
    }

    pub fn len(&self) -> usize {
        self.styles.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub fn is_default(&self, id: u32) -> bool {
        self.default_id == Some(id)
    }

    #[inline(always)]
    pub fn has_fractional(&self) -> bool {
        self.fractional
    }

    pub fn retain(&mut self, id: u32) -> u32 {
        self.uses[id as usize] += 1;
        id
    }

    pub fn intern_default(&mut self) -> u32 {
        if let Some(id) = self.default_id {
            return self.retain(id);
        }
        let id = self.intern_derived(LayoutStyle::default());
        self.default_id = Some(id);
        id
    }

    pub fn intern(&mut self, style: LayoutStyle) -> u32 {
        self.intern_derived(style.derived())
    }

    pub fn intern_derived(&mut self, style: LayoutStyle) -> u32 {
        let words = style.words();
        let mut hasher = WordHasher::default();
        for word in words {
            hasher.write_u64(word);
        }
        let hash = hasher.finish();
        if (self.len() + 1) * 4 > self.buckets.len() * 3 {
            self.grow();
        }
        let mask = self.buckets.len() - 1;
        let mut at = hash as usize & mask;
        while self.buckets[at] != VACANT {
            let id = self.buckets[at];
            if self.hashes[id as usize] == hash && self.words[id as usize] == words {
                return self.retain(id);
            }
            at = (at + 1) & mask;
        }
        self.fractional |= style.has(flag::FRACTIONAL);
        let id = match self.free.pop() {
            Some(id) => {
                self.styles[id as usize] = style;
                self.words[id as usize] = words;
                self.uses[id as usize] = 1;
                self.hashes[id as usize] = hash;
                id
            }
            None => {
                self.styles.push(style);
                self.words.push(words);
                self.uses.push(1);
                self.hashes.push(hash);
                self.styles.len() as u32 - 1
            }
        };
        self.buckets[at] = id;
        id
    }

    pub fn release(&mut self, id: u32) {
        let uses = &mut self.uses[id as usize];
        *uses -= 1;
        if *uses != 0 {
            return;
        }
        if self.default_id == Some(id) {
            self.default_id = None;
        }
        let mask = self.buckets.len() - 1;
        let mut hole = self.hashes[id as usize] as usize & mask;
        while self.buckets[hole] != id {
            hole = (hole + 1) & mask;
        }
        let mut at = (hole + 1) & mask;
        while self.buckets[at] != VACANT {
            let home = self.hashes[self.buckets[at] as usize] as usize & mask;
            if at.wrapping_sub(home) & mask >= at.wrapping_sub(hole) & mask {
                self.buckets[hole] = self.buckets[at];
                hole = at;
            }
            at = (at + 1) & mask;
        }
        self.buckets[hole] = VACANT;
        self.free.push(id);
    }

    fn grow(&mut self) {
        let size = (self.buckets.len() * 2).max(16);
        self.buckets.clear();
        self.buckets.resize(size, VACANT);
        for id in 0..self.styles.len() {
            if self.uses[id] == 0 {
                continue;
            }
            let mut at = self.hashes[id] as usize & (size - 1);
            while self.buckets[at] != VACANT {
                at = (at + 1) & (size - 1);
            }
            self.buckets[at] = id as u32;
        }
    }
}
