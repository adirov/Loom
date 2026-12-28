use std::mem;

use loom_motion::{Point as Spot, Rect, Size as Extent, menu as placement};
use loom_runtime::{
    controls::{
        Point,
        batch::Input as Touch,
        keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
        menu::{AsciiMenuText, MenuAction, MenuKey, MenuKeyboard, equivalent, step},
        menu_events::{MenuContext, MenuEvent, MenuRoute, outside_monitor, route},
        submenu::{self, Activation, Arm, Focus, Load, Way, WayStep},
    },
    layout::box_model::Size,
    model::Frame,
    page::Surface,
};
use loom_tools::Value;

use crate::{
    rows::{Row, entries, key, key_entries, shown},
    sheet::Screen,
};

const MIN_WIDTH: f64 = 100.;
const CLICK_HEIGHT: f64 = 600.;
const HOVER_HEIGHT: f64 = 288.;
const SCREEN_MARGIN: f64 = 200.;
const HOVER_CLOSES: f64 = 0.1;
const SHORTCUT_DELAY: f64 = 0.02;
const PRESS_SLOP: f64 = 3.;

#[derive(Clone, Copy, Default)]
pub struct Style {
    hover: bool,
    outside: bool,
    submenus: bool,
    blocks: bool,
}

impl Style {
    pub fn named(name: &str) -> Self {
        match name {
            "app" => Self::default(),
            "document" => Self {
                outside: true,
                submenus: true,
                blocks: true,
                ..Self::default()
            },
            "hover" => Self {
                hover: true,
                ..Self::default()
            },
            _ => panic!("the style {name}"),
        }
    }

    fn height(self) -> f64 {
        if self.hover {
            HOVER_HEIGHT
        } else {
            CLICK_HEIGHT
        }
    }
}

pub struct Level {
    id: u64,
    pub page: Screen,
    pub rows: Vec<Row>,
    frame: Rect,
    parent: Option<usize>,
    source: Option<u64>,
    selected: Option<usize>,
    hovered: Option<usize>,
    armed: Option<usize>,
    opening: Option<u64>,
    hovering: Option<u64>,
    pending: Option<u64>,
    load: Option<Load>,
    way: Way,
}

impl Level {
    pub fn panel(&self) -> Rect {
        flipped(self.frame).inset(placement::INSET, placement::INSET)
    }

    fn row(&self, at: Spot) -> Option<usize> {
        self.rows_at(at, false).hovered
    }

    fn rows_at(&self, at: Spot, highlight: bool) -> submenu::Rows {
        let panel = self.panel();
        let local = Point {
            x: at.x - panel.min_x(),
            y: at.y - panel.min_y(),
        };
        submenu::rows(&entries(&self.rows), local, highlight, |row| {
            let frame = self.page.frame(&format!("menu.{row}"))?;
            Some(Frame {
                x: frame.min_x(),
                y: frame.min_y(),
                width: frame.width(),
                height: frame.height(),
            })
        })
    }

    fn highlight(&mut self, name: &str, row: Option<usize>) {
        self.page
            .set(name, &Value::Int(row.map_or(-1, |row| row as i64)));
    }

    fn select(&mut self, row: Option<usize>, reveals: bool) {
        if self.selected == row {
            return;
        }
        self.selected = row;
        self.highlight("selected", row);
        if let Some(row) = row.filter(|_| reveals) {
            self.page.reveal(&format!("menu.{row}"));
        }
    }

    fn hover(&mut self, row: Option<usize>) {
        if self.hovered != row {
            self.hovered = row;
            self.highlight("hovered", row);
        }
    }

    fn measure(&mut self, most: f64, window: Extent) -> Extent {
        let extra = SCREEN_MARGIN - 2. * placement::INSET;
        let screen = Point {
            x: window.width + extra,
            y: window.height + extra,
        };
        let mut natural = self.page.natural(f64::INFINITY);
        if let Some(limit) =
            submenu::width_limit(screen.x, MIN_WIDTH).filter(|limit| natural.width > *limit)
        {
            natural = self.page.natural(limit);
        }
        let natural = Point {
            x: natural.width,
            y: natural.height,
        };
        let (size, scrolls) = submenu::size(natural, MIN_WIDTH, most, screen, []);
        self.page.set("scrolls", &Value::Bool(scrolls));
        Extent {
            width: size.x,
            height: size.y,
        }
    }
}

