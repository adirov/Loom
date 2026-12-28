use super::effects::{Cap, Fields, Join};
use super::motion::{Paces, Stage, Track, Turn};
use super::scene::{Effect, Pen, Scene, Shell, Step, Stroke};
use super::theme::Ink;
use super::{Affine, Grid};
use crate::{
    controls::{
        Point,
        segments::Transition,
        tab_elements::Elements,
        tab_feedback::Spring,
        tab_session::{Bar, Event, Group, Item, Lens, Report, Step as Move, Timed},
        tabs::{Geometry, Settings},
    },
    hashing::Map,
    layout::{page::PageLayout, tree::NIL},
    model::{Frame, TableRange, Value},
    session::Session,
    values::Result,
};
use loom_glass::{Rect, lens_motion::LensSprings, rect_ops};

const PICKUP_RADIUS: f64 = 28.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabLook {
    pub command: u32,
    pub frame: Frame,
    pub bar: Frame,
    pub size: [f64; 2],
    pub optics: f64,
    pub lift: f64,
    pub opacity: f64,
    pub dark: bool,
    pub whole: bool,
}

impl TabLook {
    pub fn is_raised(&self) -> bool {
        self.optics > 0.001
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shown {
    pub frame: Frame,
    size: [f64; 2],
    pub optics: f64,
    pub lift: f64,
}

pub(super) struct Slide {
    springs: LensSprings,
    goal: Option<(Frame, f64)>,
    shown: Option<Shown>,
}

impl Slide {
    pub fn new(follows_tabs: bool) -> Self {
        Self {
            springs: LensSprings::new(follows_tabs),
            goal: None,
            shown: None,
        }
    }

    pub fn aim(&mut self, frame: Frame, progress: f64, animated: bool, now: f64) {
        if self.goal == Some((frame, progress)) {
            return;
        }
        self.goal = Some((frame, progress));
        let rect = Rect::new(frame.x, frame.y, frame.width, frame.height);
        if !self.springs.is_placed() {
            self.springs.place(rect, 0.);
        }
        if animated {
            self.springs.move_to(rect, progress, now);
        } else {
            self.springs.place(rect, progress);
        }
    }

    fn follow(&mut self, now: f64) -> bool {
        let (shown, moves) = self.look(now);
        self.shown = Some(shown);
        moves
    }

    pub fn look(&mut self, now: f64) -> (Shown, bool) {
        self.springs.start(now);
        let plain = self.springs.frame(now, None);
        let rect = self.springs.flexed(plain, now, None, rect_ops::mid_x);
        let shown = Shown {
            frame: Frame {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            },
            size: [plain.width, plain.height],
            optics: self.springs.optics(now, None),
            lift: self.springs.progress(now, None),
        };
        (shown, !self.springs.is_settled(now))
    }
}

struct TabGroup {
    name: String,
    overlap: f64,
    settings: Settings,
    elements: Elements,
    group: u32,
    container: u32,
    items: Vec<u32>,
    ids: Vec<String>,
    keys: Vec<u64>,
    size: [f64; 2],
    origin: Point,
    bar: Bar,
    place: Track<[f64; 4]>,
    radius: f64,
    pill: Track<f64>,
    plate: Track<f64>,
    moves: Map<u64, Track<[f64; 2]>>,
    picked: Frame,
    picked_plate: Track<f64>,
    lens: Option<Slide>,
    picked_lens: Option<Slide>,
    stretch: Track<[f64; 4]>,
    reduced: bool,
    now: f64,
    is_stale: bool,
    reports: Vec<Report>,
    grabs: bool,
}

fn sides(frame: Frame) -> [f64; 4] {
    [frame.x, frame.y, frame.width, frame.height]
}

const UNPRESSED: [f64; 4] = [1., 1., 0., 0.];

impl TabGroup {
    fn new(name: &str, elastic: bool) -> Self {
        Self {
            name: name.into(),
            overlap: 0.,
            settings: Settings::default(),
            elements: Elements::default(),
            group: NIL,
            container: NIL,
            items: Vec::new(),
            ids: Vec::new(),
            keys: Vec::new(),
            size: [0.; 2],
            origin: Point::default(),
            bar: Bar::new(elastic),
            place: Track::new([0.; 4]),
            radius: 0.,
            pill: Track::new(1.),
            plate: Track::new(0.),
            moves: Map::default(),
            picked: Frame::default(),
            picked_plate: Track::new(0.),
            lens: None,
            picked_lens: None,
            stretch: Track::new(UNPRESSED),
            reduced: false,
            now: 0.,
            is_stale: true,
            reports: Vec::new(),
            grabs: false,
        }
    }

    fn read(&mut self, session: &Session<'_>, page: &PageLayout) -> Result<()> {
        let is_found = self.elements.sync(session, &self.name)?;
        let element = |instance: Option<u32>| {
            instance
                .and_then(|i| page.element(i as usize))
                .unwrap_or(NIL)
        };
        self.group = element(self.elements.group.filter(|_| is_found));
        self.container = element(self.elements.container.filter(|_| is_found));
        self.items.clear();
        self.ids.clear();
        self.keys.clear();
        for &item in &self.elements.items {
            let Some(e) = page.element(item as usize) else {
                continue;
            };
            self.items.push(e);
            self.ids
                .push(self.elements.id(session.values(), item)?.into());
            self.keys.push(page.identity(e).0);
        }
        Ok(())
    }

    fn follows_tabs(&self) -> bool {
        self.container != self.group
    }

    fn follow(
        &mut self,
        page: &PageLayout,
        stage: Option<Stage>,
        grid: Grid,
        has_lens: bool,
    ) -> bool {
        let time = stage.map_or(0., |stage| stage.time);
        if !self.bar.needs_resume() {
            self.now = time;
        }
        let reduced = stage.is_none_or(|stage| stage.reduces_motion);
        if self.bar.state.reordering().is_none() && self.picked_plate.value(self.now) == 0. {
            self.bar.drop_pickup();
        }
        if self.group == NIL {
            self.bar.leave();
            self.apply();
            self.is_stale = false;
            return false;
        }
        let node = page.layout.tree.n(self.group);
        let [left, top] = page.element_origin(self.group);
        let [x, y] = page.element_origin(self.container);
        self.size = [node.frame.width, node.frame.height];
        self.origin = Point {
            x: x - left,
            y: y - top,
        };
        let items: Vec<_> = self
            .items
            .iter()
            .map(|&e| {
                let [left, top] = page.element_origin(e);
                let offset = page.poses.get(&e).map_or([0.; 2], |pose| pose.offset);
                Item {
                    rest: Frame {
                        x: left - x,
                        y: top - y,
                        ..page.layout.tree.n(e).frame
                    },
                    shown_offset: Some(self.shown(e, page).map_or(0., |[offset, _]| offset)),
                    offset: Point {
                        x: offset[0],
                        y: offset[1],
                    },
                }
            })
            .collect();
        let group = Group {
            key: page.identity(self.group).0,
            settings: self.settings,
            geometry: Geometry {
                width: self.size[0],
                height: self.size[1],
                scale: grid.density(),
                rtl: page.layout.right_to_left,
                overlap: self.overlap,
            },
            origin: self.origin,
            lens: if has_lens { Lens::Glass } else { Lens::Flat },
            locked: self.elements.locked,
            reduced,
        };
        if !self.settings.hidden && self.lens.is_some() != has_lens {
            self.lens = has_lens.then(|| Slide::new(self.follows_tabs()));
        }
        let ids: Vec<_> = self.ids.iter().map(String::as_str).collect();
        self.bar.sync(group, &self.keys, &ids, &items);
        if self.bar.needs_resume() {
            self.bar.resume();
        }
        self.apply();
        self.now = time;
        if std::mem::replace(&mut self.reduced, reduced) != reduced {
            self.send(Event::DisplayChanged, self.now);
        }
        self.is_stale = false;
        self.settle()
    }

    fn settle(&mut self) -> bool {
        let now = self.now;
        let mut moves = self.place.settle(now) | self.pill.settle(now) | self.plate.settle(now);
        moves |= self.stretch.settle(now) | self.picked_plate.settle(now);
        self.moves.retain(|_, track| {
            let runs = track.settle(now);
            moves |= runs;
            runs || track.value(now) != [0., 1.]
        });
        for lens in [&mut self.lens, &mut self.picked_lens]
            .into_iter()
            .flatten()
        {
            moves |= lens.follow(now);
        }
        moves
    }

    fn send(&mut self, event: Event, now: f64) {
        self.now = now;
        let moves = &self.moves;
        self.bar.show(
            self.keys
                .iter()
                .map(|key| moves.get(key).map_or(0., |track| track.value(now)[0])),
        );
        self.bar.batch(&[Timed { now, event }]);
        if self.bar.needs_resume() && !matches!(event, Event::Release(_)) {
            self.bar.resume();
        }
        self.apply();
        self.is_stale = true;
    }

    fn apply(&mut self) {
        let now = self.now;
        for step in std::mem::take(&mut self.bar.steps) {
            match step {
                Move::Attach => self.moves.retain(|key, _| self.keys.contains(key)),
                Move::Leave => self.moves.clear(),
                Move::Pose(index, pose, transition, from) => {
                    let track = self
                        .moves
                        .entry(self.keys[index])
                        .or_insert(Track::new([0., 1.]));
                    if let Some(from) = from {
                        *track = Track::new([from, pose.scale]);
                    }
                    track.aim(
                        [pose.offset, pose.scale],
                        Paces::of(transition.curve(), now),
                        false,
                        now,
                    );
                }
                Move::Mark(mark, transition) => {
                    let fade = match transition {
                        Transition::Spring(duration) | Transition::EaseOut(duration) => {
                            Transition::EaseOut(duration)
                        }
                        Transition::Immediate => Transition::Immediate,
                    };
                    let fade = Paces::of(fade.curve(), now);
                    let is_animated = transition != Transition::Immediate;
                    self.radius = mark.frame.height / 2.;
                    self.place.aim(
                        sides(mark.frame),
                        Paces::of(transition.curve(), now),
                        false,
                        now,
                    );
                    if let Some(lens) = &mut self.lens {
                        lens.aim(
                            mark.frame,
                            f64::from(u8::from(mark.lifted)),
                            is_animated,
                            now,
                        );
                    }
                    let shows = if self.lens.is_some() {
                        mark.lens
                    } else {
                        mark.pill
                    };
                    self.pill.aim(f64::from(u8::from(shows)), fade, false, now);
                    self.plate
                        .aim(f64::from(u8::from(mark.plate)), fade, false, now);
                }
                Move::Stretch(stretch, spring) => {
                    let stretch = stretch.unwrap_or_default();
                    let target = [
                        stretch.scale.x,
                        stretch.scale.y,
                        stretch.translation.x,
                        stretch.translation.y,
                    ];
                    match spring.map(Spring::curve) {
                        Some(curve) => {
                            _ = self
                                .stretch
                                .aim(target, Paces::of(Some(curve), now), false, now)
                        }
                        None => self.stretch = Track::new(target),
                    }
                }
                Move::Carry(frame) => {
                    let follows_tabs = self.follows_tabs();
                    self.picked = frame;
                    self.picked_plate = Track::new(1.);
                    if self.lens.is_some() {
                        self.picked_lens
                            .get_or_insert_with(|| Slide::new(follows_tabs))
                            .aim(frame, 1., false, now);
                    }
                }
                Move::Land(frame, transition) => {
                    self.picked_plate
                        .aim(0., Paces::of(transition.curve(), now), false, now);
                    if let Some(lens) = &mut self.picked_lens {
                        lens.aim(frame, 0., true, now);
                    }
                }
                Move::Drop => self.picked_lens = None,
                Move::Report(report) => self.reports.push(report),
                Move::Grab(grabs) => self.grabs = grabs,
                Move::Hold(_) | Move::Glow(_) | Move::Lift(_) => {}
            }
        }
    }

    fn shown(&self, e: u32, page: &PageLayout) -> Option<[f64; 2]> {
        self.moves
            .get(&page.identity(e).0)
            .map(|track| track.value(self.now))
    }
}

#[derive(Default)]
pub(crate) struct Tabs {
    read: Option<(u64, [u64; 3])>,
    group: Option<Box<TabGroup>>,
    pub(crate) flat: bool,
    awaiting_reply: bool,
}

impl Tabs {
    pub fn is_stale(&self) -> bool {
        self.group.as_ref().is_some_and(|tabs| tabs.is_stale)
    }

    pub fn is_held(&self) -> bool {
        self.group
            .as_ref()
            .is_some_and(|tabs| tabs.bar.state.gesture().is_some())
    }

    pub fn grabs(&self) -> bool {
        self.group.as_ref().is_some_and(|tabs| tabs.grabs)
    }

    pub fn element(&self) -> Option<u32> {
        self.group
            .as_ref()
            .map(|tabs| tabs.group)
            .filter(|&e| e != NIL)
    }

    pub fn hits(&self, point: Point) -> bool {
        self.group.as_ref().is_some_and(|tabs| tabs.bar.hits(point))
    }

    pub fn send(&mut self, event: Event, now: f64) {
        if let Some(tabs) = &mut self.group {
            tabs.send(event, now);
        }
    }

    pub fn take_reports(&mut self) -> Vec<Report> {
        self.group
            .as_mut()
            .map_or_else(Vec::new, |tabs| std::mem::take(&mut tabs.reports))
    }

    pub(super) fn marks_inside(&self, e: u32) -> bool {
        self.group
            .as_ref()
            .is_some_and(|tabs| tabs.container == e && (tabs.lens.is_some() || tabs.group == e))
    }

    pub(super) fn marks_below(&self, e: u32) -> bool {
        self.group
            .as_ref()
            .is_some_and(|tabs| tabs.container == e && tabs.lens.is_none() && tabs.group != e)
    }

    #[inline(always)]
    pub(super) fn picked(&self) -> Option<u32> {
        let tabs = self.group.as_ref()?;
        let index = tabs
            .keys
            .iter()
            .position(|&key| tabs.bar.pickup == Some(key))?;
        Some(tabs.items[index])
    }

    #[inline(always)]
    pub(super) fn shows(&self, e: u32) -> bool {
        self.group
            .as_ref()
            .is_some_and(|tabs| tabs.items.contains(&e))
    }
}

impl PageLayout {
    pub fn tab_item(&self, e: u32) -> Option<[f64; 2]> {
        let tabs = self.tabs.group.as_ref().filter(|tabs| tabs.items.contains(&e))?;
        let [offset, scale] = tabs.shown(e, self).unwrap_or([0., 1.]);
        Some([self.layout.tree.n(e).frame.x + offset, scale])
    }

    pub fn tab_marker(&self) -> Option<[f64; 13]> {
        let tabs = self.tabs.group.as_ref().filter(|tabs| !tabs.items.is_empty())?;
        let now = tabs.now;
        let [x, y, width, height] = tabs.place.value(now);
        let pickup = tabs.picked;
        Some([
            x, y, width, height, tabs.radius, tabs.pill.value(now), tabs.plate.value(now),
            pickup.x, pickup.y, pickup.width, pickup.height, PICKUP_RADIUS,
            if tabs.bar.pickup.is_some() { tabs.picked_plate.value(now) } else { 0. },
        ])
    }

    pub(crate) fn note_tabs(&mut self, session: &Session<'_>) -> Result<()> {
        self.tabs.awaiting_reply = !session.effects().is_empty() && self.tabs.group.as_ref().is_some_and(|t| t.bar.needs_resume());
        let read = Some((session.revision(), self.shape()));
        if self.tabs.read == read {
            return Ok(());
        }
        self.tabs.read = read;
        let Some(meta @ Value::Record(_)) = session.document().meta else {
            self.tabs.group = None;
            return Ok(());
        };
        let fields = Fields {
            values: session.values(),
            record: meta,
        };
        let text = |name| match fields.find(name)? {
            Some(Value::String(text)) => fields.values.string(text).map(Some),
            _ => Ok(None),
        };
        let Some(name) = text("tabGroup")?.filter(|name| !name.is_empty()) else {
            self.tabs.group = None;
            return Ok(());
        };
        let mut tabs = match self.tabs.group.take() {
            Some(tabs) if tabs.name == name => tabs,
            _ => Box::new(TabGroup::new(
                name,
                fields.find("tabGroupElasticSelection")? == Some(Value::Bool(true)),
            )),
        };
        tabs.overlap = fields.input("tabGroupOverlap")?.double().unwrap_or(0.);
        let state = session.state_named(text("tabGroupState")?.unwrap_or("tabGroup"));
        tabs.settings = Settings::read(fields.values, state.unwrap_or(Value::Null))?;
        tabs.read(session, self)?;
        self.tabs.group = Some(tabs);
        Ok(())
    }

    pub(super) fn follow_tabs(&mut self, stage: Option<Stage>, grid: Grid, has_lens: bool) -> bool {
        let Some(mut tabs) = self.tabs.group.take() else {
            return false;
        };
        let moves = self.tabs.awaiting_reply || tabs.follow(self, stage, grid, has_lens && !self.tabs.flat);
        self.tabs.group = Some(tabs);
        moves
    }

    pub(super) fn tab_pose(&self, e: u32, frame: Frame, pose: Option<Affine>) -> Option<Affine> {
        let tabs = self.tabs.group.as_ref();
        let Some([offset, scale]) = tabs.and_then(|tabs| tabs.shown(e, self)) else {
            return pose;
        };
        let turn = Turn {
            scale: [scale; 2],
            angle: 0.,
            offset: [offset, 0.],
        };
        let tab = self.turned(e, turn, frame);
        Some(pose.map_or(tab, |pose| pose.then(tab)))
    }

    pub(super) fn tab_press(&self, e: u32, frame: Frame, pose: Option<Affine>) -> Option<Affine> {
        let tabs = self.tabs.group.as_ref().filter(|tabs| tabs.group == e);
        let press = tabs.map(|tabs| tabs.stretch.value(tabs.now));
        let Some([x, y, right, down]) = press.filter(|&press| press != UNPRESSED) else {
            return pose;
        };
        let turn = Turn {
            scale: [x, y],
            angle: 0.,
            offset: [right, down],
        };
        let press = self.turned(e, turn, frame);
        Some(pose.map_or(press, |pose| press.then(pose)))
    }

    pub(super) fn mark_inside(&self, e: u32, origin: [f64; 2], into: &mut Scene) {
        if self.tabs.marks_inside(e) {
            self.put_tab_marker(e, origin, into);
        }
    }

    pub(super) fn mark_below(&self, e: u32, [x, y]: [f64; 2], into: &mut Scene) {
        if self.tabs.marks_below(e) {
            let frame = self.layout.tree.n(e).frame;
            self.put_tab_marker(e, [x + frame.x, y + frame.y], into);
        }
    }

    fn put_tab_marker(&self, e: u32, [x, y]: [f64; 2], into: &mut Scene) {
        let Some(tabs) = self
            .tabs
            .group
            .as_ref()
            .filter(|tabs| !tabs.items.is_empty())
        else {
            return;
        };
        let pen = &mut Pen {
            element: e,
            instance: self.instance_of(e),
            unseen: false,
            into,
        };
        let now = tabs.now;
        let placed = |frame: Frame| Frame {
            x: frame.x + x,
            y: frame.y + y,
            ..frame
        };
        let opacity = tabs.pill.value(now);
        if let Some(shown) = tabs.lens.as_ref().and_then(|lens| lens.shown) {
            return self.put_tab_lens(tabs, shown, opacity, [x, y], pen);
        }
        let [left, top, width, height] = tabs.place.value(now);
        let frame = placed(Frame {
            x: left,
            y: top,
            width,
            height,
        });
        self.put_tab_pill(shell(frame, tabs.radius), opacity, pen);
        let picked = if tabs.bar.pickup.is_some() {
            tabs.picked_plate.value(now)
        } else {
            0.
        };
        self.put_tab_plate(shell(frame, tabs.radius), tabs.plate.value(now), pen);
        self.put_tab_plate(shell(placed(tabs.picked), PICKUP_RADIUS), picked, pen);
    }

    pub(super) fn hosts_tab(&self, e: u32, tab: u32) -> bool {
        let tree = &self.layout.tree;
        let mut above = tree.n(tab).parent;
        while above != NIL && tree.n(above).kind.transparent() {
            above = tree.n(above).parent;
        }
        above == e
    }

    pub(super) fn put_picked_tab(&self, item: u32, [x, y]: [f64; 2], pen: &mut Pen<'_>) {
        let Some(tabs) = &self.tabs.group else { return };
        let Some(shown) = tabs.picked_lens.as_ref().and_then(|lens| lens.shown) else {
            return;
        };
        let [left, top] = self.element_origin(tabs.container);
        let [right, down] = self.element_origin(self.layout.tree.n(item).parent);
        self.put_tab_lens(tabs, shown, 1., [x + left - right, y + top - down], pen);
    }

    fn put_tab_lens(
        &self,
        tabs: &TabGroup,
        shown: Shown,
        opacity: f64,
        [x, y]: [f64; 2],
        pen: &mut Pen<'_>,
    ) {
        let glass = self
            .effects
            .get(&tabs.group)
            .and_then(|effects| effects.glass())
            .filter(|glass| glass.lens);
        let frame = Frame {
            x: shown.frame.x + x,
            y: shown.frame.y + y,
            ..shown.frame
        };
        let look = TabLook {
            command: pen.scene().commands.len() as u32,
            frame,
            bar: Frame {
                x: x - tabs.origin.x,
                y: y - tabs.origin.y,
                width: tabs.size[0],
                height: tabs.size[1],
            },
            size: shown.size,
            optics: shown.optics,
            lift: shown.lift,
            opacity,
            dark: glass.map_or(self.theme.dark, |glass| glass.dark),
            whole: !tabs.follows_tabs(),
        };
        let is_put = self.put_tab_pill(shell(frame, f64::INFINITY), opacity, pen);
        if is_put
            && (look.whole && opacity == 1. || !look.whole && (glass.is_some() || look.is_raised()))
        {
            pen.scene().tabs.push(look);
        }
    }

    fn put_tab_pill(&self, shell: Shell, opacity: f64, pen: &mut Pen<'_>) -> bool {
        let is_seen = opacity > 0. && !super::list::empty(shell.frame);
        if is_seen {
            let alpha = if self.theme.dark { 0.12 } else { 0.08 };
            pen.put(Step::Fill {
                shell,
                color: self.solid("text", alpha * opacity),
            });
        }
        is_seen
    }

    fn put_tab_plate(&self, shell: Shell, opacity: f64, pen: &mut Pen<'_>) {
        if opacity <= 0. {
            return;
        }
        let level = pen.level();
        if opacity != 1. {
            pen.open(Effect::Opacity(opacity));
        }
        pen.open(Effect::Shadow {
            offset: [0., 2.],
            radius: 10.,
            color: [0., 0., 0., 0.2],
        });
        pen.put(Step::Fill {
            shell,
            color: self.solid("card", 0.85),
        });
        let color = self.solid("text", 0.1);
        let (cap, join) = (Cap::Butt, Join::Miter);
        pen.put(Step::Border {
            shell,
            stroke: Stroke {
                width: 0.5,
                color,
                dash: TableRange::default(),
                phase: 0.,
                trim: None,
                cap,
                join,
            },
        });
        pen.close(level);
    }

    fn solid(&self, token: &str, alpha: f64) -> [f64; 4] {
        let [red, green, blue, _] = self.theme.color(Ink::NONE, token);
        [red, green, blue, alpha]
    }
}

fn shell(frame: Frame, radius: f64) -> Shell {
    let half = frame.width.min(frame.height).max(0.) / 2.;
    Shell {
        frame,
        radii: [radius.min(half); 4],
        smooth: true,
    }
}
