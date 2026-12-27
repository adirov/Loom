use crate::scroll::ControlRect;
use loom_runtime::controls::{
    Point,
    menu::{self, MenuEntry},
    menu_events::{self, MenuContext, MenuEvent, MenuRoute},
    popover,
    submenu::{self, Activation, Arm, Entry, Focus, Rows},
};

#[repr(C)]
pub struct Context {
    hover: bool,
    consume_outside: bool,
    blocks_parent: bool,
    window_keyboard: bool,
    in_menu: bool,
    side_panel: bool,
    parent_event: bool,
    routed: bool,
    expanded: bool,
    in_expanded: bool,
    top: bool,
}

#[repr(C)]
#[derive(Default)]
pub struct Route {
    pub action: u32,
    pub swallow: bool,
    pub interacted: bool,
    pub consume_token: bool,
}

pub fn event(code: u32) -> MenuEvent {
    use MenuEvent::*;
    match code {
        0 => LeftDown,
        1 => RightDown,
        2 => OtherDown,
        3 => LeftUp,
        4 => RightUp,
        5 => Moved,
        6 => Entered,
        7 => Exited,
        8 => Wheel,
        65536..=131071 => Key(code as u16),
        _ => Other,
    }
}

pub fn route(code: u32, c: Context, mut interacted: bool) -> Route {
    let mut consume_token = false;
    let decision = menu_events::route(
        event(code),
        MenuContext {
            hover: c.hover,
            consume_outside: c.consume_outside,
            blocks_parent: c.blocks_parent,
            window_keyboard: c.window_keyboard,
            in_menu: c.in_menu,
            side_panel: c.side_panel,
            parent_event: c.parent_event,
            routed: c.routed,
            expanded: c.expanded,
            in_expanded: c.in_expanded,
            top: c.top,
        },
        &mut interacted,
        || {
            consume_token = true;
            false
        },
    );
    let (action, swallow) = match decision {
        MenuRoute::Pass => (0, false),
        MenuRoute::Swallow => (1, true),
        MenuRoute::Key {
            swallow_if_unhandled,
        } => (2, swallow_if_unhandled),
        MenuRoute::OutsideDrag => (3, false),
        MenuRoute::Close { swallow } => (4, swallow),
        MenuRoute::CloseAsync => (5, false),
        MenuRoute::CloseUnanimated { swallow } => (6, swallow),
        MenuRoute::CheckHover { swallow } => (7, swallow),
    };
    Route {
        action,
        swallow,
        interacted,
        consume_token,
    }
}

pub fn monitor(same: bool, drag: bool, up: bool) -> u32 {
    let (swallow, remove) = menu_events::outside_monitor(same, drag, up);
    u32::from(swallow) + 2 * u32::from(remove)
}

fn entry(bits: u8) -> Entry {
    Entry {
        selectable: bits & 3 == 0,
        enabled: bits & 4 != 0,
        submenu: bits & 8 != 0,
        picks_with_submenu: bits & 16 != 0,
        hovers: bits & 32 != 0,
        ..Default::default()
    }
}

pub fn activate(bits: u8, mouse: bool) -> u32 {
    match submenu::activate(entry(bits), mouse) {
        Activation::Ignore => 0,
        Activation::Pick => 1,
        Activation::Submenu(Focus::Pointer) => 2,
        Activation::Submenu(Focus::Keyboard) => 3,
    }
}

fn index(row: isize) -> Option<usize> {
    row.try_into().ok()
}
fn output(row: Option<usize>) -> isize {
    row.map_or(-1, |i| i as isize)
}
pub fn arm(bits: u8, row: isize, current: isize, handles: bool) -> isize {
    match submenu::arm_entry(index(row), index(current), Some(entry(bits)), handles) {
        None => -2,
        Some(Arm::Cancel) => -1,
        Some(Arm::Schedule(i)) => i as isize,
    }
}

#[repr(C)]
pub struct Move {
    pub highlighted: isize,
    pub opening: isize,
    pub clear: bool,
    pub leave: bool,
}
impl Move {
    pub const NONE: Self = Self {
        highlighted: -1,
        opening: -1,
        clear: false,
        leave: false,
    };
}

pub fn pointer(
    hover_bits: u8,
    highlight_bits: u8,
    hovered: isize,
    highlighted: isize,
    selected: isize,
    child: isize,
) -> Move {
    let m = submenu::pointer_entries(
        Rows {
            hovered: index(hovered),
            highlighted: index(highlighted),
        },
        |i| {
            Some(entry(if i as isize == hovered {
                hover_bits
            } else {
                highlight_bits
            }))
        },
        index(selected),
        index(child),
    );
    Move {
        highlighted: output(m.highlighted),
        opening: output(m.opening),
        clear: m.clears_selection,
        leave: m.leaves_submenu,
    }
}