fn point(at: Spot) -> Point {
    Point { x: at.x, y: at.y }
}

fn flipped(r: Rect) -> Rect {
    Rect::new(r.min_x(), -r.max_y(), r.width(), r.height())
}

enum Task {
    Open(u64, usize),
    Leave(u64, u64),
    Hover(u64, usize),
    Rest(u64),
    Shortcut(u64, usize, u64),
    Close,
}

struct Menu {
    stays: bool,
    button: Option<Rect>,
    keyboard: MenuKeyboard,
    keyboard_revision: u64,
    entries_revision: u64,
    interacted: bool,
    under: Option<u64>,
    closing: Option<u64>,
}

impl Menu {
    fn new(style: Style, stays: bool, button: Option<Rect>) -> Self {
        Self {
            stays,
            button,
            keyboard: MenuKeyboard::new(style.submenus),
            keyboard_revision: 0,
            entries_revision: 0,
            interacted: false,
            under: None,
            closing: None,
        }
    }
}

pub struct Player {
    rows: Vec<u8>,
    pub page: Screen,
    focus: Option<u32>,
    window: Extent,
    pub style: Style,
    menu: Menu,
    pub levels: Vec<Level>,
    outside: Option<MenuEvent>,
    held: Option<u64>,
    pub pointer: Spot,
    clock: f64,
    serial: u64,
    tasks: Vec<(f64, u64, Task)>,
    pub happened: Vec<String>,
}

impl Player {
    pub fn open(page: &[u8], rows: Vec<u8>, surface: Surface) -> Self {
        let Size { width, height } = surface.viewport;
        Self {
            rows,
            page: Screen::open(page, surface),
            focus: None,
            window: Extent { width, height },
            style: Style::named("document"),
            menu: Menu::new(Style::default(), false, None),
            levels: Vec::new(),
            outside: None,
            held: None,
            pointer: Spot::default(),
            clock: surface.now,
            serial: 0,
            tasks: Vec::new(),
            happened: Vec::new(),
        }
    }

    fn is_mirrored(&self) -> bool {
        self.page.surface.right_to_left
    }

