mod text;

use super::{panes, screen_reader, window::settle};
use gpui::{
    A11ySubtreeBuilder, AccessibleAction, App, Bounds, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Role, Stateful, Toggled, Window,
    accesskit::{ActionData, CustomAction, Live, Node, NodeId, Orientation, Rect},
};
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    sync::atomic::{AtomicUsize, Ordering},
};

const DISABLED: u32 = 1;
const CHECKABLE: u32 = 1 << 1;
const CHECKED: u32 = 1 << 2;
const SELECTABLE: u32 = 1 << 3;
const SELECTED: u32 = 1 << 4;
const PRESS: u32 = 1 << 5;
const MENU: u32 = 1 << 6;
const ADJUST: u32 = 1 << 7;
const RANGE: u32 = 1 << 8;
const FOCUS: u32 = 1 << 9;
const FOCUSED: u32 = 1 << 10;
const EDIT: u32 = 1 << 11;
const REVEAL: u32 = 1 << 12;
const SELECT: u32 = 1 << 13;
const LIVE: u32 = 1 << 14;
const SECRET: u32 = 1 << 15;
const HORIZONTAL: u32 = 1 << 16;

const VALUES_ARE_LOST: bool = cfg!(all(unix, not(target_os = "macos")));
const ACTIONS_ARE_LOST: bool = cfg!(not(target_os = "macos"));
const SELECTION_IS_LOST: bool = cfg!(target_os = "windows");

const SHRINK_BYTES: usize = 16 * 1024;
const SHRINK_LOW_FRAMES: u8 = 64;
const MIN_SHRUNK_NODES: usize = 16;
const MIN_SHRUNK_ACTIONS: usize = 16;
const MIN_SHRUNK_TEXT: usize = 512;

const SCROLL_BAR_ROLE: u32 = 20;

const WINDOW: NodeId = NodeId(0);

const ACTIONS: [(u32, AccessibleAction); 9] = [
    (PRESS, AccessibleAction::Click),
    (MENU, AccessibleAction::ShowContextMenu),
    (ADJUST, AccessibleAction::Increment),
    (ADJUST, AccessibleAction::Decrement),
    (FOCUS, AccessibleAction::Focus),
    (EDIT, AccessibleAction::SetValue),
    (REVEAL, AccessibleAction::ScrollIntoView),
    (0, AccessibleAction::CustomAction),
    (SELECT, AccessibleAction::SetTextSelection),
];

const ROLES: [Role; 21] = [
    Role::Group,
    Role::Button,
    Role::CheckBox,
    Role::RadioButton,
    Role::Label,
    Role::Link,
    Role::Image,
    Role::Slider,
    Role::ProgressIndicator,
    Role::Meter,
    Role::TextInput,
    Role::MultilineTextInput,
    Role::SearchInput,
    Role::PasswordInput,
    Role::RadioGroup,
    Role::Row,
    Role::MenuItem,
    Role::TabList,
    Role::Tab,
    Role::Switch,
    Role::ScrollBar,
];

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct LoomAccessNode {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    role: u32,
    flags: u32,
    value: f64,
    low: f64,
    high: f64,
    jump: f64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Span {
    start: u32,
    end: u32,
}

impl Span {
    fn is_empty(self) -> bool {
        self.start == self.end
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Entry {
    key: (u64, u32),
    info: LoomAccessNode,
    label: Span,
    value: Span,
    help: Span,
    selected_word: Span,
    actions: Span,
}

#[derive(Default)]
struct Snapshot {
    nodes: Vec<Entry>,
    actions: Vec<Span>,
    text: String,
    runs: text::Runs,
}

impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        self.text.len() == other.text.len()
            && self.nodes == other.nodes
            && self.actions == other.actions
            && self.text == other.text
            && self.runs == other.runs
    }
}

impl Snapshot {
    fn clear(&mut self) {
        self.nodes.clear();
        self.actions.clear();
        self.text.clear();
        self.runs.clear();
    }

    fn copy_from(&mut self, other: &Self) {
        self.nodes.clear();
        self.nodes.extend_from_slice(&other.nodes);
        self.actions.clear();
        self.actions.extend_from_slice(&other.actions);
        self.text.clear();
        self.text.push_str(&other.text);
        self.runs.copy_from(&other.runs);
    }

    fn push_text(&mut self, piece: &str) -> Option<Span> {
        let start = u32::try_from(self.text.len()).ok()?;
        let end = start.checked_add(u32::try_from(piece.len()).ok()?)?;
        self.text.push_str(piece);
        Some(Span { start, end })
    }

    fn push_node(
        &mut self,
        key: (u64, u32),
        info: LoomAccessNode,
        label: &str,
        value: &str,
        help: &str,
    ) {
        let origin = self.text.len();
        let Some(actions_at) = u32::try_from(self.actions.len()).ok() else {
            return;
        };
        let pushed = (|| {
            let label = self.push_text(label)?;
            let value = self.push_text(value)?;
            let help = self.push_text(help)?;
            let actions = Span {
                start: actions_at,
                end: actions_at,
            };
            Some(Entry {
                key,
                info,
                label,
                value,
                help,
                selected_word: Span::default(),
                actions,
            })
        })();
        match pushed {
            Some(entry) => self.nodes.push(entry),
            None => self.text.truncate(origin),
        }
    }

    fn push_selected_word(&mut self, word: &str) {
        let span = self.push_text(word).unwrap_or_default();
        if let Some(last) = self.nodes.last_mut() {
            last.selected_word = span;
        }
    }

    fn push_action(&mut self, name: &str) {
        if self.nodes.is_empty() {
            return;
        }
        let Ok(next_action) = u32::try_from(self.actions.len().saturating_add(1)) else {
            return;
        };
        let Some(span) = self.push_text(name) else {
            return;
        };
        self.actions.push(span);
        if let Some(last) = self.nodes.last_mut() {
            last.actions.end = next_action;
        }
    }

    fn str(&self, span: Span) -> &str {
        &self.text[span.start as usize..span.end as usize]
    }

    fn action_spans(&self, span: Span) -> &[Span] {
        &self.actions[span.start as usize..span.end as usize]
    }

    fn used_bytes(&self) -> usize {
        self.nodes.len() * size_of::<Entry>()
            + self.actions.len() * size_of::<Span>()
            + self.text.len()
            + self.runs.used_bytes()
    }

    fn capacity_bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<Entry>()
            + self.actions.capacity() * size_of::<Span>()
            + self.text.capacity()
            + self.runs.capacity_bytes()
    }

    fn shrink_to_used(&mut self) {
        self.nodes.shrink_to(self.nodes.len().max(MIN_SHRUNK_NODES));
        self.actions
            .shrink_to(self.actions.len().max(MIN_SHRUNK_ACTIONS));
        self.text.shrink_to(self.text.len().max(MIN_SHRUNK_TEXT));
        self.runs.shrink_to_used();
    }
}

