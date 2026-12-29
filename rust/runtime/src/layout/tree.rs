use super::box_model::Size;
use super::style::{LayoutStyle, StyleTable, flag, max};
use crate::hashing::WordHasher;
use crate::model::Frame;
use std::hash::Hasher;

pub const NIL: u32 = u32::MAX;

macro_rules! kinds {
    ($($name:ident = $code:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Kind { $($name = $code),* }

        impl Kind {
            pub fn from_code(code: u8) -> Option<Self> {
                match code { $($code => Some(Kind::$name),)* _ => None }
            }
        }
    };
}

kinds! {
    VStack = 0, HStack = 1, ZStack = 2, Text = 3, Image = 4, Spacer = 5, Divider = 6, Button = 7,
    Toggle = 8, TextField = 9, Slider = 10, Progress = 11, Scroll = 12, List = 13, Grid = 14,
    Conditional = 15, ForEach = 16, Rect = 17, Circle = 18, Group = 19, Wrap = 20, Spinner = 21,
    StepSlider = 22, Media = 23, Scene3D = 24, Particles = 25, Segments = 26, Fits = 27, Bind = 28,
    Svg = 29, HScroll = 30, RadialProgress = 31, InfiniteProgress = 32, HList = 33, VoiceBlob = 34,
    PieChart = 35, SearchField = 36, TokenField = 37, FireTimer = 38, TimePicker = 39,
    ColorPicker = 41, CodeField = 42, Chart = 43, ChartPreview = 44, ChartLegend = 45,
    KeyEntry = 47, GlassWave = 48,
}

impl Kind {
    #[inline(always)]
    pub fn needs_layer(self, paints: impl FnOnce() -> bool) -> bool {
        match self {
            Kind::Spacer | Kind::Conditional | Kind::ForEach | Kind::Group | Kind::Bind => false,
            Kind::VStack | Kind::HStack | Kind::ZStack | Kind::List | Kind::HList | Kind::Grid
            | Kind::Wrap | Kind::Fits => paints(),
            _ => true,
        }
    }

    #[inline(always)]
    pub fn transparent(self) -> bool {
        matches!(self, Kind::Conditional | Kind::ForEach | Kind::Group | Kind::Bind)
    }

    pub fn row(self) -> bool {
        matches!(self, Kind::HStack | Kind::Button | Kind::HList)
    }

    pub fn is_input(self) -> bool {
        matches!(self, Kind::TextField | Kind::SearchField | Kind::TokenField | Kind::TimePicker | Kind::CodeField | Kind::KeyEntry)
    }

    fn scrolls_rows(self) -> bool {
        matches!(self, Kind::Scroll | Kind::HScroll | Kind::List | Kind::HList)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WidthRange {
    #[default]
    Exact,
    Narrower,
    IdealRow,
    IdealBox,
}

impl WidthRange {
    pub fn ideal(self) -> bool {
        matches!(self, WidthRange::IdealRow | WidthRange::IdealBox)
    }
}

pub mod bit {
    pub const MEASURED: u16 = 1;
    pub const WIDENED: u16 = 1 << 1;
    pub const NEEDS: u16 = 1 << 2;
    pub const BELOW: u16 = 1 << 3;
    pub const TOUCHED: u16 = 1 << 4;
    pub const MOVED: u16 = 1 << 5;
    pub const RTL: u16 = 1 << 6;
    pub const MIRRORED: u16 = 1 << 7;
    pub const DIRECTION: u16 = RTL | MIRRORED;
    pub const LAID: u16 = 1 << 8;
    pub const DEFERRED: u16 = 1 << 9;
    pub const HELD: u16 = 1 << 10;
    pub const LIVE: u16 = 1 << 11;
    pub const TEXT_STALE: u16 = 1 << 12;
    pub const PAINT: u16 = 1 << 13;
    pub const REACHED: u16 = 1 << 14;
    pub const ROAMS: u16 = 1 << 15;
    pub const PENDING: u16 = NEEDS | BELOW;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Span {
    pub start: u32,
    pub count: u32,
}

impl Span {
    #[inline(always)]
    pub fn at(self, index: usize) -> usize {
        self.start as usize + index
    }
    #[inline(always)]
    pub fn len(self) -> usize {
        self.count as usize
    }
    pub fn is_empty(self) -> bool {
        self.count == 0
    }
}

#[derive(Default)]
pub struct Lists {
    pub ids: Vec<u32>,
    free: [Vec<u32>; 32],
}

impl Lists {
    fn class(count: u32) -> usize {
        count.next_power_of_two().trailing_zeros() as usize
    }

    pub fn slice(&self, span: Span) -> &[u32] {
        &self.ids[span.at(0)..span.at(span.len())]
    }

    pub fn store(&mut self, span: &mut Span, ids: &[u32]) {
        let count = ids.len() as u32;
        if span.count == 0 || count == 0 || Self::class(span.count) != Self::class(count) {
            self.release(span);
            if count == 0 {
                return;
            }
            let class = Self::class(count);
            span.start = self.free[class].pop().unwrap_or_else(|| {
                let start = self.ids.len();
                self.ids.resize(start + (1 << class), NIL);
                start as u32
            });
        }
        span.count = count;
        self.ids[span.at(0)..span.at(span.len())].copy_from_slice(ids);
    }

    pub fn release(&mut self, span: &mut Span) {
        if span.count > 0 {
            self.free[Self::class(span.count)].push(span.start);
        }
        *span = Span::default();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub proposal: Size,
    pub answer: Size,
    pub frame: Frame,
    pub parent: u32,
    pub kids: Span,
    pub laid: Span,
    pub style: u32,
    pub memo: u32,
    pub scroll: u32,
    pub row: u32,
    pub name: u32,
    pub text_width: f32,
    pub stamp: u32,
    pub bits: u16,
    pub kind: Kind,
    pub range: WidthRange,
    pub choice: u16,
    pub only_moved: bool,
}

const _: () = assert!(size_of::<Node>() <= 128);

impl Node {
    #[inline(always)]
    pub fn has(&self, bits: u16) -> bool {
        self.bits & bits != 0
    }

    #[inline(always)]
    pub fn unmeasure(&mut self) {
        self.bits &= !(bit::MEASURED | bit::WIDENED);
        self.range = WidthRange::Exact;
        self.text_width = f32::NAN;
    }

    #[inline(always)]
    pub fn remembered(&mut self, proposal: Size, answer: Size, range: WidthRange) {
        self.proposal = proposal;
        self.answer = answer;
        self.range = range;
        self.bits |= bit::MEASURED;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Memo {
    pub count: u8,
    pub recalled: bool,
    pub range1: WidthRange,
    pub range2: WidthRange,
    pub floor: f32,
    pub text_width: f64,
    pub proposal1: Size,
    pub answer1: Size,
    pub proposal2: Size,
    pub answer2: Size,
}

pub const MEMO_OVERFLOWED: u8 = 3;

impl Default for Memo {
    fn default() -> Self {
        Self {
            count: 0,
            recalled: false,
            range1: WidthRange::Exact,
            range2: WidthRange::Exact,
            floor: f32::NAN,
            text_width: f64::NAN,
            proposal1: Size::default(),
            answer1: Size::default(),
            proposal2: Size::default(),
            answer2: Size::default(),
        }
    }
}

impl Memo {
    pub fn set_floor(&mut self, value: f64) {
        let rounded = value as f32;
        self.floor = if (rounded as f64) < value { rounded.next_up() } else { rounded };
    }

    pub fn push(&mut self, proposal: Size, answer: Size, range: WidthRange) {
        if self.count < 2
            || !self.range2.ideal()
            || self.range1.ideal()
            || self.proposal2.height != proposal.height
        {
            self.range2 = self.range1;
            self.proposal2 = self.proposal1;
            self.answer2 = self.answer1;
        }
        self.range1 = range;
        self.proposal1 = proposal;
        self.answer1 = answer;
        self.recalled = false;
        self.count = if self.count < 2 { self.count + 1 } else { MEMO_OVERFLOWED };
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SavedMeasures {
    pub proposals: [Size; 3],
    pub answers: [Size; 3],
    pub ranges: [WidthRange; 3],
    pub count: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Boundary {
    pub element: u32,
    pub saved: SavedMeasures,
}

const BOUNDARY_LIMIT: usize = 8192;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollState {
    pub inset_top: f64,
    pub inset_bottom: f64,
    pub content: Size,
    pub offset: Point,
    pub lead: f64,
    pub elastic: bool,
    pub loading_at_end: bool,
    pub anchor_shift: f64,
    pub sticks_to_bottom: bool,
    pub measures_pages: bool,
    pub value: f64,
    pub revealed: u32,
    pub revealed_width: f64,
    pub reveal_from: f64,
    pub target: u32,
    pub pager_offset: f64,
    pub pager_shift: f64,
    pub pager_shown: i32,
    pub pager_keep: i32,
    pub rows: u32,
}

pub const NO_REVEAL: u32 = u32::MAX;
pub const EMPTY_REVEAL: u32 = u32::MAX - 1;

impl Default for ScrollState {
    fn default() -> Self {
        Self {
            inset_top: 0.0,
            inset_bottom: 0.0,
            content: Size::default(),
            offset: Point::default(),
            lead: 0.0,
            elastic: false,
            loading_at_end: false,
            anchor_shift: 0.,
            sticks_to_bottom: true,
            measures_pages: false,
            value: 0.0,
            revealed: NO_REVEAL,
            revealed_width: 0.0,
            reveal_from: f64::NAN,
            target: EMPTY_REVEAL,
            pager_offset: 0.0,
            pager_shift: 0.0,
            pager_shown: -1,
            pager_keep: -1,
            rows: NIL,
        }
    }
}

struct Slab<T> {
    items: Vec<T>,
    free: Vec<u32>,
}

impl<T> Default for Slab<T> {
    fn default() -> Self {
        Self { items: Vec::new(), free: Vec::new() }
    }
}

impl<T> Slab<T> {
    fn insert(&mut self, item: T) -> u32 {
        match self.free.pop() {
            Some(at) => {
                self.items[at as usize] = item;
                at
            }
            None => {
                self.items.push(item);
                self.items.len() as u32 - 1
            }
        }
    }
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub lists: Lists,
    pub styles: StyleTable,
    memos: Slab<Memo>,
    scrolls: Slab<ScrollState>,
    rows: Slab<super::rows::Rows>,
    free: Vec<u32>,
    retired: Vec<u32>,
    pub root: u32,
    pub boundaries: Vec<Boundary>,
    pub held: Vec<u32>,
    epoch: u32,
    accepted: Accepted,
    scratch: Vec<u32>,
    shape: u64,
    pub(crate) has_reached: bool,
    no_bounds: bool,
}

#[derive(Clone, Copy)]
struct Accepted {
    epoch: u32,
    parent: u32,
    via: u32,
    first: u32,
}

impl Default for Accepted {
    fn default() -> Self {
        Self { epoch: 0, parent: NIL, via: NIL, first: NIL }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParentChange {
    #[default]
    None,
    Placement,
    Visibility,
}

impl ParentChange {
    pub fn record(&mut self, key: u16, vertical_parent: bool) {
        use super::style::key::*;
        match key {
            HIDDEN => *self = ParentChange::Visibility,
            ALIGN_SELF | GROW | PRIORITY | MAX_WIDTH | MAX_HEIGHT | MARGIN..=MARGIN_TRAILING
            | WIDTH | HEIGHT | MIN_HEIGHT | MASK_CONTENT | PIXEL_SNAP | COUNTER
                if *self == ParentChange::None =>
            {
                *self = ParentChange::Placement
            }
            MIN_WIDTH if !vertical_parent && *self == ParentChange::None => {
                *self = ParentChange::Placement
            }
            _ => {}
        }
    }
}

impl Tree {
    pub fn new() -> Self {
        Self { root: NIL, ..Self::default() }
    }

    #[inline(always)]
    pub fn n(&self, e: u32) -> &Node {
        &self.nodes[e as usize]
    }

    #[inline(always)]
    pub fn m(&mut self, e: u32) -> &mut Node {
        &mut self.nodes[e as usize]
    }

    #[inline(always)]
    pub fn style(&self, e: u32) -> &LayoutStyle {
        self.styles.get(self.nodes[e as usize].style)
    }

    pub fn create(&mut self, kind: Kind, style: LayoutStyle) -> u32 {
        let style = self.styles.intern(style);
        self.create_with_style(kind, style)
    }

    pub fn create_default(&mut self, kind: Kind) -> u32 {
        let style = self.styles.intern_default();
        self.create_with_style(kind, style)
    }

    fn create_with_style(&mut self, kind: Kind, style: u32) -> u32 {
        let node = Node {
            proposal: Size::default(),
            answer: Size::default(),
            frame: Frame::default(),
            parent: NIL,
            kids: Span::default(),
            laid: Span::default(),
            style,
            memo: NIL,
            scroll: NIL,
            row: NIL,
            name: NIL,
            text_width: f32::NAN,
            stamp: 0,
            bits: bit::PENDING | bit::TOUCHED | bit::LIVE,
            kind,
            range: WidthRange::Exact,
            choice: 0,
            only_moved: false,
        };
        match self.free.pop() {
            Some(id) => {
                self.nodes[id as usize] = node;
                id
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() as u32 - 1
            }
        }
    }

    pub fn is_live(&self, e: u32) -> bool {
        self.nodes.get(e as usize).is_some_and(|n| n.has(bit::LIVE))
    }

    pub fn live_count(&self) -> usize {
        self.nodes.len() - self.free.len() - self.retired.len()
    }

    #[inline]
    fn retire_node(&mut self, e: u32, stack: &mut Vec<u32>) {
        let node = &mut self.nodes[e as usize];
        let mut kids = node.kids;
        let mut laid = node.laid;
        let style = node.style;
        let memo = node.memo;
        let scroll = node.scroll;
        node.kids = Span::default();
        node.laid = Span::default();
        node.memo = NIL;
        node.scroll = NIL;
        node.parent = NIL;
        node.bits = 0;
        if !kids.is_empty() {
            stack.extend_from_slice(self.lists.slice(kids));
            self.lists.release(&mut kids);
        }
        if !laid.is_empty() {
            self.lists.release(&mut laid);
        }
        self.styles.release(style);
        if memo != NIL {
            self.memos.free.push(memo);
        }
        if scroll != NIL {
            let rows = self.scrolls.items[scroll as usize].rows;
            if rows != NIL {
                self.rows.items[rows as usize] = Default::default();
                self.rows.free.push(rows);
            }
            self.scrolls.free.push(scroll);
        }
        self.retired.push(e);
    }

    pub fn remove(&mut self, e: u32) {
        self.remove_batch(&[e]);
    }

    pub fn remove_batch(&mut self, elements: &[u32]) {
        let mut stack = std::mem::take(&mut self.scratch);
        stack.clear();
        for &root in elements {
            if !self.is_live(root) {
                continue;
            }
            self.retire_node(root, &mut stack);
            while let Some(e) = stack.pop() {
                if self.is_live(e) {
                    self.retire_node(e, &mut stack);
                }
            }
        }
        self.scratch = stack;
    }

    pub fn recycle(&mut self) {
        self.free.append(&mut self.retired);
    }

    pub fn set_style(&mut self, e: u32, style: LayoutStyle) {
        let id = self.styles.intern(style);
        let old = std::mem::replace(&mut self.m(e).style, id);
        self.styles.release(old);
    }

    #[inline(always)]
    pub(super) fn style_id(&self, e: u32) -> u32 {
        self.nodes[e as usize].style
    }

    #[inline(always)]
    pub(super) fn style_by_id(&self, id: u32) -> &LayoutStyle {
        self.styles.get(id)
    }

    #[inline(always)]
    pub(super) fn is_default_style(&self, e: u32) -> bool {
        self.styles.is_default(self.nodes[e as usize].style)
    }

    pub(super) fn intern_default_style(&mut self) -> u32 {
        self.styles.intern_default()
    }

    pub(super) fn intern_derived_style(&mut self, style: LayoutStyle) -> u32 {
        self.styles.intern_derived(style)
    }

    #[inline(always)]
    pub(super) fn retain_style_id(&mut self, id: u32) -> u32 {
        self.styles.retain(id)
    }

    pub(super) fn replace_style_id(&mut self, e: u32, id: u32) {
        let old = std::mem::replace(&mut self.m(e).style, id);
        self.styles.release(old);
    }

    pub(super) fn release_style_id(&mut self, id: u32) {
        self.styles.release(id);
    }

    pub fn set_children(&mut self, e: u32, children: &[u32]) {
        let mut span = self.n(e).kids;
        self.lists.store(&mut span, children);
        self.m(e).kids = span;
        for &child in children {
            let node = self.m(child);
            if node.parent != e {
                node.bits &= !bit::REACHED;
                node.only_moved = false;
                node.parent = e;
            }
        }
        self.forget_laid(e);
        self.forget_reach(e);
        self.reshape();
    }

    pub(super) fn attach_fresh_children(&mut self, e: u32, children: &[u32]) {
        let mut span = self.n(e).kids;
        self.lists.store(&mut span, children);
        self.m(e).kids = span;
        for &child in children {
            self.m(child).parent = e;
        }
    }

    pub(super) fn replace_list_children(&mut self, e: u32, children: &[u32], fresh: &[u32]) {
        let mut span = self.n(e).kids;
        self.lists.store(&mut span, children);
        self.m(e).kids = span;
        for &child in fresh {
            let node = self.m(child);
            node.bits &= !bit::REACHED;
            node.only_moved = false;
            node.parent = e;
        }
        self.forget_laid(e);
        self.forget_reach(e);
        self.reshape();
        self.mark(e, true, ParentChange::None);
    }

    pub(crate) fn shape(&self) -> u64 {
        self.shape
    }

    pub(super) fn reshape(&mut self) {
        self.shape = self.shape.wrapping_add(1);
    }

    pub fn children(&self, e: u32) -> &[u32] {
        self.lists.slice(self.n(e).kids)
    }

    #[inline(always)]
    pub fn id(&self, span: Span, index: usize) -> u32 {
        self.lists.ids[span.at(index)]
    }

    pub fn put(&mut self, e: u32, frame: Frame) {
        let node = self.n(e);
        if node.frame != frame {
            let only_moved = (node.has(bit::REACHED) || node.only_moved) && !node.kind.transparent() && super::engine::same_size(node.frame, frame);
            self.m(e).frame = frame;
            self.forget_reach(e);
            self.m(e).only_moved = only_moved;
            self.reshape();
        } else {
            self.m(e).frame = frame;
        }
    }

    pub fn choose(&mut self, fits: u32, choice: u16) {
        if self.n(fits).choice != choice {
            self.m(fits).choice = choice;
            self.forget_reach(fits);
            self.reshape();
        }
    }

    pub fn forget_reach(&mut self, e: u32) {
        if !self.has_reached {
            return;
        }
        let mut at = e;
        while at != NIL {
            let node = self.m(at);
            node.bits &= !bit::REACHED;
            node.only_moved = false;
            at = self.n(at).parent;
        }
    }

    pub fn forget_laid(&mut self, e: u32) {
        let mut at = e;
        loop {
            self.m(at).bits &= !bit::LAID;
            if at != e && !self.n(at).kind.transparent() {
                break;
            }
            at = self.n(at).parent;
            if at == NIL {
                break;
            }
        }
    }

    #[inline(always)]
    pub fn laid(&mut self, e: u32) -> Span {
        let node = self.n(e);
        if node.has(bit::LAID) { node.laid } else { self.build_laid(e) }
    }

    #[inline(never)]
    fn build_laid(&mut self, e: u32) -> Span {
        let mut ids = std::mem::take(&mut self.scratch);
        ids.clear();
        self.append_laid(e, &mut ids);
        let mut span = self.n(e).laid;
        self.lists.store(&mut span, &ids);
        let node = self.m(e);
        node.laid = span;
        node.bits |= bit::LAID;
        self.scratch = ids;
        span
    }

    fn nth_laid(&self, e: u32, left: &mut usize) -> Option<u32> {
        self.lists.slice(self.n(e).kids).iter().find_map(|&child| {
            if self.style(child).has(flag::HIDDEN) {
                None
            } else if self.n(child).kind.transparent() {
                self.nth_laid(child, left)
            } else if *left == 0 {
                Some(child)
            } else {
                *left -= 1;
                None
            }
        })
    }

    pub fn chosen(&self, fits: u32) -> u32 {
        self.nth_laid(fits, &mut (self.n(fits).choice as usize)).unwrap_or(NIL)
    }

    fn append_laid(&self, e: u32, ids: &mut Vec<u32>) {
        for &child in self.lists.slice(self.n(e).kids) {
            if self.style(child).has(flag::HIDDEN) {
                continue;
            }
            if self.n(child).kind.transparent() {
                self.append_laid(child, ids);
            } else {
                ids.push(child);
            }
        }
    }

    #[inline(always)]
    pub fn host(&self, e: u32) -> Option<u32> {
        let mut at = self.n(e).parent;
        while at != NIL {
            if !self.n(at).kind.transparent() {
                return Some(at);
            }
            at = self.n(at).parent;
        }
        None
    }

    pub fn host_kind(&self, e: u32) -> Option<Kind> {
        self.host(e).map(|h| self.n(h).kind)
    }

    pub fn topmost(&self, mut e: u32) -> u32 {
        while self.n(e).parent != NIL {
            e = self.n(e).parent;
        }
        e
    }

    pub fn memo(&self, e: u32) -> Option<&Memo> {
        self.memos.items.get(self.n(e).memo as usize)
    }

    pub fn memo_mut(&mut self, e: u32) -> Option<&mut Memo> {
        let at = self.n(e).memo as usize;
        self.memos.items.get_mut(at)
    }

    pub fn own_memo(&mut self, e: u32) -> &mut Memo {
        if self.n(e).memo == NIL {
            let memo = self.memos.insert(Memo::default());
            self.m(e).memo = memo;
        }
        let at = self.n(e).memo as usize;
        &mut self.memos.items[at]
    }

    pub fn scroll(&self, e: u32) -> Option<&ScrollState> {
        self.scrolls.items.get(self.n(e).scroll as usize)
    }

    pub fn own_scroll(&mut self, e: u32) -> &mut ScrollState {
        if self.n(e).scroll == NIL {
            let state = self.scrolls.insert(ScrollState::default());
            self.m(e).scroll = state;
        }
        let at = self.n(e).scroll as usize;
        &mut self.scrolls.items[at]
    }

    pub(crate) fn scroll_print(&self) -> u64 {
        let mut hasher = WordHasher::default();
        for state in &self.scrolls.items {
            let sides = [state.offset.x, state.offset.y, state.content.width, state.content.height, state.lead];
            sides.iter().for_each(|side| hasher.write_u64(side.to_bits()));
            hasher.write_u64((state.revealed as u64) << 1 | state.sticks_to_bottom as u64);
        }
        hasher.finish()
    }

    pub fn offset(&self, e: u32) -> Point {
        self.scroll(e).map_or(Point::default(), |s| s.offset)
    }

    pub fn content(&self, e: u32) -> Size {
        self.scroll(e).map_or(Size::default(), |s| s.content)
    }

    pub fn max_offset(&self, e: u32) -> f64 {
        max(0.0, self.content(e).height - self.n(e).frame.height)
    }

    pub(super) fn scroll_count(&self) -> usize {
        let Slab { items, free } = &self.scrolls;
        let live = items.iter().filter(|state| state.rows == NIL).count();
        live - free.iter().filter(|&&at| items[at as usize].rows == NIL).count()
    }

    pub fn anchors_bottom(&self, e: u32) -> bool {
        self.n(e).kind == Kind::Scroll && self.style(e).has(flag::ANCHOR_BOTTOM)
    }

    pub fn sticks_to_bottom(&self, e: u32) -> bool {
        self.anchors_bottom(e) && self.scroll(e).is_none_or(|s| s.sticks_to_bottom)
    }

    pub fn is_pager(&self, e: u32) -> bool {
        self.n(e).kind == Kind::HScroll && self.style(e).has(flag::PAGER)
    }

    pub fn is_lazy(&self, e: u32) -> bool {
        self.n(e).kind == Kind::ForEach && self.scroll(e).is_some_and(|s| s.rows != NIL)
    }

    pub(super) fn largest_rows(&mut self) -> Option<&mut super::rows::Rows> {
        self.rows.items.iter_mut().max_by_key(|rows| rows.elements.capacity())
    }

    pub fn make_lazy(&mut self, e: u32) -> &mut super::rows::Rows {
        if self.own_scroll(e).rows == NIL {
            let rows = self.rows.insert(Default::default());
            self.own_scroll(e).rows = rows;
        }
        self.rows_mut(e)
    }

    #[inline(always)]
    pub fn rows(&self, e: u32) -> &super::rows::Rows {
        let at = self.scrolls.items[self.n(e).scroll as usize].rows;
        &self.rows.items[at as usize]
    }

    #[inline(always)]
    pub fn rows_mut(&mut self, e: u32) -> &mut super::rows::Rows {
        let at = self.scrolls.items[self.n(e).scroll as usize].rows;
        &mut self.rows.items[at as usize]
    }

    pub fn realized(&mut self, list: u32, index: usize, row: u32) {
        let rows = self.rows_mut(list);
        if let Some(slot) = rows.elements.get_mut(index) {
            *slot = row;
        }
        if row != NIL {
            self.m(row).row = index as u32;
        }
    }

    pub fn edit_rows(&mut self, list: u32, at: usize, opens: bool) {
        let rows = self.rows_mut(list);
        let count = rows.count();
        if at > count || (!opens && at == count) {
            return;
        }
        let placed_offsets = rows.offsets.len() == count;
        if opens {
            rows.elements.insert(at, NIL);
            rows.heights.insert(at, 0.0);
            if placed_offsets {
                rows.offsets.insert(at, 0.0);
            }
        } else {
            rows.elements.remove(at);
            rows.heights.remove(at);
            if placed_offsets {
                rows.offsets.remove(at);
            }
        }
        rows.placed = false;
        rows.full_grid = false;
        rows.request_reflow(at, if opens { at } else { at.saturating_sub(1) }, true);
        for index in at..self.rows(list).count() {
            let row = self.rows(list).elements[index];
            if row != NIL {
                self.m(row).row = index as u32;
            }
        }
    }

    pub fn selected_page(&mut self, e: u32) -> usize {
        let value = self.scroll(e).map_or(0.0, |s| s.value);
        if value.is_nan() || value <= 0.0 {
            return 0;
        }
        Self::page_index(value, self.laid(e).len())
    }

    pub fn page_index(value: f64, count: usize) -> usize {
        (value as usize).min(count.saturating_sub(1))
    }

    pub fn page_attached(&mut self, e: u32, page: u32) -> bool {
        let pages = self.laid(e);
        if pages.is_empty() {
            return false;
        }
        let selected = self.selected_page(e);
        if self.id(pages, selected) == page {
            return true;
        }
        let keep = self.scroll(e).map_or(-1, |s| s.pager_keep);
        keep >= 0 && (keep as usize) < pages.len() && self.id(pages, keep as usize) == page
    }

    pub fn shows_page(&mut self, e: u32, page: u32) -> bool {
        if self.page_attached(e, page) {
            return true;
        }
        let shown = self.scroll(e).map_or(-1, |s| s.pager_shown);
        let pages = self.laid(e);
        shown >= 0 && (shown as usize) < pages.len() && self.id(pages, shown as usize) == page
    }

    pub fn hidden_page(&mut self, e: u32) -> Option<u32> {
        let mut page = None;
        let mut node = e;
        while let Some(host) = self.host(node) {
            if page.is_none()
                && self.is_pager(host)
                && !self.scroll(host).is_some_and(|s| s.measures_pages)
                && !self.shows_page(host, node)
            {
                page = Some(node);
            }
            node = host;
        }
        page
    }

    pub fn baseline_reachable(&mut self, e: u32) -> bool {
        let mut x = e;
        while let Some(q) = self.host(x) {
            match self.n(q).kind {
                Kind::HStack | Kind::HList | Kind::Button => {
                    if self.style(q).has(flag::BASELINE) {
                        return true;
                    }
                }
                Kind::VStack | Kind::ZStack | Kind::Group | Kind::List => {}
                Kind::Fits => {
                    let laid = self.laid(q);
                    let choice = self.n(q).choice as usize;
                    if choice >= laid.len() || self.id(laid, choice) != x {
                        return false;
                    }
                    x = q;
                    continue;
                }
                _ => return false,
            }
            let laid = self.laid(q);
            if laid.is_empty() || self.id(laid, 0) != x {
                return false;
            }
            x = q;
        }
        false
    }

    pub fn reads_baselines(&self, e: u32) -> bool {
        self.n(e).kind.row() && self.style(e).has(flag::BASELINE)
    }

    #[inline(always)]
    fn unmeasure(&mut self, e: u32) {
        let node = self.m(e);
        node.unmeasure();
        let memo = node.memo;
        if let Some(memo) = self.memos.items.get_mut(memo as usize) {
            memo.count = 0;
            memo.recalled = false;
        }
    }

    pub fn invalidate(&mut self, e: u32) {
        self.m(e).bits |= bit::NEEDS;
        self.invalidate_from(e);
    }

    pub fn invalidate_from(&mut self, e: u32) {
        let mut at = e;
        while at != NIL {
            self.unmeasure(at);
            self.m(at).bits |= bit::BELOW | bit::TOUCHED;
            at = self.n(at).parent;
        }
    }

    pub fn invalidate_subtree(&mut self, e: u32) {
        let mut stack = std::mem::take(&mut self.scratch);
        let base = stack.len();
        stack.push(e);
        while stack.len() > base {
            let Some(at) = stack.pop() else { break };
            self.unmeasure(at);
            self.m(at).bits |= bit::PENDING | bit::TOUCHED;
            stack.extend_from_slice(self.lists.slice(self.n(at).kids));
        }
        self.scratch = stack;
    }

    pub fn forget_measure(&mut self, e: u32) {
        self.unmeasure(e);
    }

    pub fn flag_above(&mut self, e: u32) {
        let mut at = self.n(e).parent;
        while at != NIL && !self.n(at).has(bit::BELOW) {
            self.m(at).bits |= bit::BELOW;
            at = self.n(at).parent;
        }
    }

    pub fn touch_to_root(&mut self, e: u32) {
        let mut at = e;
        while at != NIL {
            self.m(at).bits |= bit::TOUCHED;
            at = self.n(at).parent;
        }
    }

    #[inline(always)]
    pub fn touch(&mut self, e: u32) {
        self.m(e).bits |= bit::TOUCHED;
        let mut at = self.n(e).parent;
        while at != NIL {
            let node = self.m(at);
            if !node.kind.transparent() && node.has(bit::TOUCHED) {
                break;
            }
            node.bits |= bit::TOUCHED;
            at = node.parent;
        }
    }

    pub fn saved(&self, e: u32) -> Option<SavedMeasures> {
        let node = self.n(e);
        if !node.has(bit::MEASURED) {
            return None;
        }
        let mut saved = SavedMeasures { count: 1, ..Default::default() };
        saved.proposals[0] = node.proposal;
        saved.answers[0] = node.answer;
        saved.ranges[0] = node.range;
        let Some(memo) = self.memo(e).filter(|m| m.count > 0) else {
            return Some(saved);
        };
        if memo.count >= MEMO_OVERFLOWED {
            return None;
        }
        saved.proposals[1] = memo.proposal1;
        saved.answers[1] = memo.answer1;
        saved.ranges[1] = memo.range1;
        saved.count = 2;
        if memo.count > 1 {
            saved.proposals[2] = memo.proposal2;
            saved.answers[2] = memo.answer2;
            saved.ranges[2] = memo.range2;
            saved.count = 3;
        }
        Some(saved)
    }

    pub fn may_bound(&mut self, e: u32) -> bool {
        let node = *self.n(e);
        let style = self.style(e);
        if node.has(bit::NEEDS | bit::WIDENED)
            || node.kind.transparent()
            || style.has(flag::HIDDEN | flag::BOX)
            || node.kind == Kind::Fits
        {
            return false;
        }
        match self.host_kind(e) {
            Some(Kind::VStack | Kind::HStack | Kind::Button) => true,
            Some(Kind::ZStack) => !self.below_widened(e) || self.intrinsic(e, 0),
            _ => false,
        }
    }

    fn below_widened(&self, e: u32) -> bool {
        let mut at = self.host(e);
        for _ in 0..4 {
            match at {
                Some(z) if self.n(z).kind == Kind::ZStack => {
                    if self.n(z).has(bit::WIDENED) {
                        return true;
                    }
                    at = self.host(z);
                }
                _ => return false,
            }
        }
        false
    }

    pub fn intrinsic(&mut self, e: u32, depth: usize) -> bool {
        let style = self.style(e);
        if style.width.is_finite() && style.height.is_finite() {
            return !style.boxed();
        }
        if !style.width.is_nan()
            || !style.height.is_nan()
            || !style.max_width.is_nan()
            || !style.max_height.is_nan()
            || style.boxed()
        {
            return false;
        }
        match self.n(e).kind {
            Kind::Text => style.reuses_text_width(),
            Kind::Image
            | Kind::Toggle
            | Kind::Spinner
            | Kind::RadialProgress
            | Kind::InfiniteProgress
            | Kind::VoiceBlob
            | Kind::FireTimer
            | Kind::TimePicker
            | Kind::CodeField => true,
            Kind::ZStack if depth < 4 => {
                let kids = self.laid(e);
                (0..kids.len()).all(|i| {
                    let c = self.id(kids, i);
                    self.style(c).has(flag::MASK) || self.intrinsic(c, depth + 1)
                })
            }
            _ => false,
        }
    }

    pub fn begin_marks(&mut self) {
        self.begin_marks_with(true);
    }

    pub(super) fn begin_unbounded_marks(&mut self) {
        self.begin_marks_with(false);
    }

    fn begin_marks_with(&mut self, bounds: bool) {
        self.no_bounds = !bounds;
        if self.epoch >= u32::MAX >> 1 {
            self.epoch = 0;
            self.accepted = Accepted::default();
            for node in &mut self.nodes {
                node.stamp = 0;
            }
        }
        self.epoch += 1;
    }

    pub fn mark(&mut self, e: u32, layout: bool, parent_change: ParentChange) {
        let full = self.epoch << 1 | 1;
        if layout && !self.no_bounds && self.boundaries.len() < BOUNDARY_LIMIT {
            self.mark_layout(e, full, parent_change != ParentChange::None);
            self.m(e).bits |= bit::NEEDS;
            return;
        }
        if layout {
            self.m(e).bits |= bit::NEEDS;
        }
        let want = if layout { full } else { full & !1 };
        let mut at = e;
        while at != NIL {
            let stamp = self.n(at).stamp;
            if stamp == full || stamp == want {
                break;
            }
            if layout {
                self.unmeasure(at);
                self.m(at).bits |= bit::BELOW;
            }
            let node = self.m(at);
            node.bits |= bit::TOUCHED;
            node.stamp = want;
            at = node.parent;
        }
    }

    fn mark_layout(&mut self, e: u32, full: u32, mut skip: bool) {
        let mut x = e;
        loop {
            if self.n(x).stamp == full && !skip {
                return;
            }
            let saved = if !skip && self.may_bound(x) { self.saved(x) } else { None };
            self.unmeasure(x);
            let node = self.m(x);
            node.bits |= bit::BELOW | bit::TOUCHED;
            node.stamp = full;
            if self.n(x).has(bit::HELD) && !skip && !self.scrolled_inside(e, x) {
                return;
            }
            skip = false;
            let up = self.n(x).parent;
            if up == NIL {
                return;
            }
            if let Some(saved) = saved
                && self.accept_boundary(x, up, full)
            {
                self.boundaries.push(Boundary { element: x, saved });
                return;
            }
            x = up;
        }
    }

    fn scrolled_inside(&self, e: u32, container: u32) -> bool {
        let mut at = e;
        while at != NIL && at != container {
            if self.n(at).kind.scrolls_rows() {
                return true;
            }
            at = self.n(at).parent;
        }
        false
    }

    fn accept_boundary(&mut self, c: u32, above: u32, full: u32) -> bool {
        let cached = self.accepted.epoch == full;
        let mut y = above;
        let mut via = NIL;
        while self.n(y).kind.transparent() {
            if self.n(y).stamp == full {
                return false;
            }
            if cached && y == self.accepted.via {
                return self.boundary_allowed(c);
            }
            let up = self.n(y).parent;
            if up == NIL {
                return false;
            }
            self.m(y).bits |= bit::TOUCHED;
            via = y;
            y = up;
        }
        if cached && y == self.accepted.parent {
            return self.boundary_allowed(c);
        }
        let node = self.n(y);
        if node.has(bit::NEEDS) || !node.has(bit::MEASURED) || node.stamp == full {
            return false;
        }
        let laid = self.laid(y);
        let first = if laid.is_empty() { NIL } else { self.id(laid, 0) };
        if self.reads_baselines(y) || (first == c && self.baseline_reachable(y)) {
            return false;
        }
        self.accepted = Accepted {
            epoch: full,
            parent: y,
            via,
            first: if first == c { NIL } else { first },
        };
        let touched = full & !1;
        let mut at = y;
        while at != NIL {
            let node = self.m(at);
            if node.stamp == full || node.stamp == touched {
                break;
            }
            node.bits |= bit::TOUCHED;
            node.stamp = touched;
            at = node.parent;
        }
        true
    }

    fn boundary_allowed(&mut self, c: u32) -> bool {
        if c == self.accepted.first {
            let parent = self.accepted.parent;
            if parent != NIL && self.baseline_reachable(parent) {
                return false;
            }
            self.accepted.first = NIL;
        }
        true
    }

    pub fn end_marks(&mut self) {
        self.no_bounds = false;
        self.accepted = Accepted::default();
        if self.boundaries.len() > BOUNDARY_LIMIT {
            for boundary in std::mem::take(&mut self.boundaries) {
                if !self.is_live(boundary.element) {
                    continue;
                }
                let mut at = self.n(boundary.element).parent;
                while at != NIL {
                    self.unmeasure(at);
                    self.m(at).bits |= bit::BELOW;
                    at = self.n(at).parent;
                }
            }
        }
    }

    pub fn find(&mut self, e: u32, name: u32) -> Option<u32> {
        let laid = self.laid(e);
        for i in 0..laid.len() {
            let c = self.id(laid, i);
            if self.n(c).name == name {
                return Some(c);
            }
            if let Some(found) = self.find(c, name) {
                return Some(found);
            }
        }
        None
    }

    pub fn has_unbuilt_rows(&self, e: u32) -> bool {
        self.is_lazy(e) && self.n(e).kids.len() < self.rows(e).count()
            || self.children(e).iter().any(|&c| self.has_unbuilt_rows(c))
    }
}