    fn unique(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn after(&mut self, delay: f64, task: Task) -> u64 {
        let id = self.unique();
        self.tasks.push((self.clock + delay, id, task));
        id
    }

    fn cancel(&mut self, task: Option<u64>) {
        self.tasks.retain(|(_, id, _)| Some(*id) != task);
    }

    pub fn wait(&mut self, end: f64) {
        loop {
            let due = self
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, task)| task.0 <= end);
            let Some((at, _)) =
                due.min_by(|a, b| (a.1.0, a.1.1).partial_cmp(&(b.1.0, b.1.1)).unwrap())
            else {
                break;
            };
            let (time, _, task) = self.tasks.remove(at);
            self.clock = time;
            self.run(task);
        }
        self.clock = end;
    }

    fn run(&mut self, task: Task) {
        if !self.is_open() {
            return;
        }
        match task {
            Task::Open(id, row) => {
                let Some(at) = self.level(id) else { return };
                self.levels[at].opening = None;
                let pointer = self.pointer;
                if self.levels[at].row(pointer) == Some(row) {
                    self.present(at, row);
                }
            }
            Task::Leave(id, revision) => {
                let Some(at) = self.level(id).filter(|at| *at > 0) else {
                    return;
                };
                let pointer = self.pointer;
                let child = &self.levels[at];
                let over_parent =
                    child.parent.is_some() && self.levels[at - 1].row(pointer) == child.parent;
                if self.menu.keyboard_revision == revision
                    && !child.way.is_on()
                    && !child.panel().contains(pointer)
                    && !over_parent
                {
                    self.dismiss(at);
                }
            }
            Task::Hover(id, row) => {
                let Some(at) = self
                    .level(id)
                    .filter(|&at| self.levels[at].armed == Some(row))
                else {
                    return;
                };
                self.levels[at].hovering = None;
                let path = self.path(at, row);
                self.happened.push(format!("hover {path}"));
            }
            Task::Rest(id) => {
                let Some(at) = self.level(id) else { return };
                self.levels[at].opening = None;
                if let Some(child) = self.levels.get_mut(at + 1) {
                    child.way = Way::default();
                }
                self.enter(at);
            }
            Task::Shortcut(id, row, revision) => {
                let last = self.levels.len() - 1;
                if self.levels[last].id == id && self.menu.entries_revision == revision {
                    self.activate(last, row, false);
                }
            }
            Task::Close => self.close(),
        }
    }

    fn is_open(&self) -> bool {
        !self.levels.is_empty()
    }

    fn level(&self, id: u64) -> Option<usize> {
        self.levels.iter().position(|level| level.id == id)
    }

    fn over(&self) -> Option<usize> {
        self.levels
            .iter()
            .rposition(|level| level.panel().contains(self.pointer))
    }

    fn visible(&self) -> Rect {
        flipped(Rect::new(0., 0., self.window.width, self.window.height))
    }

    fn adjust(&self, frame: Rect, parent: Option<Rect>) -> Rect {
        let visible = self.visible();
        let placed = placement::adjusted(frame, visible, false, parent, self.is_mirrored());
        placement::constrained(
            placed,
            visible.inset(-placement::INSET, -placement::INSET),
            false,
        )
    }

    fn keep_inside(&self, frame: Rect, stays: bool) -> Rect {
        let shade = if stays {
            placement::MARGIN - placement::INSET
        } else {
            0.
        };
        placement::constrained(frame, self.visible().inset(shade, shade), false)
    }

    fn make(
        &mut self,
        rows: Vec<Row>,
        parent: Option<usize>,
        source: Option<u64>,
    ) -> (Level, Extent) {
        let surface = Surface {
            right_to_left: self.is_mirrored(),
            ..Surface::default()
        };
        let mut page = Screen::open(&self.rows, surface);
        page.set("items", &shown(&rows));
        let mut level = Level {
            id: self.unique(),
            page,
            rows,
            frame: Rect::default(),
            parent,
            source,
            selected: None,
            hovered: None,
            armed: None,
            opening: None,
            hovering: None,
            pending: None,
            load: None,
            way: Way::from(point(self.pointer)),
        };
        let size = level.measure(self.style.height(), self.window);
        level.page.resize(size.width, size.height);
        (level, placement::surface_size(size))
    }

    fn show(&mut self, rows: &Value, at: Spot, stays: bool, button: Option<Rect>) {
        let rows = Row::list(rows);
        if rows.is_empty() {
            return;
        }
        self.close();
        let (mut level, size) = self.make(rows, None, key("root"));
        let trigger = Spot { x: at.x, y: -at.y };
        let button = button.filter(|_| self.style.hover);
        let proposed = placement::root_frame(
            trigger,
            button.map(flipped),
            size,
            false,
            self.is_mirrored(),
        );
        level.frame = if stays {
            self.keep_inside(proposed, true)
        } else {
            self.adjust(proposed, None)
        };
        self.menu = Menu::new(self.style, stays, button);
        self.levels.push(level);
    }

    fn close(&mut self) {
        if !mem::take(&mut self.levels).is_empty() {
            self.tasks.clear();
            self.happened.push("close".into());
        }
    }

    fn path(&mut self, at: usize, row: usize) -> String {
        let parents: Vec<_> = self.levels[..=at]
            .iter()
            .map(|level| level.parent)
            .collect();
        let mut path = Vec::new();
        submenu::menu_path(&parents, row, &mut path);
        path.iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn activate(&mut self, at: usize, row: usize, mouse: bool) {
        let Some(entry) = self.levels[at].rows.get(row).map(Row::entry) else {
            return;
        };
        match submenu::activate(entry, mouse) {
            Activation::Ignore => (),
            Activation::Submenu(focus) => self.present_with(at, row, focus),
            Activation::Pick => {
                let path = self.path(at, row);
                self.happened.push(format!("pick {path}"));
                self.close();
            }
        }
    }

    fn present_with(&mut self, at: usize, row: usize, focus: Focus) {
        self.present(at, row);
        let submenus = self.style.submenus;
        let child = self.levels.last_mut().unwrap();
        if focus == Focus::Keyboard && child.parent == Some(row) {
            let keys = key_entries(&child.rows);
            let first = step(&keys, None, true, submenus);
            child.select(first, true);
        }
    }

    fn present(&mut self, at: usize, row: usize) {
        if let Some(child) = self.levels.get(at + 1) {
            if child.parent == Some(row) {
                return;
            }
            self.dismiss(at + 1);
        }
        let entry = self.levels[at].rows[row].clone();
        let source = entry.source();
        if entry.items.is_empty() {
            if entry.late && self.levels[at].load.is_none_or(|load| load.row != row) {
                let request = self.unique();
                let keyboard_revision = self.menu.keyboard_revision;
                let title = key(&entry.title).unwrap_or(0);
                let level = &mut self.levels[at];
                level.pending = Some(request);
                level.load = Some(Load {
                    request,
                    row,
                    title,
                    source,
                    keyboard_revision,
                });
                self.happened.push("load".into());
            }
            return;
        }
        let (mut child, size) = self.make(entry.items, Some(row), source);
        let parent = &mut self.levels[at];
        parent.select(Some(row), true);
        let panel = parent.panel();
        let item = parent
            .page
            .frame(&format!("menu.{row}"))
            .unwrap()
            .moved(panel.min_x(), panel.min_y());
        let outer = parent.frame;
        let proposed = placement::submenu_frame(flipped(item), item.size, size, self.is_mirrored());
        child.frame = self.adjust(proposed, Some(outer));
        self.levels.push(child);
    }

    fn loaded(&mut self, rows: &Value) {
        let rows = Row::list(rows);
        let pointer = self.pointer;
        let revision = self.menu.keyboard_revision;
        let Some(at) = self.levels.iter().position(|level| level.load.is_some()) else {
            return;
        };
        let level = &mut self.levels[at];
        let load = level.load.take().unwrap();
        let known = entries(&level.rows);
        if !load.accept(&mut level.pending, &known, !rows.is_empty()) {
            return;
        }
        level.rows[load.row].items = rows;
        level.rows[load.row].late = false;
        if let Some(focus) = load.focus(revision, || level.row(pointer), || level.selected) {
            self.present_with(at, load.row, focus);
        }
    }

    fn dismiss(&mut self, from: usize) {
        let levels = &mut self.levels;
        let clears = submenu::dismiss(
            from,
            levels.len(),
            || levels[from - 1].selected,
            || levels[from].parent,
        );
        let Some(clears) = clears else { return };
        let gone: Vec<_> = levels
            .drain(from..)
            .flat_map(|level| [level.opening, level.hovering])
            .collect();
        if clears {
            levels.last_mut().unwrap().select(None, true);
        }
        gone.into_iter()
            .filter(Option::is_some)
            .for_each(|task| self.cancel(task));
    }

    fn update(&mut self, rows: &Value) {
        let rows = Row::list(rows);
        let Some(level) = self.levels.first_mut() else {
            return;
        };
        if level.source != key("root") {
            return;
        }
        let (selected, hovered) = (level.selected, level.hovered);
        let previous = mem::replace(&mut level.rows, rows);
        let child = self.levels.get(1).and_then(|level| level.parent);
        let now = entries(&self.levels[0].rows);
        let plan = submenu::update(&now, &entries(&previous), 0, child, selected, hovered);
        if let Some(from) = plan.dismiss_from {
            self.dismiss(from);
        }
        self.menu.entries_revision += 1;
        for at in 0..self.levels.len() {
            if self.levels[at].hovering.is_some() {
                self.arm(at, None);
            }
        }
        if let Some(child) = self.levels.get_mut(1) {
            child.parent = plan.child;
        }
        let most = self.style.height();
        let window = self.window;
        let level = &mut self.levels[0];
        let next = plan
            .selected
            .filter(|_| !plan.clear_selection && level.selected.is_some());
        level.select(next, false);
        if plan.clear_hover {
            level.hover(None);
        }
        level.page.set("items", &shown(&level.rows));
        let size = level.measure(most, window);
        let frame = placement::resized_frame(level.frame, size);
        let stays = self.menu.stays;
        let frame = self.keep_inside(frame, stays);
        let level = &mut self.levels[0];
        level.frame = frame;
        let size = level.panel().size;
        level.page.resize(size.width, size.height);
        if let Some(row) = plan
            .gained_selected
            .filter(|row| self.levels[0].selected == Some(*row))
        {
            self.present(0, row);
        } else if let Some(row) = plan
            .gained_hovered
            .filter(|_| self.levels[0].opening.is_none())
        {
            self.schedule(0, row);
        }
    }

    fn arm(&mut self, at: usize, row: Option<usize>) {
        let level = &self.levels[at];
        let Some(action) = submenu::arm(row, level.armed, &entries(&level.rows), true) else {
            return;
        };
        let (id, old) = (level.id, level.hovering);
        self.cancel(old);
        let timer = match action {
            Arm::Cancel => None,
            Arm::Schedule(row) => Some(self.after(submenu::HOVER_DELAY, Task::Hover(id, row))),
        };
        let level = &mut self.levels[at];
        (level.armed, level.hovering) = (row, timer);
    }

    fn schedule(&mut self, at: usize, row: usize) {
        let id = self.levels[at].id;
        let timer = self.after(submenu::OPEN_DELAY, Task::Open(id, row));
        self.levels[at].opening = Some(timer);
    }

    fn stop_opening(&mut self, at: usize) {
        let timer = self.levels[at].opening.take();
        self.cancel(timer);
    }

    fn enter(&mut self, at: usize) {
        self.keep_hovering();
        self.levels[at].way = Way::default();
        if self.keeps_way(at) {
            return;
        }
        let pointer = self.pointer;
        let level = &self.levels[at];
        let rows = level.rows_at(pointer, true);
        let (known, selected) = (entries(&level.rows), level.selected);
        let child = self
            .levels
            .get(at + 1)
            .map(|child| (child.id, child.parent));
        let moved = submenu::pointer_move(rows, &known, selected, child.and_then(|child| child.1));
        self.levels[at].hover(moved.highlighted);
        self.arm(at, moved.highlighted);
        if moved.clears_selection {
            self.levels[at].select(None, true);
        }
        if let Some((id, _)) = child {
            if moved.leaves_submenu {
                let revision = self.menu.keyboard_revision;
                self.after(submenu::CLOSE_DELAY, Task::Leave(id, revision));
            } else {
                self.levels[at + 1].way = Way::from(point(pointer));
            }
        }
        self.stop_opening(at);
        if let Some(row) = moved.opening {
            self.schedule(at, row);
        }
    }

    fn keeps_way(&mut self, at: usize) -> bool {
        let pointer = point(self.pointer);
        let Some(child) = self.levels.get_mut(at + 1) else {
            return false;
        };
        let frame = child.panel();
        let frame = Frame {
            x: frame.min_x(),
            y: frame.min_y(),
            width: frame.width(),
            height: frame.height(),
        };
        let step = child.way.step(pointer, frame);
        if step == WayStep::Off {
            return false;
        }
        let parent = child.parent;
        self.levels[at].hover(parent);
        self.arm(at, parent);
        self.levels[at].select(parent, false);
        if step == WayStep::Ahead || self.levels[at].opening.is_none() {
            self.stop_opening(at);
            let id = self.levels[at].id;
            let timer = self.after(submenu::WAY_REST, Task::Rest(id));
            self.levels[at].opening = Some(timer);
        }
        true
    }

    fn exit(&mut self, at: usize) {
        self.levels[at].hover(None);
        self.arm(at, None);
        self.stop_opening(at);
        if self.style.hover {
            self.check_hover();
        }
    }

    fn keep_hovering(&mut self) {
        let timer = self.menu.closing.take();
        self.cancel(timer);
    }

    fn check_hover(&mut self) {
        let is_inside = self
            .menu
            .button
            .is_some_and(|button| button.contains(self.pointer))
            || self.over().is_some();
        if is_inside {
            self.keep_hovering();
        } else if self.menu.closing.is_none() {
            let timer = self.after(HOVER_CLOSES, Task::Close);
            self.menu.closing = Some(timer);
        }
    }

    fn route(&mut self, event: MenuEvent) -> MenuRoute {
        let in_menu = self.over().is_some();
        if !self.is_open() {
            return MenuRoute::Pass;
        }
        let context = MenuContext {
            hover: self.style.hover,
            consume_outside: self.style.outside,
            blocks_parent: self.style.blocks,
            in_menu,
            parent_event: !in_menu,
            ..MenuContext::default()
        };
        route(event, context, &mut self.menu.interacted, || false)
    }

    fn passes(&mut self, event: MenuEvent) -> bool {
        match self.route(event) {
            MenuRoute::Pass => true,
            MenuRoute::Swallow => false,
            MenuRoute::OutsideDrag => {
                self.outside = Some(event);
                self.close();
                false
            }
            MenuRoute::Close { swallow } | MenuRoute::CloseUnanimated { swallow } => {
                self.close();
                !swallow
            }
            MenuRoute::CloseAsync => {
                self.after(0., Task::Close);
                true
            }
            MenuRoute::CheckHover { swallow } => {
                self.check_hover();
                !swallow
            }
            MenuRoute::Key { .. } => unreachable!(),
        }
    }

    fn deliver(&mut self, at: Option<usize>, event: impl FnOnce(Point) -> Touch<'static>) {
        let Some(at) = at else {
            let focus = self.page.input(event(Point {
                x: self.pointer.x,
                y: self.pointer.y,
            }));
            self.focus = focus.unwrap_or(self.focus);
            return self.hear();
        };
        let pointer = self.pointer;
        let level = &mut self.levels[at];
        let panel = level.panel();
        let local = Point {
            x: pointer.x - panel.min_x(),
            y: pointer.y - panel.min_y(),
        };
        level.page.input(event(local));
        for (name, arguments) in mem::take(&mut level.page.calls) {
            if let ("menuPick", [Value::Int(row)]) = (&*name, &*arguments) {
                self.activate(at, *row as usize, true);
            }
        }
    }

    pub fn hear(&mut self) {
        for (name, arguments) in mem::take(&mut self.page.calls) {
            let rows = arguments.first().unwrap_or(&Value::Null);
            match &*name {
                "menu" => self.show(rows, self.pointer, false, None),
                "open" => {
                    let button = self.page.frame("opener").unwrap();
                    self.show(
                        rows,
                        Spot {
                            x: button.min_x(),
                            y: button.max_y(),
                        },
                        true,
                        Some(button),
                    );
                }
                "update" => self.update(rows),
                "loaded" => self.loaded(rows),
                _ => self.happened.push(name),
            }
        }
    }

    fn follows(&mut self, event: MenuEvent) -> bool {
        use MenuEvent::*;
        let Some(first) = self.outside else {
            return false;
        };
        let is_same = matches!(
            (first, event),
            (LeftDown, LeftDown | LeftUp) | (RightDown, RightDown | RightUp)
        );
        let (swallows, ends) = outside_monitor(is_same, false, matches!(event, LeftUp | RightUp));
        if ends {
            self.outside = None;
        }
        swallows
    }

    pub fn move_to(&mut self, place: Spot) {
        self.pointer = place;
        if self.is_open() {
            let over = self.over();
            let id = over.map(|at| self.levels[at].id);
            let before = mem::replace(&mut self.menu.under, id);
            if let Some(at) = before
                .filter(|_| before != id)
                .and_then(|id| self.level(id))
            {
                self.exit(at);
            }
            if let Some(at) = over {
                self.enter(at);
            }
        }
        if self.passes(MenuEvent::Moved) {
            self.deliver(self.over(), |point| Touch::Hover {
                point,
                leave_local: None,
                content_changed: false,
            });
        }
    }

    fn holder(&mut self) -> Option<Option<usize>> {
        let Some(id) = self.held else {
            return Some(None);
        };
        self.level(id).map(Some)
    }

    pub fn drag_to(&mut self, place: Spot) {
        self.pointer = place;
        let is_followed = self
            .outside
            .is_some_and(|first| outside_monitor(first == MenuEvent::LeftDown, true, false).0);
        if let Some(at) = self.holder().filter(|_| !is_followed) {
            self.deliver(at, |point| Touch::MovePress {
                point,
                threshold: PRESS_SLOP,
            });
        }
    }

    pub fn press(&mut self) {
        if !self.follows(MenuEvent::LeftDown) && self.passes(MenuEvent::LeftDown) {
            let over = self.over();
            self.held = over.map(|at| self.levels[at].id);
            self.deliver(over, |point| Touch::ClickPress { point, clicks: 1 });
            let is_on_field = self
                .page
                .frame("note")
                .is_some_and(|field| field.contains(self.pointer));
            if is_on_field && self.over().is_none() {
                self.focus_on("note");
            }
        }
    }

    pub fn focus_on(&mut self, id: &str) {
        self.focus = self.page.named(id);
        self.page.input(Touch::Focus(self.focus));
    }

    pub fn release(&mut self) {
        if !self.follows(MenuEvent::LeftUp) && self.passes(MenuEvent::LeftUp) {
            if let Some(at) = self.holder() {
                self.deliver(at, |point| Touch::Release {
                    point,
                    window_local: None,
                    cancelled: false,
                });
            }
        }
    }

    pub fn secondary(&mut self) {
        if !self.follows(MenuEvent::RightDown) && self.passes(MenuEvent::RightDown) {
            self.deliver(self.over(), |point| Touch::ContextMenu {
                point,
                segments: None,
            });
        }
        if !self.follows(MenuEvent::RightUp) {
            self.passes(MenuEvent::RightUp);
        }
    }

    fn keys<'k>(&mut self, press: impl FnOnce(&mut Menu, &Level, bool) -> MenuAction<'k>) -> bool {
        let is_mirrored = self.is_mirrored();
        let MenuRoute::Key {
            swallow_if_unhandled,
        } = self.route(MenuEvent::Key(0))
        else {
            return false;
        };
        if self.style.submenus {
            self.menu.keyboard_revision += 1;
            for at in 0..self.levels.len() {
                self.stop_opening(at);
                self.arm(at, None);
            }
        }
        let action = press(&mut self.menu, self.levels.last().unwrap(), is_mirrored);
        let at = self.levels.len() - 1;
        match action {
            MenuAction::Pass => return swallow_if_unhandled,
            MenuAction::Consume | MenuAction::Search(None) => (),
            MenuAction::Close => self.close(),
            MenuAction::Back(row) => {
                self.dismiss(at);
                let parent = self.levels.last_mut().unwrap();
                if row < parent.rows.len() {
                    parent.select(Some(row), true);
                }
            }
            MenuAction::Activate(row) => {
                self.levels[at].select(Some(row), true);
                self.activate(at, row, false);
            }
            MenuAction::Shortcut(key) => {
                let level = &self.levels[at];
                let (id, keys) = (level.id, key_entries(&level.rows));
                if let Some(row) = equivalent(&keys, key) {
                    let revision = self.menu.entries_revision;
                    self.levels[at].select(Some(row), true);
                    self.after(SHORTCUT_DELAY, Task::Shortcut(id, row, revision));
                }
            }
            MenuAction::Search(row) | MenuAction::Select(row) => self.levels[at].select(row, true),
        }
        true
    }

    pub fn key(&mut self, name: &str, is_held: impl Fn(&str) -> bool) {
        let modifiers = [
            ("shift", SHIFT),
            ("ctrl", CONTROL),
            ("alt", OPTION),
            ("cmd", COMMAND),
        ];
        let held = modifiers.iter().filter(|(name, _)| is_held(name));
        let flags = held.map(|(_, flag)| flag).sum();
        let taken = self.keys(|menu, level, rtl| {
            let keys = key_entries(&level.rows);
            let name = if name == "enter" { "return" } else { name };
            let shortcut = (flags == COMMAND).then(|| equivalent_key(name)).flatten();
            let key = MenuKey {
                name,
                flags,
                return_flags: Some(flags),
                shortcut,
                ..MenuKey::default()
            };
            let parent = level.parent;
            let action = menu.keyboard.press(
                &AsciiMenuText,
                key,
                &keys,
                level.selected,
                level.hovered,
                parent,
                rtl,
            );
            action.unwrap_or(MenuAction::Consume)
        });
        if !taken && name == "backspace" {
            self.write(|note| {
                note.pop();
            });
        }
    }

    pub fn letter(&mut self, text: &str) {
        let clock = self.clock;
        let taken = self.keys(|menu, level, _| {
            let keys = key_entries(&level.rows);
            let action =
                menu.keyboard
                    .type_text(&AsciiMenuText, text, clock, &keys, level.selected);
            action.unwrap_or(MenuAction::Consume)
        });
        if !taken {
            self.write(|note| note.push_str(text));
        }
    }

    fn write(&mut self, change: impl FnOnce(&mut String)) {
        if self.focused().as_deref() == Some("note") {
            let mut note = self.page.state("note").text();
            change(&mut note);
            self.page.set("note", &Value::string(&note));
        }
    }

    pub fn wheel(&mut self, distance: f64) {
        if self.passes(MenuEvent::Wheel) {
            let (page, id) = match self.over() {
                Some(at) => (&mut self.levels[at].page, "menu.list"),
                None => (&mut self.page, "list"),
            };
            if let Some(instance) = page.named(id) {
                page.input(Touch::ScrollBy { instance, distance });
            }
        }
    }

    pub fn focused(&self) -> Option<String> {
        self.page.id(self.focus?)
    }
}

fn equivalent_key(name: &str) -> Option<&'static str> {
    [("s", "⌘S"), ("c", "⌘C"), ("r", "⌘R"), ("e", "⌘E")]
        .into_iter()
        .find(|(key, _)| *key == name)
        .map(|(_, key)| key)
}