fn item(bits: u8) -> MenuEntry<'static> {
    MenuEntry {
        searchable: "",
        equivalent: "",
        enabled: bits & 4 != 0,
        separator: bits & 1 != 0,
        inert: bits & 2 != 0,
        submenu: bits & 8 != 0,
    }
}

pub fn step(rows: &[u8], selected: isize, forward: bool, wrap: bool) -> isize {
    let entries = rows.iter().copied().map(item).collect::<Vec<_>>();
    output(menu::step(&entries, index(selected), forward, wrap))
}

#[repr(C)]
#[derive(Default)]
pub struct Dimensions {
    width: f64,
    height: f64,
    scrolls: bool,
}

pub fn size(
    width: f64,
    height: f64,
    min: f64,
    max: f64,
    screen_width: f64,
    screen_height: f64,
    limits: &[f64],
) -> Dimensions {
    let (p, scrolls) = submenu::size(
        Point {
            x: width,
            y: height,
        },
        min,
        max,
        Point {
            x: screen_width,
            y: screen_height,
        },
        limits.iter().copied(),
    );
    Dimensions {
        width: p.x,
        height: p.y,
        scrolls,
    }
}

pub fn clip(rect: ControlRect, bounds: ControlRect) -> ControlRect {
    popover::clipped_anchor(rect.into(), bounds.into()).map_or_else(ControlRect::default, |f| {
        ControlRect {
            x: f.x,
            y: f.y,
            width: f.width,
            height: f.height,
        }
    })
}

use crate::{LoomBridgeAnswer, REFUSED_ANSWER, keep, with};
use loom_runtime::controls::{
    keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
    menu::{MenuAction, MenuKey, MenuKeyboard, MenuText, MenuTextUnavailable},
};

struct Search;

impl MenuText for Search {
    fn typed<'a>(&self, text: &'a str) -> Result<&'a str, MenuTextUnavailable> {
        Ok(text.trim_matches(|c: char| !c.is_alphanumeric()))
    }

    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable> {
        let query = query.to_lowercase();
        Ok(entries.iter().position(|e| {
            !e.separator
                && !e.inert
                && (!enabled_only || e.enabled)
                && e.searchable.trim().to_lowercase().starts_with(&query)
        }))
    }
}

#[repr(C)]
pub struct Key {
    state: u64,
    time: f64,
    selected: isize,
    hovered: isize,
    parent: isize,
    submenus: bool,
    rtl: bool,
    command: bool,
    repeated: bool,
    shortcut: bool,
    enter: bool,
}

#[repr(C)]
pub struct Action {
    state: LoomBridgeAnswer,
    row: isize,
    code: u8,
}

impl Action {
    pub const PASS: Self = Self {
        state: REFUSED_ANSWER,
        row: -1,
        code: 0,
    };
}

