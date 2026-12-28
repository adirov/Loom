use super::{Point, swift_max, swift_min};
use crate::model::Frame;

pub const OPEN_DELAY: f64 = 0.157;
pub const CLOSE_DELAY: f64 = 0.1;
pub const HOVER_DELAY: f64 = 0.5;
pub const WAY_REST: f64 = 0.3;
const WAY_SLACK: f64 = 8.;
const SCREEN_MARGIN: f64 = 200.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: Option<u64>,
    pub source: Option<u64>,
    pub title: u64,
    pub selectable: bool,
    pub enabled: bool,
    pub submenu: bool,
    pub picks_with_submenu: bool,
    pub hovers: bool,
}
impl Entry {
    fn opens(self, title: u64, source: Option<u64>) -> bool {
        self.submenu && self.source == source && (source.is_some() || self.title == title)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Pointer,
    Keyboard,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    Ignore,
    Pick,
    Submenu(Focus),
}
pub fn activate(entry: Entry, mouse: bool) -> Activation {
    if !entry.selectable || !entry.enabled {
        Activation::Ignore
    } else if entry.submenu && !(mouse && entry.picks_with_submenu) {
        Activation::Submenu(if mouse {
            Focus::Pointer
        } else {
            Focus::Keyboard
        })
    } else {
        Activation::Pick
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Load {
    pub request: u64,
    pub row: usize,
    pub title: u64,
    pub source: Option<u64>,
    pub keyboard_revision: u64,
}
impl Load {
    pub fn accept(self, pending: &mut Option<u64>, entries: &[Entry], nonempty: bool) -> bool {
        if *pending != Some(self.request) {
            return false;
        }
        *pending = None;
        nonempty
            && entries
                .get(self.row)
                .is_some_and(|e| e.opens(self.title, self.source))
    }
    pub fn focus(
        self,
        revision: u64,
        hovered: impl FnOnce() -> Option<usize>,
        selected: impl FnOnce() -> Option<usize>,
    ) -> Option<Focus> {
        if self.keyboard_revision == revision && hovered() == Some(self.row) {
            Some(Focus::Pointer)
        } else if selected() == Some(self.row) {
            Some(Focus::Keyboard)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Update {
    pub dismiss_from: Option<usize>,
    pub child: Option<usize>,
    pub selected: Option<usize>,
    pub gained_selected: Option<usize>,
    pub gained_hovered: Option<usize>,
    pub clear_selection: bool,
    pub clear_hover: bool,
}
pub fn update(
    entries: &[Entry],
    previous: &[Entry],
    index: usize,
    child: Option<usize>,
    selected: Option<usize>,
    hovered: Option<usize>,
) -> Update {
    if entries.is_empty() && index > 0 {
        return Update {
            dismiss_from: Some(index),
            ..Default::default()
        };
    }
    let moved = |row: usize| match previous.get(row).and_then(|e| e.id) {
        Some(id) => entries.iter().position(|e| e.id == Some(id)),
        None => Some(row),
    };
    let next_child = child.and_then(moved);
    let next_selection = selected.and_then(moved);
    let invalid_child = child.is_some_and(|old| {
        let pair = previous
            .get(old)
            .zip(next_child.and_then(|n| entries.get(n)));
        !pair.is_some_and(|(old, new)| new.enabled && new.opens(old.title, old.source))
    });
    let gained = |row: usize| {
        entries.get(row).is_some_and(|e| e.enabled && e.submenu)
            && !previous.get(row).is_some_and(|e| e.submenu)
    };
    Update {
        dismiss_from: invalid_child.then(|| index.saturating_add(1)),
        child: next_child,
        selected: next_selection,
        gained_selected: selected.filter(|&row| selected == next_selection && gained(row)),
        gained_hovered: hovered.filter(|&row| gained(row)),
        clear_selection: selected.is_some()
            && !next_selection
                .and_then(|row| entries.get(row))
                .is_some_and(|e| e.selectable),
        clear_hover: hovered.is_some_and(|row| row >= entries.len()),
    }
}
pub fn menu_path(parents: &[Option<usize>], row: usize, out: &mut Vec<usize>) {
    out.clear();
    out.push(row);
    out.extend(parents.iter().rev().map_while(|&p| p));
    out.reverse();
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    Cancel,
    Schedule(usize),
}
pub fn arm(
    row: Option<usize>,
    current: Option<usize>,
    entries: &[Entry],
    handles_hover: bool,
) -> Option<Arm> {
    arm_entry(
        row,
        current,
        row.and_then(|i| entries.get(i).copied()),
        handles_hover,
    )
}
pub fn arm_entry(
    row: Option<usize>,
    current: Option<usize>,
    entry: Option<Entry>,
    handles_hover: bool,
) -> Option<Arm> {
    if current == row {
        None
    } else if let Some(i) = row
        && handles_hover
        && entry.is_some_and(|e| e.hovers && e.selectable && e.enabled)
    {
        Some(Arm::Schedule(i))
    } else {
        Some(Arm::Cancel)
    }
}
pub fn dismiss(
    index: usize,
    count: usize,
    selection: impl FnOnce() -> Option<usize>,
    parent: impl FnOnce() -> Option<usize>,
) -> Option<bool> {
    (index > 0 && index < count).then(|| parent().is_some_and(|row| selection() == Some(row)))
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rows {
    pub hovered: Option<usize>,
    pub highlighted: Option<usize>,
}
pub fn rows(
    entries: &[Entry],
    at: Point,
    highlight: bool,
    mut rect: impl FnMut(usize) -> Option<Frame>,
) -> Rows {
    let mut found = Rows::default();
    for (i, e) in entries.iter().enumerate() {
        if !e.selectable {
            continue;
        }
        let Some(f) = rect(i) else {
            continue;
        };
        let contains = |dx: f64, dy: f64| {
            at.x >= f.x + dx
                && at.x < f.x + f.width - dx
                && at.y >= f.y + dy
                && at.y < f.y + f.height - dy
        };
        if found.hovered.is_none() && contains(0., 0.) {
            found.hovered = Some(i);
        }
        if highlight && found.highlighted.is_none() && contains(5., 1.) {
            found.highlighted = Some(i);
        }
        if found.hovered.is_some() && (!highlight || found.highlighted.is_some()) {
            break;
        }
    }
    found
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PointerMove {
    pub highlighted: Option<usize>,
    pub clears_selection: bool,
    pub leaves_submenu: bool,
    pub opening: Option<usize>,
}
pub fn pointer_move(
    rows: Rows,
    entries: &[Entry],
    selected: Option<usize>,
    child: Option<usize>,
) -> PointerMove {
    pointer_entries(rows, |i| entries.get(i).copied(), selected, child)
}
pub fn pointer_entries(
    rows: Rows,
    entry: impl Fn(usize) -> Option<Entry>,
    selected: Option<usize>,
    child: Option<usize>,
) -> PointerMove {
    let hovered = rows.hovered.filter(|row| Some(*row) != child);
    PointerMove {
        highlighted: rows
            .highlighted
            .filter(|&i| entry(i).is_some_and(|e| e.enabled)),
        clears_selection: selected.is_some() && hovered.is_some(),
        leaves_submenu: child.is_some() && child != rows.hovered,
        opening: hovered.filter(|&i| entry(i).is_some_and(|e| e.submenu && e.enabled)),
    }
}

/// The pointer on its way to an open submenu, inside the triangle between the
/// place where the way begins and the near side of the submenu.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    pub start: Option<Point>,
    pub share: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayStep {
    Off,
    Ahead,
    Idle,
}
impl Way {
    pub fn from(start: Point) -> Self {
        Self {
            start: Some(start),
            share: 0.,
        }
    }

    pub fn is_on(self) -> bool {
        self.share > 0.
    }

    pub fn step(&mut self, to: Point, menu: Frame) -> WayStep {
        let Some(start) = self.start else {
            return WayStep::Off;
        };
        let near = if start.x < menu.x + menu.width / 2. {
            menu.x
        } else {
            menu.x + menu.width
        };
        let share = (to.x - start.x) / (near - start.x);
        let edge = |y: f64| start.y + (y - start.y) * share;
        let (low, high) = (menu.y - WAY_SLACK, menu.y + menu.height + WAY_SLACK);
        if !(share > 0. && share <= 1. && (edge(low)..=edge(high)).contains(&to.y)) {
            self.share = 0.;
            return WayStep::Off;
        }
        if share > self.share {
            self.share = share;
            WayStep::Ahead
        } else {
            WayStep::Idle
        }
    }
}

pub fn width_limit(screen_width: f64, min_width: f64) -> Option<f64> {
    (screen_width.is_finite() && screen_width > 0.)
        .then(|| swift_max(min_width, screen_width - SCREEN_MARGIN))
}
pub fn size(
    natural: Point,
    min_width: f64,
    max_height: f64,
    screen: Point,
    limits: impl IntoIterator<Item = f64>,
) -> (Point, bool) {
    let limit = limits
        .into_iter()
        .filter(|v| *v > 0.)
        .fold(swift_min(max_height, screen.y - SCREEN_MARGIN), swift_min);
    let wanted = swift_max(min_width, natural.x);
    let width = width_limit(screen.x, min_width).map_or(wanted, |limit| swift_min(wanted, limit));
    (
        Point {
            x: width,
            y: swift_min(natural.y, limit),
        },
        natural.y > limit,
    )
}

#[derive(Clone, Debug)]
pub struct TreeEntry {
    pub row: Entry,
    pub loads_submenu: bool,
    pub children: std::ops::Range<usize>,
}
#[derive(Default)]
pub struct MenuTreeWalk {
    stack: Vec<std::ops::Range<usize>>,
    matched: Vec<usize>,
}
impl MenuTreeWalk {
    pub fn replace(
        &mut self,
        tree: &mut [TreeEntry],
        roots: std::ops::Range<usize>,
        source: u64,
        replacement: std::ops::Range<usize>,
    ) -> Option<bool> {
        tree.get(roots.clone())?;
        tree.get(replacement.clone())?;
        self.stack.clear();
        self.matched.clear();
        self.stack.push(roots);
        let mut left = tree.len();
        while let Some(range) = self.stack.last_mut() {
            let Some(i) = range.next() else {
                self.stack.pop();
                continue;
            };
            left = left.checked_sub(1)?;
            let e = tree.get(i)?;
            if e.row.source == Some(source) {
                self.matched.push(i);
            } else if !e.children.is_empty() {
                tree.get(e.children.clone())?;
                self.stack.push(e.children.clone());
            }
        }
        for &i in &self.matched {
            tree[i].children = replacement.clone();
            tree[i].row.submenu = !replacement.is_empty() || tree[i].loads_submenu;
        }
        Some(!self.matched.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(title: u64) -> Entry {
        Entry {
            title,
            enabled: true,
            selectable: true,
            ..Default::default()
        }
    }
    fn branch(title: u64) -> Entry {
        Entry {
            submenu: true,
            ..row(title)
        }
    }
    #[test]
    fn sizing_and_pointer_insets() {
        let screen = Point { x: 400., y: 300. };
        let (s, scroll) = size(Point { x: 50., y: 100. }, 100., 120., screen, [80., 0.]);
        assert!(scroll);
        assert_eq!(s, Point { x: 100., y: 80. });
        assert_eq!(
            rows(&[row(1)], Point { x: 4., y: 10. }, true, |_| Some(Frame {
                x: 0.,
                y: 0.,
                width: 50.,
                height: 100.
            })),
            Rows {
                hovered: Some(0),
                highlighted: None
            }
        );
    }
    #[test]
    fn a_menu_is_at_most_as_wide_as_the_screen_lets_it() {
        let wide = Point { x: 500., y: 40. };
        for (screen, limit) in [
            (900., Some(700.)),
            (350., Some(150.)),
            (250., Some(100.)),
            (0., None),
            (f64::INFINITY, None),
        ] {
            assert_eq!(width_limit(screen, 100.), limit);
            let screen = Point { x: screen, y: 900. };
            let (s, scroll) = size(wide, 100., 600., screen, []);
            assert_eq!(s.x, limit.map_or(500., |limit| limit.min(500.)));
            assert_eq!((s.y, scroll), (40., false));
        }
    }
    #[test]
    fn update_and_dismissal() {
        let leaf = Entry {
            hovers: true,
            source: Some(1),
            ..row(2)
        };
        let mut tree = [
            TreeEntry {
                row: branch(1),
                children: 1..2,
                loads_submenu: false,
            },
            TreeEntry {
                row: leaf,
                children: 0..0,
                loads_submenu: false,
            },
            TreeEntry {
                row: leaf,
                children: 0..0,
                loads_submenu: false,
            },
        ];
        assert_eq!(
            MenuTreeWalk::default().replace(&mut tree, 0..1, 1, 2..3),
            Some(true)
        );
        let entries = [tree[1].row];
        let plan = update(&entries, &[leaf], 1, None, Some(0), Some(0));
        assert_eq!(
            (plan.gained_selected, plan.gained_hovered),
            (Some(0), Some(0))
        );
        let replaced = update(&[leaf], &entries, 1, Some(0), Some(1), Some(1));
        assert_eq!(replaced.dismiss_from, Some(2));
        assert!(replaced.clear_selection && replaced.clear_hover);
        assert_eq!(
            update(&[], &entries, 1, Some(0), None, None).dismiss_from,
            Some(1)
        );
        let mut out = Vec::new();
        menu_path(&[None, Some(2), Some(1)], 0, &mut out);
        assert_eq!(out, [2, 1, 0]);
        assert_eq!(dismiss(1, 2, || Some(2), || Some(2)), Some(true));
        assert_eq!(arm(Some(0), None, &entries, true), Some(Arm::Schedule(0)));
    }
    #[test]
    fn mouse_and_keyboard_activation() {
        let mut e = row(0);
        assert_eq!(activate(e, false), Activation::Pick);
        e.submenu = true;
        assert_eq!(activate(e, true), Activation::Submenu(Focus::Pointer));
        e.picks_with_submenu = true;
        assert_eq!(activate(e, true), Activation::Pick);
        assert_eq!(activate(e, false), Activation::Submenu(Focus::Keyboard));
        e.enabled = false;
        assert_eq!(activate(e, true), Activation::Ignore);
        e.enabled = true;
        e.selectable = false;
        assert_eq!(activate(e, false), Activation::Ignore);
        assert_eq!(
            activate(
                Entry {
                    selectable: false,
                    ..row(0)
                },
                true
            ),
            Activation::Ignore
        );
    }
    #[test]
    fn asynchronous_load_consumes_its_own_request() {
        let e = branch(1);
        let current = Load {
            request: 1,
            row: 0,
            title: 1,
            source: None,
            keyboard_revision: 0,
        };
        let earlier = Load {
            request: 0,
            ..current
        };
        let mut pending = Some(1);
        assert!(!earlier.accept(&mut pending, &[e], true));
        assert_eq!(pending, Some(1));
        assert!(!current.accept(&mut pending, &[e], false));
        assert_eq!(pending, None);
        for replacement in [vec![], vec![row(1)], vec![branch(2)]] {
            pending = Some(1);
            assert!(!current.accept(&mut pending, &replacement, true));
            assert_eq!(pending, None);
        }
        pending = Some(1);
        assert!(current.accept(&mut pending, &[e], true));
        assert!(!current.accept(&mut pending, &[e], true));
    }
    #[test]
    fn source_identity_survives_rename_without_ownership() {
        let current = Load {
            request: 1,
            row: 0,
            title: 1,
            source: Some(7),
            keyboard_revision: 0,
        };
        assert!(!current.accept(
            &mut Some(1),
            &[Entry {
                source: Some(8),
                ..branch(1)
            }],
            true
        ));
        assert!(current.accept(
            &mut Some(1),
            &[Entry {
                source: Some(7),
                ..branch(2)
            }],
            true
        ));
    }
    #[test]
    fn focus_after_keyboard_navigation() {
        let load = Load {
            request: 1,
            row: 2,
            title: 1,
            source: None,
            keyboard_revision: 4,
        };
        assert_eq!(load.focus(4, || Some(2), || Some(2)), Some(Focus::Pointer));
        assert_eq!(load.focus(4, || Some(0), || Some(2)), Some(Focus::Keyboard));
        assert_eq!(
            load.focus(5, || panic!(), || Some(2)),
            Some(Focus::Keyboard)
        );
        assert_eq!(load.focus(5, || panic!(), || Some(0)), None);
        assert_eq!(load.focus(4, || None, || None), None);
    }
    #[test]
    fn pointer_moves_switch_submenus() {
        let entries = [
            row(1),
            branch(2),
            Entry {
                enabled: false,
                ..branch(3)
            },
        ];
        for (hovered, highlighted, selected, child, expected) in [
            (Some(0), Some(0), None, None, (Some(0), false, false, None)),
            (Some(0), None, Some(0), None, (None, true, false, None)),
            (
                Some(1),
                Some(1),
                None,
                None,
                (Some(1), false, false, Some(1)),
            ),
            (
                Some(1),
                Some(1),
                Some(1),
                Some(1),
                (Some(1), false, false, None),
            ),
            (
                Some(0),
                Some(0),
                Some(1),
                Some(1),
                (Some(0), true, true, None),
            ),
            (Some(1), None, Some(0), Some(0), (None, true, true, Some(1))),
            (Some(2), Some(2), None, None, (None, false, false, None)),
            (None, None, Some(1), Some(1), (None, false, true, None)),
            (None, None, Some(1), None, (None, false, false, None)),
        ] {
            let m = pointer_move(
                Rows {
                    hovered,
                    highlighted,
                },
                &entries,
                selected,
                child,
            );
            assert_eq!(
                (
                    m.highlighted,
                    m.clears_selection,
                    m.leaves_submenu,
                    m.opening
                ),
                expected
            );
        }
    }
    #[test]
    fn a_pointer_on_its_way_to_the_submenu() {
        use WayStep::*;
        let menu = |x| Frame {
            x,
            y: 90.,
            width: 80.,
            height: 200.,
        };
        for (menu, mirror) in [(menu(200.), 1.), (menu(-80.), -1.)] {
            let place = |x: f64, y: f64| Point {
                x: 100. + x * mirror,
                y,
            };
            assert_eq!(Way::default().step(place(50., 100.), menu), Off);
            let mut way = Way::from(place(0., 100.));
            for (x, y, step) in [
                (0., 110., Off),
                (10., 119., Ahead),
                (50., 198., Ahead),
                (45., 185., Idle),
                (50., 200., Off),
                (50., 92., Ahead),
                (50., 92., Idle),
                (60., 88., Off),
                (100., 298., Ahead),
                (101., 200., Off),
                (-1., 100., Off),
            ] {
                assert_eq!(way.step(place(x, y), menu), step, "{x} {y} {mirror}");
                assert_eq!(way.is_on(), step != Off, "{x} {y} {mirror}");
            }
        }
    }
    #[test]
    fn update_follows_row_identity() {
        let e = |n| Entry {
            id: Some(n),
            ..branch(n)
        };
        let orig = [e(1), e(2)];
        let plan = update(&[e(3), e(1), e(2)], &orig, 0, Some(1), Some(1), None);
        assert_eq!((plan.child, plan.selected), (Some(2), Some(2)));
        assert_eq!(plan.dismiss_from, None);
        assert!(!plan.clear_selection);
        let gone = update(&[e(1)], &orig, 0, Some(1), Some(1), None);
        assert_eq!(gone.dismiss_from, Some(1));
        assert!(gone.clear_selection);
    }
}