type Perform = extern "C" fn(u64, u32, u32, f64, char_p::Raw);

const UPDATE_PERIOD: f64 = 0.1;

#[derive(Default)]
struct Tree {
    active: bool,
    updating: bool,
    screen_reader: bool,
    updated: Option<f64>,
    frames: u32,
    scale: f64,
    current: Snapshot,
    shown: Snapshot,
    ids: Vec<NodeId>,
    run_ids: Vec<text::RunId>,
    stand_ins: Vec<StandIn>,
    peak_bytes: usize,
    low_frames: u8,
    frame_open: bool,
}

impl Tree {
    fn begin(&mut self, active: bool, screen_reader: bool, scale: f64, now: f64) {
        let screen_reader = active && screen_reader;
        let continues = active
            && self.active
            && self.scale == scale
            && self.screen_reader == screen_reader;
        self.screen_reader = screen_reader;
        let recent = self.updated.is_some_and(|at| (0. ..UPDATE_PERIOD).contains(&(now - at)));
        self.updating = active && !(continues && recent);
        if self.updating {
            self.updated = Some(now);
        }
        if self.updating || !active {
            self.begin_frame(active, scale);
        }
    }

    fn forget(&mut self) {
        self.updated = None;
        self.screen_reader = false;
        self.current.clear();
        self.shown.clear();
        self.ids.clear();
        self.run_ids.clear();
        self.stand_ins.clear();
    }

    fn next_update(&self, now: f64) -> Option<f64> {
        let at = self.updated.filter(|_| self.active && !self.updating)?;
        Some((at + UPDATE_PERIOD - now).clamp(0.03, UPDATE_PERIOD))
    }

    fn arena_capacity_bytes(&self) -> usize {
        self.current
            .capacity_bytes()
            .max(self.shown.capacity_bytes())
            .max(self.ids.capacity() * size_of::<NodeId>())
            .max(self.run_ids.capacity() * size_of::<text::RunId>())
    }

    fn set_active(&mut self, active: bool) {
        let was = self.active;
        self.active = active;
        record_active(was, active);
    }

    fn begin_frame(&mut self, active: bool, scale: f64) {
        if self.frame_open {
            self.finish_frame();
        }
        self.set_active(active);
        self.frames = self.frames.wrapping_add(1);
        self.scale = scale;
        self.current.clear();
        if !active {
            self.shown.clear();
            self.ids.clear();
            self.run_ids.clear();
            self.stand_ins.clear();
        }
        self.frame_open = true;
    }

    fn finish_frame(&mut self) {
        self.frame_open = false;
        let cap = self.arena_capacity_bytes();
        if cap > SHRINK_BYTES {
            self.peak_bytes = self.peak_bytes.max(cap);
        }
        if self.peak_bytes > SHRINK_BYTES {
            let used = self
                .current
                .used_bytes()
                .max(self.ids.len() * size_of::<NodeId>())
                .max(self.run_ids.len() * size_of::<text::RunId>());
            if used <= self.peak_bytes / 4 {
                self.low_frames = self.low_frames.saturating_add(1);
                if self.low_frames >= SHRINK_LOW_FRAMES {
                    if self.current.capacity_bytes() > SHRINK_BYTES {
                        self.current.shrink_to_used();
                    }
                    if self.shown.capacity_bytes() > SHRINK_BYTES {
                        self.shown.shrink_to_used();
                    }
                    if self.ids.capacity() * size_of::<NodeId>() > SHRINK_BYTES {
                        self.ids.shrink_to(self.ids.len().max(MIN_SHRUNK_NODES));
                    }
                    if self.run_ids.capacity() * size_of::<text::RunId>() > SHRINK_BYTES {
                        self.run_ids
                            .shrink_to(self.run_ids.len().max(MIN_SHRUNK_NODES));
                    }
                    if self.arena_capacity_bytes() <= SHRINK_BYTES {
                        self.peak_bytes = 0;
                        self.low_frames = 0;
                    }
                }
            } else {
                self.low_frames = 0;
            }
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

thread_local! {
    static PERFORM: Cell<Option<Perform>> = const { Cell::new(None) };
    static TREE: RefCell<Tree> = RefCell::default();
}

#[derive(Default)]
pub struct Kept(Tree);

pub fn swap(kept: &mut Kept) {
    TREE.with_borrow_mut(|tree| std::mem::swap(tree, &mut kept.0));
}

static ACTIVE_WINDOWS: AtomicUsize = AtomicUsize::new(0);

pub fn is_active() -> bool {
    ACTIVE_WINDOWS.load(Ordering::Relaxed) > 0
}

fn record_active(was_active: bool, is_active: bool) {
    match (was_active, is_active) {
        (false, true) => {
            if ACTIVE_WINDOWS.fetch_add(1, Ordering::Relaxed) == 0 {
                #[cfg(target_os = "windows")]
                super::assistive::notify_access_changed();
            }
        }
        (true, false) => {
            if ACTIVE_WINDOWS.fetch_sub(1, Ordering::Relaxed) == 1 {
                #[cfg(target_os = "windows")]
                super::assistive::notify_access_changed();
            }
        }
        _ => {}
    }
}

#[cfg(all(test, target_os = "windows"))]
pub(super) fn set_active_for_test(active: bool) {
    TREE.with_borrow_mut(|tree| tree.set_active(active));
}

pub fn begin(window: &Window, now: f64) {
    let active = window.is_a11y_active();
    let scale = f64::from(window.scale_factor());
    if active {
        screen_reader::watch();
    }
    let screen_reader = screen_reader::is_running();
    TREE.with_borrow_mut(|tree| tree.begin(active, screen_reader, scale, now));
}

pub fn is_behind(window: &Window) -> bool {
    TREE.with_borrow(|tree| tree.active != window.is_a11y_active())
}

pub fn withdraw(window: &mut Window, cx: &mut App) {
    if window.is_a11y_active() {
        TREE.with_borrow_mut(Tree::forget);
        window.refresh();
        window.draw(cx).clear(cx);
    }
}

pub fn next_update(now: f64) -> Option<f64> {
    TREE.with_borrow(|tree| tree.next_update(now))
}

pub fn reset() {
    TREE.with_borrow_mut(|tree| *tree = Tree::default());
}

pub fn changed() -> bool {
    TREE.with_borrow_mut(|tree| {
        if tree.frame_open {
            tree.finish_frame();
        }
        tree.active && tree.current != tree.shown
    })
}

fn supported_actions(flags: u32, named: bool) -> impl Iterator<Item = (u32, AccessibleAction)> {
    ACTIONS
        .into_iter()
        .enumerate()
        .filter_map(move |(code, (flag, action))| {
            let requested = flags & flag != 0 || (named && action == AccessibleAction::CustomAction);
            let allowed = flags & DISABLED == 0
                || matches!(
                    action,
                    AccessibleAction::Focus | AccessibleAction::ScrollIntoView
                );
            (requested && allowed).then_some((code as u32, action))
        })
}

fn menu_click(flags: u32, lost: bool) -> Option<(u32, AccessibleAction)> {
    let only_a_menu = flags & MENU != 0 && flags & (PRESS | FOCUS | DISABLED) == 0;
    (lost && only_a_menu).then_some((1, AccessibleAction::Click))
}

fn offered_actions(flags: u32, named: bool) -> impl Iterator<Item = (u32, AccessibleAction)> {
    supported_actions(flags, named).chain(menu_click(flags, ACTIONS_ARE_LOST))
}

#[derive(Clone, Copy)]
struct StandIn {
    id: NodeId,
    key: (u64, u32),
    code: u32,
    value: f64,
}

fn stand_ins<'a>(
    snapshot: &'a Snapshot,
    entry: &Entry,
    lost: bool,
) -> impl Iterator<Item = (u32, f64, &'a str)> {
    let flags = entry.info.flags;
    let offered = lost && flags & DISABLED == 0;
    let steps = offered && flags & ADJUST != 0 && flags & (EDIT | RANGE) != EDIT | RANGE;
    let named = if offered {
        snapshot.action_spans(entry.actions)
    } else {
        &[]
    };
    named
        .iter()
        .enumerate()
        .map(|(index, &span)| (7, index as f64, snapshot.str(span)))
        .chain(
            [(3, f64::NAN, "\u{2212}"), (2, f64::NAN, "+")]
                .into_iter()
                .filter(move |_| steps),
        )
}

fn stand_in_node(name: &str, row: &LoomAccessNode, scale: f64) -> Node {
    let mut node = Node::new(Role::Button);
    let (x, y) = (f64::from(row.x) * scale, f64::from(row.y) * scale);
    node.set_bounds(Rect::new(x, y, x, y));
    node.set_label(name);
    node.add_action(AccessibleAction::Click);
    node
}

fn joined<'a>(name: &'a str, detail: &'a str) -> Cow<'a, str> {
    if name.is_empty() {
        Cow::Borrowed(detail)
    } else if detail.is_empty() {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(format!("{name}, {detail}"))
    }
}

fn told_selection<'a>(role: Role, flags: u32, name: &'a str, word: &'a str, selection_is_lost: bool) -> (u32, Cow<'a, str>) {
    if !selection_is_lost || flags & SELECTABLE == 0 || flags & CHECKABLE != 0 || role == Role::Tab {
        return (flags, Cow::Borrowed(name));
    }
    let rest = flags & !(SELECTABLE | SELECTED);
    if role == Role::MenuItem {
        return (rest | CHECKABLE | if flags & SELECTED != 0 { CHECKED } else { 0 }, Cow::Borrowed(name));
    }
    (rest, joined(name, word))
}

fn name_and_value<'a>(role: u32, label: &'a str, value: &'a str, values_are_lost: bool) -> (Cow<'a, str>, &'a str) {
    let is_field = matches!(
        ROLES.get(role as usize),
        Some(Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput)
    );
    if !values_are_lost || is_field || value.is_empty() {
        (Cow::Borrowed(label), value)
    } else {
        (joined(label, value), "")
    }
}

