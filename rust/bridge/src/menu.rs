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