pub fn press(key: Key, text: &str, lengths: &[u32]) -> Option<Action> {
    let mut source = text;
    let mut lengths = lengths.iter().copied();
    let mut read = |n: u32| {
        let (value, tail) = source.split_at_checked(n as usize)?;
        source = tail;
        Some(value)
    };
    let name = read(lengths.next()?)?;
    let characters = read(lengths.next()?)?;
    let prefix = read(lengths.next()?)?;
    let mut entries = Vec::with_capacity(lengths.len() / 3);
    while let Some(bits) = lengths.next() {
        entries.push(MenuEntry {
            searchable: read(lengths.next()?)?,
            equivalent: read(lengths.next()?)?,
            ..item(bits.try_into().ok()?)
        });
    }
    if !source.is_empty() {
        return None;
    }
    let mut state = with::<MenuKeyboard, _>(key.state, Clone::clone)
        .unwrap_or_else(|| MenuKeyboard::new(key.submenus));
    let selected = index(key.selected);
    let action = if key.time.is_nan() {
        let modifiers = prefix.chars().fold(0, |flags, c| {
            flags
                | match c {
                    '⌃' => CONTROL,
                    '⌥' => OPTION,
                    '⇧' => SHIFT,
                    '⌘' => COMMAND,
                    _ => 0,
                }
        });
        state
            .press(
                &Search,
                MenuKey {
                    name,
                    characters,
                    flags: if key.command { COMMAND } else { 0 },
                    repeat: key.repeated,
                    return_flags: key.enter.then_some(modifiers),
                    shortcut: key.shortcut.then_some(""),
                },
                &entries,
                selected,
                index(key.hovered),
                index(key.parent),
                key.rtl,
            )
            .ok()?
    } else {
        state
            .type_text(&Search, characters, key.time, &entries, selected)
            .ok()?
    };
    let (code, row) = match action {
        MenuAction::Pass => (0, -1),
        MenuAction::Consume => (1, -1),
        MenuAction::Close => (2, -1),
        MenuAction::Back(row) => (3, row as isize),
        MenuAction::Activate(row) => (4, row as isize),
        MenuAction::Shortcut(_) => (5, -1),
        MenuAction::Search(row) => (6, output(row)),
        MenuAction::Select(row) => (7, output(row)),
    };
    Some(Action {
        code,
        row,
        state: keep(|_| 0, || Some(state)),
    })
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;
    #[test]
    fn keyboard_search_and_shortcuts_keep_value_semantics() {
        let input = |state, time| Key {
            state,
            time,
            selected: -1,
            hovered: -1,
            parent: -1,
            submenus: true,
            rtl: false,
            command: false,
            repeated: false,
            shortcut: false,
            enter: true,
        };
        let result = press(input(0, 1.), "éÉtéÉcole", &[0, 2, 0, 4, 5, 0, 4, 6, 0]).unwrap();
        assert_eq!((result.code, result.row), (6, 0));
        let next = press(
            input(result.state.id, 1.1),
            "cÉtéÉcole",
            &[0, 1, 0, 4, 5, 0, 4, 6, 0],
        )
        .unwrap();
        assert_eq!((next.code, next.row), (6, 1));
        let other = press(
            input(result.state.id, 1.1),
            "tÉtéÉcole",
            &[0, 1, 0, 4, 5, 0, 4, 6, 0],
        )
        .unwrap();
        assert_eq!((other.code, other.row), (6, 0));
        let enter = press(input(0, f64::NAN), "return⌘⌘↩", &[6, 0, 3, 4, 0, 6]).unwrap();
        assert_eq!((enter.code, enter.row), (4, 0));
        assert!(press(input(0, 0.), "é", &[0, 1, 0]).is_none());
        for action in [result, next, other, enter] {
            assert!(crate::free(action.state.id));
        }
    }
}

use loom_motion::{Point as MenuPoint, Rect as MenuRect, Size as MenuSize};

impl ControlRect {
    pub fn menu_rect(self) -> MenuRect {
        MenuRect::new(self.x, self.y, self.width, self.height)
    }
    pub fn menu_size(self) -> MenuSize {
        MenuSize {
            width: self.width,
            height: self.height,
        }
    }
    pub fn menu_point(self) -> MenuPoint {
        MenuPoint {
            x: self.x,
            y: self.y,
        }
    }
    pub fn optional(self) -> Option<MenuRect> {
        (!self.width.is_nan()).then(|| self.menu_rect())
    }
}

impl From<MenuRect> for ControlRect {
    fn from(r: MenuRect) -> Self {
        Self {
            x: r.origin.x,
            y: r.origin.y,
            width: r.size.width,
            height: r.size.height,
        }
    }
}