fn node(snapshot: &Snapshot, entry: &Entry, scale: f64) -> Node {
    let skipped = matches!(ROLES.get(entry.info.role as usize), Some(Role::Group | Role::CheckBox | Role::RadioButton | Role::Link | Role::MenuItem));
    let values_are_lost = VALUES_ARE_LOST || cfg!(windows) && skipped;
    platform_node(snapshot, entry, scale, values_are_lost, SELECTION_IS_LOST)
}

fn platform_node(snapshot: &Snapshot, entry: &Entry, scale: f64, values_are_lost: bool, selection_is_lost: bool) -> Node {
    let info = entry.info;
    let role = ROLES.get(info.role as usize).copied().unwrap_or(Role::Group);
    let (flags, label) = told_selection(role, info.flags, snapshot.str(entry.label), snapshot.str(entry.selected_word), selection_is_lost);
    let has = |flag: u32| flags & flag != 0;
    let mut node = Node::new(role);
    let (x, y) = (f64::from(info.x), f64::from(info.y));
    node.set_bounds(Rect::new(
        x * scale,
        y * scale,
        (x + f64::from(info.w)) * scale,
        (y + f64::from(info.h)) * scale,
    ));
    let value = snapshot.str(entry.value);
    let help = snapshot.str(entry.help);
    if info.role == 4 {
        node.set_value(label.as_ref());
    } else {
        let joins = values_are_lost && !has(SECRET);
        let (name, value) = name_and_value(info.role, &label, value, joins);
        if !name.is_empty() {
            node.set_label(name.as_ref());
        }
        if !value.is_empty() {
            node.set_value(value);
        }
    }
    if !help.is_empty() {
        node.set_description(help);
    }
    if has(DISABLED) {
        node.set_disabled();
    }
    if has(CHECKABLE) {
        node.set_toggled(if has(CHECKED) {
            Toggled::True
        } else {
            Toggled::False
        });
    }
    if has(SELECTABLE) {
        node.set_selected(has(SELECTED));
    }
    if has(LIVE) {
        node.set_live(Live::Polite);
    }
    if has(RANGE) {
        node.set_numeric_value(info.value);
        node.set_min_numeric_value(info.low);
        node.set_max_numeric_value(info.high);
        if info.jump > 0. {
            node.set_numeric_value_jump(info.jump);
            node.set_numeric_value_step(info.jump);
        }
    }
    if info.role == SCROLL_BAR_ROLE {
        node.set_orientation(if has(HORIZONTAL) {
            Orientation::Horizontal
        } else {
            Orientation::Vertical
        });
    }
    let actions = snapshot.action_spans(entry.actions);
    for (_, action) in offered_actions(info.flags, !actions.is_empty()) {
        node.add_action(action);
        if action == AccessibleAction::CustomAction {
            node.set_custom_actions(
                actions
                    .iter()
                    .enumerate()
                    .map(|(id, &span)| CustomAction {
                        id: id as i32,
                        description: snapshot.str(span).to_owned(),
                    })
                    .collect::<Vec<_>>(),
            );
        }
    }
    node
}

fn describe(builder: &mut A11ySubtreeBuilder) {
    TREE.with_borrow_mut(|tree| {
        tree.ids.clear();
        tree.run_ids.clear();
        tree.stand_ins.clear();
        builder.parent_node().set_active_descendant(WINDOW);
        let mut runs = vec![];
        for (index, entry) in tree.current.nodes.iter().enumerate() {
            let id = builder.synthetic_node_id(entry.key);
            let mut made = node(&tree.current, entry, tree.scale);
            let lines = tree.current.add_runs(index, &mut made, tree.scale, |run| {
                builder.synthetic_node_id((entry.key, run))
            });
            let mut buttons = vec![];
            for (n, (code, value, name)) in
                stand_ins(&tree.current, entry, ACTIONS_ARE_LOST).enumerate()
            {
                let button = builder.synthetic_node_id((entry.key, "action", n));
                made.push_child(button);
                buttons.push((button, stand_in_node(name, &entry.info, tree.scale)));
                tree.stand_ins.push(StandIn {
                    id: button,
                    key: entry.key,
                    code,
                    value,
                });
            }
            if builder.push_child(id, made) {
                runs.extend(buttons);
                let ids = lines.iter().enumerate();
                tree.run_ids
                    .extend(ids.map(|(run, &(id, _))| text::RunId { id, node: index, run }));
                runs.extend(lines);
            }
            if entry.info.flags & FOCUSED != 0 {
                builder.parent_node().set_active_descendant(id);
            }
            tree.ids.push(id);
        }
        if !runs.is_empty() {
            let children = builder.parent_node().children().to_vec();
            for (id, run) in runs {
                builder.push_child(id, run);
            }
            builder.parent_node().set_children(children);
        }
        tree.shown.copy_from(&tree.current);
        if tree.frame_open {
            tree.finish_frame();
        }
    });
}

fn perform((id, part): (u64, u32), code: u32, value: f64, text: &str) {
    let Some(perform) = PERFORM.get() else {
        return;
    };
    if text.is_empty() {
        perform(id, part, code, value, char_p::Ref::from(c"").into());
        return;
    }
    let Some(text) = super::field::sanitized_c_box(text) else {
        return;
    };
    perform(id, part, code, value, text.as_ref().into());
}

fn listen(window: &mut Window) {
    TREE.with_borrow(|tree| {
        if !tree.active || tree.ids.is_empty() {
            return;
        }
        for (index, (&id, entry)) in tree.ids.iter().zip(&tree.shown.nodes).enumerate() {
            let key = entry.key;
            for (code, action) in offered_actions(entry.info.flags, !entry.actions.is_empty()) {
                window.on_a11y_action(id, action, move |data, window, cx| {
                    panes::enter(window);
                    let chosen;
                    let (value, text) = match data {
                        Some(ActionData::NumericValue(value)) => (*value, ""),
                        Some(ActionData::CustomAction(index)) => (f64::from(*index), ""),
                        Some(ActionData::Value(text)) => (f64::NAN, &**text),
                        Some(ActionData::SetTextSelection(selection)) => {
                            chosen = TREE.with_borrow(|tree| text::chosen(&tree.run_ids, index, selection));
                            (f64::NAN, chosen.as_deref().unwrap_or_default())
                        }
                        _ => (f64::NAN, ""),
                    };
                    perform(key, code, value, text);
                    settle(window, cx);
                });
            }
        }
        for &StandIn { id, key, code, value } in &tree.stand_ins {
            window.on_a11y_action(id, AccessibleAction::Click, move |_, window, cx| {
                panes::enter(window);
                perform(key, code, value, "");
                settle(window, cx);
            });
        }
    });
}

pub struct Described(pub Stateful<Div>);