impl From<MenuPoint> for ControlRect {
    fn from(p: MenuPoint) -> Self {
        Self {
            x: p.x,
            y: p.y,
            ..Default::default()
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Identity {
    id: u64,
    title: u64,
    source: u64,
    flags: u8,
}
impl Identity {
    fn row(&self) -> Entry {
        Entry {
            id: (self.id != 0).then_some(self.id),
            source: (self.source != 0).then_some(self.source),
            title: self.title,
            ..entry(self.flags)
        }
    }
}

#[repr(C)]
pub struct Changes {
    dismiss: isize,
    child: isize,
    selected: isize,
    gained_selected: isize,
    gained_hovered: isize,
    clear_selection: bool,
    clear_hover: bool,
}
impl From<submenu::Update> for Changes {
    fn from(result: submenu::Update) -> Self {
        Self {
            dismiss: output(result.dismiss_from),
            child: output(result.child),
            selected: output(result.selected),
            gained_selected: output(result.gained_selected),
            gained_hovered: output(result.gained_hovered),
            clear_selection: result.clear_selection,
            clear_hover: result.clear_hover,
        }
    }
}
impl Default for Changes {
    fn default() -> Self {
        submenu::Update::default().into()
    }
}
pub fn changes(
    entries: &[Identity],
    previous: &[Identity],
    level: usize,
    child: isize,
    selected: isize,
    hovered: isize,
) -> Changes {
    let rows = |items: &[Identity]| items.iter().map(Identity::row).collect::<Vec<_>>();
    submenu::update(
        &rows(entries),
        &rows(previous),
        level,
        index(child),
        index(selected),
        index(hovered),
    )
    .into()
}

pub fn loading(
    row: isize,
    flags: u8,
    nonempty: bool,
    same_source: bool,
    has_source: bool,
    same_title: bool,
) -> bool {
    let load = submenu::Load {
        request: 1,
        row: 0,
        title: 1,
        source: has_source.then_some(1),
        keyboard_revision: 0,
    };
    let current = Entry {
        title: u64::from(same_title),
        source: if same_source { load.source } else { Some(2) },
        ..entry(flags)
    };
    row >= 0 && load.accept(&mut Some(1), &[current], nonempty)
}
pub fn focus(row: isize, revision: isize, now: isize, hovered: isize, selected: isize) -> u8 {
    let Some(row) = index(row) else {
        return 0;
    };
    let load = submenu::Load {
        request: 1,
        row,
        title: 0,
        source: None,
        keyboard_revision: revision as u64,
    };
    let mut ask_hover = false;
    let mut ask_selected = false;
    let next = load.focus(
        now as u64,
        || {
            ask_hover = hovered == -2;
            index(hovered)
        },
        || {
            ask_selected = selected == -2;
            index(selected)
        },
    );
    if ask_hover {
        3
    } else if ask_selected {
        4
    } else {
        match next {
            None => 0,
            Some(Focus::Pointer) => 1,
            Some(Focus::Keyboard) => 2,
        }
    }
}
pub fn dismiss(level: isize, count: isize, selected: isize, row: isize) -> isize {
    let mut parent = false;
    let mut selection = false;
    let answer = submenu::dismiss(
        index(level).unwrap_or(0),
        index(count).unwrap_or(0),
        || {
            selection = selected == -2;
            index(selected)
        },
        || {
            parent = row == -2;
            index(row)
        },
    );
    if parent {
        2
    } else if selection {
        3
    } else {
        answer.map_or(-1, isize::from)
    }
}
pub fn path(parents: &mut [i64], row: isize) -> usize {
    let Some(row) = index(row) else {
        return 0;
    };
    let Some((_, values)) = parents.split_last() else {
        return 0;
    };
    let levels = values
        .iter()
        .map(|&v| usize::try_from(v).ok())
        .collect::<Vec<_>>();
    let mut path = Vec::new();
    submenu::menu_path(&levels, row, &mut path);
    for (target, index) in parents.iter_mut().zip(&path) {
        *target = *index as i64;
    }
    path.len()
}

use loom_motion::{Preset, SpringCurve, TimingCurve};

fn bubble_spring() -> SpringCurve {
    SpringCurve::new(24.5, 0.84)
}

pub fn bubble_duration() -> f64 {
    static DURATION: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *DURATION.get_or_init(|| {
        let spring = bubble_spring();
        let mut time = 0.7;
        while time > 0. && spring.remaining(time).abs() <= 0.002 {
            time -= 1. / 120.;
        }
        (time + 1. / 120.).clamp(0.2, 0.7)
    })
}

pub fn frame_count(seconds: f64, count: usize) -> usize {
    if count > 0 {
        return count;
    }
    (seconds * 120.).ceil().clamp(1., 432_000.) as usize + 1
}

pub fn open(index: usize, count: usize) -> f64 {
    if index >= count.saturating_sub(1) {
        1.
    } else {
        1. - bubble_spring().remaining(index as f64 / (count - 1) as f64 * bubble_duration())
    }
}

pub fn opacity(openness: f64) -> f64 {
    let t = (openness / 0.35).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub fn pill(radius: f64, width: f64, height: f64) -> f64 {
    radius.max((width.min(height) / 2.).floor())
}

#[repr(C)]
#[derive(Default)]
pub struct Bubble {
    fraction: f64,
    scale: f64,
    opacity: f64,
    radius: f64,
}

pub fn bubble(open: f64, fraction: f64, scale: f64, pill: f64, radius: f64) -> Bubble {
    Bubble {
        fraction,
        scale: scale + (1. - scale) * open,
        opacity: opacity(open),
        radius: pill + (radius - pill) * open,
    }
}

pub fn frame(time: f64, scale: f64, radius: f64, width: f64, height: f64) -> Bubble {
    let duration = bubble_duration();
    if !(time < duration) {
        return Bubble {
            fraction: -1.,
            ..Bubble::default()
        };
    }
    let count = frame_count(duration, 0);
    let fraction = (time / duration).max(0.);
    let place = fraction * (count - 1) as f64;
    let i = (place as usize).min(count - 2);
    let a = open(i, count);
    bubble(
        a + (open(i + 1, count) - a) * (place - i as f64),
        fraction,
        scale,
        pill(radius, width, height),
        radius,
    )
}

pub fn fade(time: f64) -> f64 {
    if time < 0.2 {
        1. - TimingCurve::new(Preset::Default.control_points()).value(time / 0.2)
    } else {
        -1.
    }
}

pub fn unfold(fraction: f64, share: f64) -> f64 {
    if !(fraction < share) {
        return 1.;
    }
    let t = fraction / share - 1.;
    (1. - t * t).sqrt()
}

#[repr(C)]
#[derive(Default)]
pub struct Reveal {
    fraction: f64,
    rect: ControlRect,
    opacity: f64,
}

pub fn reveal(
    index: usize,
    count: usize,
    shape: ControlRect,
    leading: bool,
    upper: bool,
    custom: bool,
    sample: ControlRect,
) -> Reveal {
    let fraction = index as f64 / (count.max(2) - 1) as f64;
    let (x, y, opacity) = if custom {
        (sample.x, sample.y, sample.width)
    } else {
        (
            0.5 + 0.5 * unfold(fraction, 0.6),
            0.3 + 0.7 * unfold(fraction, 0.9),
            unfold(fraction, 0.3),
        )
    };
    let width = shape.width * x;
    let height = shape.height * y;
    let rect = ControlRect {
        x: if leading {
            shape.x
        } else {
            shape.x + shape.width - width
        },
        y: if upper {
            shape.y
        } else {
            shape.y + shape.height - height
        },
        width,
        height,
    };
    Reveal {
        fraction,
        rect,
        opacity,
    }
}

pub fn fade_band(position: f64, upper: bool, band: f64) -> ControlRect {
    let start = if upper { position } else { 1. - position };
    ControlRect {
        x: 0.5,
        y: start,
        width: 0.5,
        height: if upper { start + band } else { start - band },
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn layer_keyframes_match_sampled_bubbles() {
        let time = bubble_duration();
        assert!((time - 1. / 3.).abs() < 1e-10);
        let count = frame_count(time, 0);
        for i in 0..count - 1 {
            let f = i as f64 / (count - 1) as f64;
            let key = bubble(open(i, count), f, 0.42, 30., 12.);
            let drawn = frame(f * time, 0.42, 12., 200., 61.);
            assert!((key.scale - drawn.scale).abs() < 1e-10);
            assert!((key.radius - drawn.radius).abs() < 1e-10);
        }
        assert!(frame(time, 0.42, 12., 200., 61.).fraction < 0.);
        assert_eq!(open(count - 1, count), 1.);
    }
}

#[repr(C)]
#[derive(Default)]
pub struct HitRow {
    hovered: isize,
    highlighted: isize,
    stop: bool,
}

pub fn hit_row(
    row: isize,
    rect: ControlRect,
    x: f64,
    y: f64,
    highlight: bool,
    hovered: isize,
    highlighted: isize,
) -> HitRow {
    let hit = submenu::rows(&[entry(0)], Point { x, y }, highlight, |_| {
        Some(rect.into())
    });
    let hovered = if hovered < 0 && hit.hovered.is_some() {
        row
    } else {
        hovered
    };
    let highlighted = if highlighted < 0 && hit.highlighted.is_some() {
        row
    } else {
        highlighted
    };
    HitRow {
        hovered,
        highlighted,
        stop: hovered >= 0 && (!highlight || highlighted >= 0),
    }
}

pub fn match_index(rows: &[u8], kind: u8, selected: isize, repeat: bool, plain: bool) -> isize {
    let hits = rows.iter().enumerate().filter_map(|(i, &bits)| {
        let r = entry(bits);
        (r.selectable && bits & 64 != 0 && (r.enabled || kind == 0) && (kind < 3 || !r.submenu))
            .then_some(i)
    });
    if kind == 2 {
        return output(hits.last());
    }
    if let Some(i) = hits.into_iter().next() {
        return if repeat { -1 } else { i as isize };
    }
    if kind == 4
        && plain
        && let Some(&bits) = rows.get(selected as usize)
        && entry(bits).selectable
        && entry(bits).enabled
    {
        return selected;
    }
    -1
}