impl Element for Described {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.0.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.0.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Group)
    }

    fn a11y_synthetic_children(
        &mut self,
        _: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        describe(builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.0.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.0.prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        listen(window);
        self.0.paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}

#[ffi_export]
pub fn loom_host_access(perform: Perform) {
    PERFORM.set(Some(perform));
}

#[ffi_export]
pub fn loom_access_active() -> bool {
    TREE.with_borrow(|tree| tree.updating)
}

#[ffi_export]
pub fn loom_access_frame() -> u32 {
    TREE.with_borrow(|tree| tree.frames)
}

#[ffi_export]
pub fn loom_access_screen_reader() -> bool {
    TREE.with_borrow(|tree| tree.screen_reader)
}

#[ffi_export]
pub fn loom_access_node(
    id: u64,
    part: u32,
    info: LoomAccessNode,
    label: char_p::Ref<'_>,
    value: char_p::Ref<'_>,
    help: char_p::Ref<'_>,
) {
    TREE.with_borrow_mut(|tree| {
        tree.current.push_node(
            (id, part),
            info,
            label.to_str(),
            value.to_str(),
            help.to_str(),
        );
    });
}

#[ffi_export]
pub fn loom_access_selected_word(word: char_p::Ref<'_>) {
    TREE.with_borrow_mut(|tree| tree.current.push_selected_word(word.to_str()));
}

#[ffi_export]
pub fn loom_access_action(name: char_p::Ref<'_>) {
    TREE.with_borrow_mut(|tree| tree.current.push_action(name.to_str()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::surface;

    fn sample_info(role: u32, flags: u32) -> LoomAccessNode {
        LoomAccessNode {
            x: 10.,
            y: 20.,
            w: 40.,
            h: 20.,
            role,
            flags,
            value: 42.,
            low: 0.,
            high: 100.,
            jump: 0.,
        }
    }

    fn single_snapshot(
        key: (u64, u32),
        info: LoomAccessNode,
        label: &str,
        value: &str,
        help: &str,
        actions: &[&str],
    ) -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.push_node(key, info, label, value, help);
        for action in actions {
            snapshot.push_action(action);
        }
        snapshot
    }

    fn sync_for_test() {
        TREE.with_borrow_mut(|tree| {
            tree.ids.clear();
            for index in 0..tree.current.nodes.len() {
                tree.ids.push(NodeId(index as u64 + 1));
            }
            tree.shown.copy_from(&tree.current);
            if tree.frame_open {
                tree.finish_frame();
            }
        });
    }

    #[test]
    fn a_row_with_only_a_menu_opens_it_by_a_click_where_the_menu_action_is_lost() {
        let message = MENU | REVEAL;
        assert_eq!(menu_click(message, true), Some((1, AccessibleAction::Click)));
        assert_eq!(menu_click(message, false), None);
        for other in [PRESS, FOCUS, DISABLED] {
            assert_eq!(menu_click(message | other, true), None);
        }
        assert_eq!(menu_click(REVEAL, true), None);
        let row = single_snapshot((7, 0), sample_info(0, message), "Hello", "", "", &[]);
        let node = node(&row, &row.nodes[0], 1.);
        assert_eq!(node.supports_action(AccessibleAction::Click), ACTIONS_ARE_LOST);
    }

    #[test]
    fn lost_actions_become_buttons_that_run_the_same_commands() {
        let made = |flags: u32, names: &[&str], lost: bool| {
            let row = single_snapshot((7, 0), sample_info(0, flags), "Hello", "", "", names);
            stand_ins(&row, &row.nodes[0], lost)
                .map(|(code, value, name)| (code, value.to_bits(), name.to_owned()))
                .collect::<Vec<_>>()
        };
        let named = |index: f64, name: &str| (7, index.to_bits(), name.to_owned());
        let step = |code: u32, name: &str| (code, f64::NAN.to_bits(), name.to_owned());
        assert_eq!(made(PRESS, &["Expand", "Remove"], true), [named(0., "Expand"), named(1., "Remove")]);
        assert_eq!(made(ADJUST, &[], true), [step(3, "\u{2212}"), step(2, "+")]);
        assert_eq!(made(ADJUST | EDIT, &[], true), [step(3, "\u{2212}"), step(2, "+")]);
        assert_eq!(made(ADJUST | EDIT | RANGE, &[], true), []);
        assert_eq!(made(ADJUST | DISABLED, &["Expand"], true), []);
        assert_eq!(made(ADJUST, &["Expand"], false), []);
    }

    #[test]
    fn a_button_for_a_lost_action_stands_on_its_row_without_covering_it() {
        let button = stand_in_node("Expand", &sample_info(0, 0), 2.);
        assert_eq!(button.role(), Role::Button);
        assert_eq!(button.label(), Some("Expand"));
        assert_eq!(button.bounds(), Some(Rect::new(20., 40., 20., 40.)));
        assert!(button.supports_action(AccessibleAction::Click));
        assert!(!button.supports_action(AccessibleAction::Focus));
    }

    #[test]
    fn disabled_controls_keep_navigation_without_activation() {
        let disabled_flags = PRESS | DISABLED | MENU | FOCUS | REVEAL;
        let disabled = single_snapshot(
            (7, 0),
            sample_info(1, disabled_flags),
            "Send",
            "",
            "",
            &["Send silently"],
        );
        let button = node(&disabled, &disabled.nodes[0], 1.);
        assert!(button.is_disabled());
        assert!(button.supports_action(AccessibleAction::Focus));
        assert!(button.supports_action(AccessibleAction::ScrollIntoView));
        assert!(!button.supports_action(AccessibleAction::Click));
        assert!(!button.supports_action(AccessibleAction::ShowContextMenu));
        assert!(!button.supports_action(AccessibleAction::CustomAction));
        assert!(button.custom_actions().is_empty());
        assert_eq!(
            supported_actions(disabled_flags, true).collect::<Vec<_>>(),
            [
                (4, AccessibleAction::Focus),
                (6, AccessibleAction::ScrollIntoView)
            ]
        );

        let enabled_flags = disabled_flags & !DISABLED;
        let enabled = single_snapshot(
            (7, 0),
            sample_info(1, enabled_flags),
            "Send",
            "",
            "",
            &["Send silently"],
        );
        let enabled_node = node(&enabled, &enabled.nodes[0], 1.);
        assert!(enabled_node.supports_action(AccessibleAction::Click));
        assert!(enabled_node.supports_action(AccessibleAction::ShowContextMenu));
        assert!(enabled_node.supports_action(AccessibleAction::CustomAction));
        assert_eq!(enabled_node.custom_actions()[0].description, "Send silently");

        let slider_flags = DISABLED | RANGE | ADJUST | EDIT;
        let slider_snap = single_snapshot((7, 0), sample_info(7, slider_flags), "Volume", "", "", &[]);
        let slider = node(&slider_snap, &slider_snap.nodes[0], 1.);
        assert!(!slider.supports_action(AccessibleAction::Increment));
        assert!(!slider.supports_action(AccessibleAction::Decrement));
        assert!(!slider.supports_action(AccessibleAction::SetValue));
        assert_eq!(slider.numeric_value(), Some(42.));
        assert_eq!(supported_actions(slider_flags, false).count(), 0);
    }

    #[test]
    fn scroll_areas_are_scroll_bars_with_a_place_and_a_page() {
        let flags = RANGE | ADJUST | EDIT | REVEAL;
        let mut info = sample_info(SCROLL_BAR_ROLE, flags);
        info.value = 40.;
        info.jump = 12.5;
        let snapshot = single_snapshot((9, u32::MAX), info, "Chats", "", "", &[]);
        let vertical = node(&snapshot, &snapshot.nodes[0], 1.);
        assert_eq!(vertical.role(), Role::ScrollBar);
        assert_eq!(vertical.orientation(), Some(Orientation::Vertical));
        assert_eq!(vertical.numeric_value(), Some(40.));
        assert_eq!(vertical.min_numeric_value(), Some(0.));
        assert_eq!(vertical.max_numeric_value(), Some(100.));
        assert_eq!(vertical.numeric_value_jump(), Some(12.5));
        assert_eq!(vertical.bounds(), Some(Rect::new(10., 20., 50., 40.)));
        for action in [
            AccessibleAction::Increment,
            AccessibleAction::Decrement,
            AccessibleAction::SetValue,
            AccessibleAction::ScrollIntoView,
        ] {
            assert!(vertical.supports_action(action));
        }

        let strip = single_snapshot((9, u32::MAX), sample_info(SCROLL_BAR_ROLE, flags | HORIZONTAL), "", "", "", &[]);
        let horizontal = node(&strip, &strip.nodes[0], 1.);
        assert_eq!(horizontal.orientation(), Some(Orientation::Horizontal));
        assert_eq!(horizontal.numeric_value_jump(), None);

        let slider_snapshot = single_snapshot((9, 0), sample_info(7, RANGE | ADJUST), "Volume", "", "", &[]);
        let slider = node(&slider_snapshot, &slider_snapshot.nodes[0], 1.);
        assert_eq!(slider.orientation(), None);
    }

    #[test]
    fn a_value_is_told_once_with_or_without_text_values() {
        let (button, slider, field) = (1, 7, 10);
        for (role, label, value, joined) in [
            (button, "Language", "English", (Some("Language, English"), None)),
            (button, "Language", "", (Some("Language"), None)),
            (button, "", "Quiet", (Some("Quiet"), None)),
            (button, "", "", (None, None)),
            (slider, "Mute", "1 day", (Some("Mute, 1 day"), None)),
            (field, "Name", "Ann", (Some("Name"), Some("Ann"))),
        ] {
            let snapshot = single_snapshot((7, 0), sample_info(role, RANGE), label, value, "", &[]);
            let heard = |lost| {
                let node = platform_node(&snapshot, &snapshot.nodes[0], 1., lost, false);
                assert_eq!(node.numeric_value(), Some(42.));
                (node.label().map(str::to_owned), node.value().map(str::to_owned))
            };
            let owned = |text: &str| (!text.is_empty()).then(|| text.to_owned());
            assert_eq!(heard(true), (joined.0.map(str::to_owned), joined.1.map(str::to_owned)));
            assert_eq!(heard(false), (owned(label), owned(value)));
        }
    }

    #[test]
    fn a_group_is_heard_with_its_value_where_readers_skip_it() {
        let snapshot = single_snapshot((7, 0), sample_info(0, 0), "Boris", "See you tomorrow", "", &[]);
        let group = node(&snapshot, &snapshot.nodes[0], 1.);
        let heard = (group.role(), group.label(), group.value());
        if cfg!(target_os = "macos") {
            assert_eq!(heard, (Role::Group, Some("Boris"), Some("See you tomorrow")));
        } else {
            assert_eq!(heard, (Role::Group, Some("Boris, See you tomorrow"), None));
        }
    }

    #[test]
    fn a_control_is_heard_with_its_value_where_readers_skip_it() {
        for (at, role) in ROLES.into_iter().enumerate() {
            let state = PRESS | CHECKABLE | CHECKED;
            let snapshot = single_snapshot((7, 0), sample_info(at as u32, state), "Ann", "last seen recently", "", &[]);
            let made = node(&snapshot, &snapshot.nodes[0], 1.);
            assert_eq!((made.role(), made.toggled()), (role, Some(Toggled::True)));
            let joins = match role {
                Role::Label | Role::TextInput | Role::MultilineTextInput | Role::SearchInput | Role::PasswordInput => continue,
                Role::Group | Role::CheckBox | Role::RadioButton | Role::Link | Role::MenuItem => cfg!(not(target_os = "macos")),
                _ => VALUES_ARE_LOST,
            };
            let told = if joins { (Some("Ann, last seen recently"), None) } else { (Some("Ann"), Some("last seen recently")) };
            assert_eq!((made.label(), made.value()), told, "{role:?}");
        }
    }

    #[test]
    fn a_secret_value_never_joins_the_name() {
        let group = 0;
        for (flags, name) in [(SECRET, "Name"), (0, "Name, value")] {
            let snapshot = single_snapshot((7, 0), sample_info(group, flags), "Name", "value", "", &[]);
            let node = platform_node(&snapshot, &snapshot.nodes[0], 1., true, false);
            assert_eq!(node.label(), Some(name));
        }
    }

    #[test]
    fn a_selected_view_says_so_and_can_be_pressed_where_only_tabs_have_the_state() {
        let made = |role: usize, flags: u32, name: &str, word: &str, lost: bool| {
            let mut snapshot = single_snapshot((7, 0), sample_info(role as u32, PRESS | flags), name, "3", "", &[]);
            snapshot.push_selected_word(word);
            let node = platform_node(&snapshot, &snapshot.nodes[0], 1., false, lost);
            assert!(node.supports_action(AccessibleAction::Click));
            let name = if node.role() == Role::Label { node.value() } else { node.label() };
            (name.unwrap_or_default().to_owned(), node.is_selected(), node.toggled())
        };
        let (off, on) = (SELECTABLE, SELECTABLE | SELECTED);
        let name = |name: &str| name.to_owned();
        for (at, role) in ROLES.into_iter().enumerate() {
            for lost in [false, true] {
                assert_eq!(made(at, 0, "Photos", "", lost), (name("Photos"), None, None), "{role:?}");
                assert_eq!(made(at, CHECKABLE | on, "Photos", "Chosen", lost), (name("Photos"), Some(true), Some(Toggled::False)), "{role:?}");
            }
            assert_eq!(made(at, off, "Photos", "", false), (name("Photos"), Some(false), None), "{role:?}");
            assert_eq!(made(at, on, "Photos", "Chosen", false), (name("Photos"), Some(true), None), "{role:?}");
            let [left, chosen] = match role {
                Role::Tab => [("Photos", Some(false), None), ("Photos", Some(true), None)],
                Role::MenuItem => [("Photos", None, Some(Toggled::False)), ("Photos", None, Some(Toggled::True))],
                _ => [("Photos", None, None), ("Photos, Chosen", None, None)],
            };
            assert_eq!(made(at, off, "Photos", "", true), (name(left.0), left.1, left.2), "{role:?}");
            assert_eq!(made(at, on, "Photos", "Chosen", true), (name(chosen.0), chosen.1, chosen.2), "{role:?}");
        }
        assert_eq!(made(1, on, "", "Chosen", true).0, "Chosen");
        assert_eq!(made(1, on, "Photos", "", true).0, "Photos");
    }

    #[test]
    fn packed_arena_round_trips_text_actions_and_detects_every_mutation() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        TREE.with_borrow_mut(|tree| tree.begin_frame(true, 2.0));
        loom_access_action(c"Ignored orphan action".into());
        loom_access_node(
            1,
            0,
            sample_info(1, PRESS | CHECKABLE | CHECKED | SELECTABLE | SELECTED),
            c"Archive".into(),
            c"3 chats".into(),
            c"Archive selected conversations".into(),
        );
        loom_access_selected_word(c"Selected".into());
        loom_access_action(c"Pin".into());
        loom_access_action(c"Mute".into());
        loom_access_node(2, 1, sample_info(4, SELECTABLE | SELECTED), c"Header caption".into(), c"Ignored".into(), c"".into());
        loom_access_selected_word(c"Chosen".into());
        assert!(changed());
        sync_for_test();
        assert!(!changed());

        TREE.with_borrow(|tree| {
            assert_eq!(tree.shown.nodes.len(), 2);
            let first = node(&tree.shown, &tree.shown.nodes[0], tree.scale);
            assert_eq!(first.role(), Role::Button);
            assert_eq!(first.bounds(), Some(Rect::new(20., 40., 100., 80.)));
            assert_eq!(first.label(), Some(if VALUES_ARE_LOST { "Archive, 3 chats" } else { "Archive" }));
            assert_eq!(first.value(), if VALUES_ARE_LOST { None } else { Some("3 chats") });
            assert_eq!(first.description(), Some("Archive selected conversations"));
            assert_eq!(first.toggled(), Some(Toggled::True));
            assert_eq!(first.is_selected(), Some(true));
            assert_eq!(first.custom_actions().len(), 2);
            assert_eq!(first.custom_actions()[0].id, 0);
            assert_eq!(first.custom_actions()[0].description, "Pin");
            assert_eq!(first.custom_actions()[1].id, 1);
            assert_eq!(first.custom_actions()[1].description, "Mute");

            let second = node(&tree.shown, &tree.shown.nodes[1], tree.scale);
            assert_eq!(second.role(), Role::Label);
            assert_eq!(second.label(), None);
            assert_eq!(second.value(), Some(if SELECTION_IS_LOST { "Header caption, Chosen" } else { "Header caption" }));
            assert_eq!(second.is_selected(), (!SELECTION_IS_LOST).then_some(true));
        });

        let baseline = |a_label: &str, a_val: &str, a_act: Option<&str>, b_act: Option<&str>, flags: u32| {
            let mut snap = Snapshot::default();
            snap.push_node((1, 0), sample_info(1, flags), a_label, a_val, "help");
            if let Some(act) = a_act {
                snap.push_action(act);
            }
            snap.push_node((2, 0), sample_info(1, PRESS), "Row", "val", "");
            if let Some(act) = b_act {
                snap.push_action(act);
            }
            snap
        };

        let base = baseline("ab", "", Some("Pin"), None, PRESS);
        assert!(base == baseline("ab", "", Some("Pin"), None, PRESS));
        assert!(base != baseline("ac", "", Some("Pin"), None, PRESS));
        assert!(base != baseline("a", "b", Some("Pin"), None, PRESS));
        assert!(base != baseline("ab", "", Some("Pop"), None, PRESS));
        assert!(base != baseline("ab", "", None, Some("Pin"), PRESS));
        assert!(base != baseline("ab", "", Some("Pin"), None, PRESS | FOCUSED));

        TREE.with_borrow_mut(|tree| {
            tree.current = baseline("ab", "", Some("Pin"), None, PRESS);
            tree.shown = baseline("a", "b", Some("Pin"), None, PRESS);
            tree.set_active(true);
            tree.frame_open = false;
        });
        assert!(changed());
        TREE.with_borrow_mut(|tree| tree.set_active(false));
        assert!(!changed());
        reset();
    }

    #[test]
    fn sustained_low_usage_shrinks_arenas_and_ids_while_brief_dips_keep_capacity() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        let stage_count = |count: usize| {
            TREE.with_borrow_mut(|tree| tree.begin_frame(true, 1.0));
            for i in 0..count {
                loom_access_node(
                    i as u64,
                    0,
                    sample_info(1, PRESS),
                    c"Conversation title with unread badge".into(),
                    c"12 unread messages".into(),
                    c"Activate to open conversation".into(),
                );
                loom_access_action(c"Pin conversation".into());
            }
            TREE.with_borrow_mut(|tree| {
                tree.ids.clear();
                let id_count = if count > 100 { 2_500 } else { count };
                for idx in 0..id_count {
                    tree.ids.push(NodeId(idx as u64 + 1));
                }
                tree.run_ids.clear();
                tree.run_ids.extend((0..id_count).map(|run| text::RunId { id: NodeId(run as u64), node: 0, run }));
                tree.shown.copy_from(&tree.current);
                if tree.frame_open {
                    tree.finish_frame();
                }
            });
        };

        stage_count(300);
        let (peak_cur, peak_shown, peak_ids) = TREE.with_borrow(|tree| {
            (
                tree.current.capacity_bytes(),
                tree.shown.capacity_bytes(),
                tree.ids.capacity() * size_of::<NodeId>(),
            )
        });
        assert!(peak_cur > SHRINK_BYTES);
        assert!(peak_shown > SHRINK_BYTES);
        assert!(peak_ids > SHRINK_BYTES);

        for _ in 0..usize::from(SHRINK_LOW_FRAMES - 1) {
            stage_count(2);
        }
        TREE.with_borrow(|tree| {
            assert_eq!(tree.current.capacity_bytes(), peak_cur);
            assert_eq!(tree.shown.capacity_bytes(), peak_shown);
            assert_eq!(tree.ids.capacity() * size_of::<NodeId>(), peak_ids);
        });

        stage_count(250);
        for _ in 0..usize::from(SHRINK_LOW_FRAMES - 1) {
            stage_count(2);
        }
        TREE.with_borrow(|tree| {
            assert_eq!(tree.current.capacity_bytes(), peak_cur);
            assert_eq!(tree.shown.capacity_bytes(), peak_shown);
            assert_eq!(tree.ids.capacity() * size_of::<NodeId>(), peak_ids);
        });

        stage_count(2);
        assert!(!changed());
        TREE.with_borrow(|tree| {
            assert!(tree.current.capacity_bytes() <= SHRINK_BYTES);
            assert!(tree.shown.capacity_bytes() <= SHRINK_BYTES);
            assert!(tree.ids.capacity() * size_of::<NodeId>() <= SHRINK_BYTES);
            assert!(tree.run_ids.capacity() * size_of::<text::RunId>() <= SHRINK_BYTES);
            assert_eq!(tree.shown.nodes.len(), 2);
            assert_eq!(tree.ids.len(), 2);
        });
        reset();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn inactive_listen_returns_immediately_and_active_listen_registers_without_cloning() {
        use gpui::{AppContext, TestAppContext, px, size};

        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(320.), px(240.)), crate::desktop::window::screen_view);
        cx.update_window(handle.into(), |_, window, _| {
            begin(window, 0.);
            assert!(!loom_access_active());
            listen(window);

            TREE.with_borrow_mut(|tree| {
                tree.begin_frame(true, 1.0);
                tree.current.push_node((9, 1), sample_info(1, PRESS | FOCUS), "Send", "", "");
                tree.current.push_action("Schedule");
                tree.ids = vec![NodeId(77)];
                tree.stand_ins = vec![StandIn { id: NodeId(78), key: (9, 1), code: 7, value: 0. }];
                tree.shown.copy_from(&tree.current);
            });
            listen(window);
        })
        .unwrap();
        drop(cx);
        surface::recycle();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn every_window_tells_the_focused_control_and_hears_keys_with_and_without_typing() {
        use crate::desktop::{field, media, window};
        use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px, size};

        thread_local! {
            static KEYS: Cell<u32> = const { Cell::new(0) };
            static HAS_FOCUS: Cell<bool> = const { Cell::new(true) };
        }
        extern "C" fn frame(width: f32, _: f32, _: f32, _: f64) {
            if loom_access_active() {
                let names = if width > 400. { [c"Send", c"Mute"] } else { [c"Decline", c"Answer"] };
                for (part, name) in names.into_iter().enumerate() {
                    let flags = if part == 1 && HAS_FOCUS.get() { PRESS | FOCUSED } else { PRESS };
                    loom_access_node(9, part as u32, sample_info(1, flags), name.into(), c"".into(), c"".into());
                }
            }
        }
        extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
        extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
        extern "C" fn key(kind: u32, _: u32, _: u32) {
            KEYS.set(KEYS.get() + u32::from(kind == 0));
        }
        extern "C" fn edited(_: u32, _: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32) {}
        extern "C" fn place(_: u32, _: u32, _: u32) -> field::LoomHostRect {
            field::LoomHostRect::default()
        }
        extern "C" fn index(_: u32, _: f32, _: f32) -> u32 {
            u32::MAX
        }
        fn activate(cx: &mut VisualTestContext) {
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
            assert!(cx.update(|window, _| window.is_window_active()));
        }
        fn told(cx: &mut VisualTestContext) -> String {
            cx.update(|window, cx| {
                panes::enter(window);
                TREE.with_borrow_mut(Tree::forget);
                window.refresh();
                window.draw(cx).clear(cx);
                let update = window.last_a11y_tree_update().expect("the tree");
                let node = |id: NodeId| update.nodes.iter().find(|(at, _)| *at == id).map(|(_, node)| node);
                let focus = node(update.focus).expect("the focus");
                let focus = focus.active_descendant().map_or(focus, |id| node(id).expect("the control"));
                focus.label().map_or_else(|| format!("{:?}", focus.role()), str::to_owned)
            })
        }

        let _guard = media::tests::exclusive();
        window::forget();
        surface::recycle();
        window::install_hooks(frame, mouse, scroll, key);
        field::loom_host_text_input(edited, place, index);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let mut windows = [(480., "Mute"), (300., "Answer")].map(|(width, name)| {
            let handle = cx.open_window(size(px(width), px(320.)), window::screen_view);
            let mut visual = VisualTestContext::from_window(handle.into(), &cx);
            visual.simulate_accessibility_activation();
            visual.update(|window, _| window.set_a11y_debug_capture(true));
            (visual, name)
        });
        for (session, offered) in [(0, false), (1, false), (0, false), (2, true), (0, false)] {
            for (visual, name) in &mut windows {
                visual.update(|window, cx| {
                    panes::enter(window);
                    if offered {
                        field::loom_host_offer_field(session);
                    } else {
                        field::loom_host_field(session, c"a".into(), false, 1, 1, u32::MAX, u32::MAX, 0., 0., 1., 16.);
                    }
                    field::attend(window, cx);
                });
                activate(visual);
                assert_eq!(told(visual), *name, "session {session}");
                visual.simulate_click(point(px(5.), px(5.)), Modifiers::none());
                visual.deactivate_window();
                assert!(!visual.update(|window, _| window.is_window_active()));
                activate(visual);
                assert_eq!(told(visual), *name, "session {session}, back from another window");
                HAS_FOCUS.set(false);
                assert_eq!(told(visual), "Window", "session {session}, no control has the focus");
                HAS_FOCUS.set(true);
                KEYS.set(0);
                visual.simulate_keystrokes("escape");
                assert_eq!(KEYS.get(), 1, "session {session} of {name}");
            }
        }
        drop(windows);
        drop(cx);
        field::reset();
        window::forget();
        surface::recycle();
    }

    #[test]
    fn frames_in_a_row_describe_the_screen_at_a_steady_pace() {
        let _guard = crate::desktop::media::tests::exclusive();
        let mut tree = Tree::default();
        let mut described = vec![];
        for frame in 0..=25 {
            let now = f64::from(frame) / 100.;
            tree.begin(true, false, 2., now);
            if tree.updating {
                assert!(tree.current.nodes.is_empty());
                assert_eq!(tree.next_update(now), None);
                tree.current.push_node((7, 0), sample_info(1, PRESS), "Send", "", "");
                described.push(frame);
            } else {
                assert_eq!(tree.current.nodes.len(), 1);
                assert!(tree.next_update(now).is_some_and(|wait| wait <= UPDATE_PERIOD));
            }
        }
        assert_eq!(described, [0, 10, 20]);
        assert_eq!(tree.frames, 3, "a frame that changes nothing is not counted");

        tree.begin(true, false, 1., 0.26);
        assert!(tree.updating, "a new scale moves every element");
        tree.begin(false, false, 1., 0.27);
        assert!(!tree.updating && tree.current.nodes.is_empty());
        assert_eq!(tree.next_update(0.27), None);
        assert_eq!(tree.frames, 5, "a frame without a reader is counted");
        tree.begin(true, false, 1., 0.28);
        assert!(tree.updating, "a tool that has just connected waits for nothing");

        tree.begin(true, true, 1., 0.29);
        assert!(tree.updating && tree.screen_reader, "a screen reader that starts waits for nothing");
        tree.begin(true, true, 1., 0.3);
        assert!(!tree.updating && tree.screen_reader);
        tree.current.push_node((7, 0), sample_info(4, 0), "amber leaf", "", "");
        tree.begin(true, false, 1., 0.31);
        assert!(tree.updating && !tree.screen_reader && tree.current.nodes.is_empty());
        tree.begin(false, true, 1., 0.32);
        assert!(!tree.screen_reader, "without a tool nothing is read");

        tree.begin(true, true, 1., 0.33);
        tree.current.push_node((7, 0), sample_info(4, 0), "amber leaf", "", "");
        tree.shown.copy_from(&tree.current);
        tree.forget();
        assert!(tree.current.nodes.is_empty() && tree.shown.nodes.is_empty() && !tree.screen_reader);
    }

    #[test]
    fn surface_recycle_clears_accessibility_tree() {
        let _guard = crate::desktop::media::tests::exclusive();
        reset();
        TREE.with_borrow_mut(|tree| {
            tree.begin_frame(true, 2.0);
            tree.current
                .push_node((7, 0), sample_info(1, PRESS), "Send", "", "");
            tree.shown.copy_from(&tree.current);
            tree.ids.push(NodeId(1));
            tree.finish_frame();
        });
        assert!(!changed());
        surface::recycle();
        assert!(!loom_access_active());
        TREE.with_borrow_mut(|tree| {
            assert!(tree.current.nodes.is_empty());
            assert!(tree.shown.nodes.is_empty());
            assert!(tree.ids.is_empty());
            assert_eq!(tree.current.capacity_bytes(), 0);
            assert_eq!(tree.shown.capacity_bytes(), 0);
            assert_eq!(tree.ids.capacity(), 0);
            tree.begin_frame(true, 1.0);
            tree.current
                .push_node((7, 0), sample_info(1, PRESS), "Send", "", "");
        });
        assert!(changed());
        surface::recycle();
    }

    #[test]
    fn perform_handles_empty_clean_and_nul_text() {
        thread_local! {
            static CALLS: RefCell<Vec<(u64, u32, u32)>> = RefCell::default();
        }
        extern "C" fn capture(id: u64, part: u32, code: u32, _: f64, _: char_p::Raw) {
            CALLS.with_borrow_mut(|calls| calls.push((id, part, code)));
        }
        let previous = PERFORM.replace(Some(capture));
        CALLS.with_borrow_mut(Vec::clear);
        perform((1, 2), 3, 0., "");
        perform((4, 5), 6, 0., "plain");
        perform((7, 8), 9, 0., "a\0b");
        PERFORM.set(previous);
        assert_eq!(CALLS.take(), vec![(1, 2, 3), (4, 5, 6), (7, 8, 9)]);
    }
}
