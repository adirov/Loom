use super::effects::{Cap, Fields, Join, MaskKind};
use super::mask::MaskOperand;
use super::motion::{Paces, Stage, Track, Turn};
use super::rect_mask::Window;
use super::scene::{Command, Effect, Pen, Scene, Shell, Step, Stroke};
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
use loom_glass::{Rect, Size, lens_motion::LensSprings, press::{Press, PressState}, rect_ops, tab_lens::TabLens};
use loom_motion::element_transition::Pose;
use std::ops::Range;

const PICKUP_RADIUS: f64 = 28.;
const INK_REACH: f64 = 16.;
const INK_SEAM: f64 = 1.;
const GLASS_FRAME: f64 = 1. / 120.;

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
    pub row: Frame,
    pub on_glass: bool,
    pub picked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabInk {
    pub color: super::Rgba,
    pub is_selected: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabParts {
    pub items: Vec<(u32, Frame)>,
    pub icons: Vec<u32>,
    pub inks: Option<[super::Rgba; 2]>,
    pub press: Option<TabPress>,
    pub whole: bool,
    pub(super) marker: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabPress {
    pub element: u32,
    pub stretch: [f64; 2],
    pub radius: f64,
    pub glow: Option<PressState>,
}

impl TabParts {
    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.icons.clear();
        self.inks = None;
        self.press = None;
        self.whole = false;
        self.marker = 0..0;
    }

    pub fn inks_for(&self, look: &TabLook) -> Option<[TabInk; 2]> {
        let colors = self.inks.filter(|_| !look.picked && !look.whole)?;
        Some([false, true].map(|is_selected| TabInk { color: colors[usize::from(is_selected)], is_selected }))
    }
}

impl TabInk {
    pub fn inked(&self, step: Step) -> Option<Step> {
        let [red, green, blue, alpha] = self.color;
        let mix = |color: super::Rgba| [red, green, blue, alpha * color[3]];
        match step {
            Step::Fill { shell, color } => Some(Step::Fill { shell, color: mix(color) }),
            Step::Border { shell, stroke } => Some(Step::Border { shell, stroke: Stroke { color: mix(stroke.color), ..stroke } }),
            Step::Path { path, frame, fits, fill, even_odd, stroke } => Some(Step::Path {
                path,
                frame,
                fits,
                fill: fill.map(mix),
                even_odd,
                stroke: stroke.map(|stroke| Stroke { color: mix(stroke.color), ..stroke }),
            }),
            _ => None,
        }
    }
}

fn is_shown(step: Step) -> bool {
    match step {
        Step::Fill { color, .. } => color[3] > 0.,
        Step::Border { stroke, .. } => stroke.color[3] > 0.,
        Step::Path { fill, stroke, .. } => fill.is_some_and(|color| color[3] > 0.) || stroke.is_some_and(|stroke| stroke.color[3] > 0.),
        _ => false,
    }
}

impl TabLook {
    pub fn reach(&self) -> Frame {
        Frame {
            x: self.row.x - INK_REACH,
            y: self.row.y - INK_REACH,
            width: self.row.width + 2. * INK_REACH,
            height: self.row.height + 2. * INK_REACH,
        }
    }

    pub fn is_raised(&self) -> bool {
        self.optics > 0.001
    }

    pub fn lens(&self) -> Shell {
        shell(self.frame, f64::INFINITY)
    }

    pub fn magnification(&self) -> f64 {
        let Frame { x, y, width, height } = self.frame;
        TabLens::new(Rect::new(x, y, width, height), Size::new(self.size[0], self.size[1]), self.optics, self.lift).magnification()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shown {
    pub frame: Frame,
    size: [f64; 2],
    pub optics: f64,
    pub lift: f64,
}

#[derive(Clone)]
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
    icons: Vec<u32>,
    inks: Option<[String; 2]>,
    colors: Option<[super::Rgba; 2]>,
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
    stretch_end: f64,
    stretch_spring: Option<Spring>,
    glow: Option<Press>,
    on_glass: bool,
    reduced: bool,
    now: f64,
    is_stale: bool,
    reports: Vec<Report>,
    grabs: bool,
}

fn sides(frame: Frame) -> [f64; 4] {
    [frame.x, frame.y, frame.width, frame.height]
}

const FLEX_PRESS: loom_glass::spring::Spring = loom_glass::spring::Spring::FLEX_PRESS;
const UNPRESSED: [f64; 4] = [1., 1., 0., 0.];

fn bar_glow(height: f64) -> Press {
    let p = ((height - 44.) / 116.).clamp(0., 1.);
    let mut glow = Press::new(1., 0.3 - 0.1 * p, 1. - p, FLEX_PRESS, FLEX_PRESS);
    glow.glow_base_size = 1.5 * height;
    glow.glow_is_white = true;
    glow.drag_glow_distance = 50.;
    glow
}

fn glow_moves(glow: &Press, time: f64) -> bool {
    let now = glow.state(time);
    [0.02, 0.05, 0.11].into_iter().any(|offset| {
        let later = glow.state(time + offset);
        let center = [later.glow_center.x - now.glow_center.x, later.glow_center.y - now.glow_center.y];
        (later.scale - now.scale).abs() > 1e-4
            || (later.glow_opacity - now.glow_opacity).abs() > 1e-3
            || (later.big_glow_opacity - now.big_glow_opacity).abs() > 1e-3
            || (later.glow_size - now.glow_size).abs() > 0.05
            || center[0].hypot(center[1]) > 0.05
    })
}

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
            icons: Vec::new(),
            inks: None,
            colors: None,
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
            stretch_end: 0.,
            stretch_spring: None,
            glow: None,
            on_glass: false,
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
        self.icons.clear();
        self.icons.extend(self.elements.icons.iter().filter_map(|&icon| page.element(icon as usize)));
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
        has_glass: bool,
    ) -> bool {
        let has_lens = has_glass && !page.tabs.flat;
        let time = stage.map_or(0., |stage| stage.time);
        if !self.bar.needs_resume() {
            self.now = time;
        }
        let reduced = stage.is_none_or(|stage| stage.reduces_motion != page.tabs.turns_motion);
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
        self.on_glass = has_glass && page.tab_glass(self.group).is_some();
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
        if self.stretch.runs() && now >= self.stretch_end {
            self.stretch = Track::new(*self.stretch.target());
        }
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
        moves |= self.glow.as_ref().is_some_and(|glow| glow_moves(glow, now));
        self.glow.take_if(|glow| !glow.is_pressed() && !glow.state(now).active);
        moves
    }

    fn glow(&mut self, point: Option<Point>, now: f64) {
        let Some(point) = point.map(|p| loom_glass::Point::new(p.x, p.y)) else {
            if let Some(glow) = &mut self.glow {
                glow.end_press(glow.pointer(), now);
            }
            return;
        };
        if let Some(glow) = self.glow.as_mut().filter(|glow| glow.is_pressed()) {
            return glow.drag(point, now);
        }
        if self.on_glass {
            self.glow.insert(bar_glow(self.size[1])).press(point, now);
        }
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
                    let Some(curve) = spring.map(Spring::curve) else {
                        self.stretch = Track::new(target);
                        continue;
                    };
                    if *self.stretch.target() == target {
                        continue;
                    }
                    let from = self.stretch.value(now);
                    let distance = |i: usize| (from[i] - target[i]).abs() * self.size[i] + (from[i + 2] - target[i + 2]).abs();
                    let way = distance(0).max(distance(1));
                    let mut length = curve.duration;
                    while length > 0. && way * (1. - curve.progress(length - GLASS_FRAME)).abs() <= 0.05 {
                        length -= GLASS_FRAME;
                    }
                    self.stretch_spring = spring;
                    self.stretch_end = now + length;
                    self.stretch = Track::departing(from, target, curve, now);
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
                Move::Glow(point) => self.glow(point, now),
                Move::Hold(_) | Move::Lift(_) => {}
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
    pub(crate) turns_motion: bool,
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

    pub fn tab_stretch_curve(&self) -> Option<loom_motion::Curve> {
        let tabs = self.tabs.group.as_ref()?;
        tabs.stretch_spring.filter(|_| tabs.stretch.runs()).map(Spring::curve)
    }

    pub fn tab_interaction(&self) -> Option<(Option<[f64; 4]>, Option<bool>, bool)> {
        let tabs = self.tabs.group.as_ref()?;
        let target = *tabs.stretch.target();
        let stretch = (target != UNPRESSED || tabs.stretch.runs()).then_some(target);
        Some((stretch, tabs.glow.as_ref().map(Press::is_pressed), tabs.bar.state.reordering().is_some()))
    }

    pub fn tab_glow(&self) -> Option<(bool, [f64; 2])> {
        let glow = self.tabs.group.as_ref()?.glow.as_ref()?;
        Some((glow.is_pressed(), [glow.pointer().x, glow.pointer().y]))
    }

    pub fn tab_stretch(&self) -> Option<[f64; 4]> {
        let tabs = self.tabs.group.as_ref()?;
        Some(tabs.stretch.value(tabs.now))
    }

    pub fn tab_pose_for_item(&self, e: u32) -> Option<[f64; 2]> {
        self.tabs.group.as_ref()?.shown(e, self)
    }

    pub fn tab_lens(&self, time: f64) -> Option<([f64; 8], bool)> {
        let tabs = self.tabs.group.as_ref()?;
        let (shown, moves) = tabs.lens.clone()?.look(time);
        let f = shown.frame;
        Some(([f.x, f.y, f.width, f.height, shown.size[0], shown.size[1], shown.optics, shown.lift], moves))
    }

    pub fn picked_tab_lens(&self, time: f64) -> Option<[f64; 7]> {
        let tabs = self.tabs.group.as_ref()?;
        let (shown, _) = tabs.picked_lens.clone()?.look(time);
        let f = shown.frame;
        Some([f.x, f.y, f.width, f.height, shown.optics, shown.lift, f64::from(*tabs.pill.target() > 0.)])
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
        tabs.inks = text("tabGroupInk")?
            .zip(text("tabGroupSelectedInk")?)
            .map(|(neutral, selected)| [neutral.into(), selected.into()]);
        let state = session.state_named(text("tabGroupState")?.unwrap_or("tabGroup"));
        tabs.settings = Settings::read(fields.values, state.unwrap_or(Value::Null))?;
        tabs.read(session, self)?;
        self.tabs.group = Some(tabs);
        Ok(())
    }

    pub(super) fn follow_tabs(&mut self, stage: Option<Stage>, grid: Grid, has_glass: bool) -> bool {
        if self.tabs.awaiting_reply {
            if let Some(tabs) = &mut self.tabs.group {
                tabs.settle();
            }
            return true;
        }
        let Some(mut tabs) = self.tabs.group.take() else {
            return false;
        };
        tabs.colors = tabs.inks.as_ref().map(|names| {
            names.each_ref().map(|name| {
                let ink = self.theme.ink(name, false);
                self.theme.color(ink, name)
            })
        });
        let moves = tabs.follow(self, stage, grid, has_glass);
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

    pub(super) fn drawn_tab(&self, e: u32, entered: Option<Pose>) -> Option<Pose> {
        let tabs = self.tabs.group.as_ref();
        let shown = tabs.and_then(|tabs| tabs.shown(e, self));
        let Some([offset, scale]) = shown.filter(|shown| *shown != [0., 1.] && shown[1] > 0.) else {
            return entered;
        };
        let mut pose = entered.unwrap_or(Pose {
            opacity: 1.,
            scale: 1.,
            offset: Default::default(),
            blur_own: 0.,
            blur_radius: 0.,
        });
        pose.scale *= scale;
        pose.offset.x += offset;
        Some(pose)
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
            self.mark_tabs(e, origin, into);
        }
    }

    pub(super) fn mark_below(&self, e: u32, [x, y]: [f64; 2], into: &mut Scene) {
        if self.tabs.marks_below(e) {
            let frame = self.layout.tree.n(e).frame;
            self.mark_tabs(e, [x + frame.x, y + frame.y], into);
        }
    }

    pub(super) fn ink_tabs(&self, e: u32, into: &mut Scene) {
        let row = into.tab_parts.marker.end..into.commands.len();
        if !into.native_loops || !self.tabs.marks_inside(e) || row.end + 3 * row.len() + 4 > super::list::MAX_LAYERS {
            return;
        }
        let Some(look) = into.tabs.last().copied().filter(|look| into.tab_parts.marker.contains(&(look.command as usize))) else { return };
        let inks = into.tab_parts.inks_for(&look);
        let growth = if look.is_raised() && !look.picked && !look.whole { look.magnification() } else { 1. };
        if inks.is_none() && growth == 1. {
            return;
        }
        let inks = inks.map_or([None; 2], |inks| inks.map(Some));
        let lens = look.lens();
        let bounds = look.reach();
        let seam = if inks[1].is_some_and(|ink| ink.color[3] < 1.) { 0. } else { INK_SEAM };
        let hole = Window {
            frame: Frame {
                x: lens.frame.x - bounds.x + seam,
                y: lens.frame.y - bounds.y + seam,
                width: (lens.frame.width - 2. * seam).max(0.),
                height: (lens.frame.height - 2. * seam).max(0.),
            },
            radius: (lens.radii[0] - seam).max(0.),
            smooth: Some(lens.smooth),
            is_inverted: true,
        };
        let operand = into.masks.len();
        into.masks.push(MaskOperand::Path {
            trim: None,
            data: hole.outside(bounds, lens.smooth).into(),
            outline: Vec::new(),
            stroke: 0.,
            cap: Cap::Butt,
            join: Join::Miter,
            even_odd: true,
        });
        let around = Effect::Mask { kind: MaskKind::Path, bounds, stencil: u32::MAX, operand: operand as u32 };
        let instance = self.instance_of(e);
        for (ink, (part, growth)) in inks.into_iter().zip([(around, None), (Effect::Clip(lens), Some(growth))]) {
            let first = into.commands.len();
            for effect in [Effect::Replica { transform: Affine::moved(0., 0.), opacity: 1. }, part] {
                into.commands.push(Command { element: e, instance, step: Step::Group { effect, end: 0 } });
            }
            self.ink_row(row.clone(), ink, growth, look.is_raised(), into);
            let end = into.commands.len() as u32;
            for command in &mut into.commands[first..first + 2] {
                if let Step::Group { end: slot, .. } = &mut command.step {
                    *slot = end;
                }
            }
        }
        if into.commands.len() == row.end + 4 {
            into.commands.truncate(row.end);
            into.masks.truncate(operand);
        }
    }

    fn ink_row(&self, row: Range<usize>, ink: Option<TabInk>, growth: Option<f64>, is_raised: bool, into: &mut Scene) {
        let clear = TabInk { color: [0.; 4], is_selected: false };
        let mut open: Vec<(usize, usize, Option<usize>)> = Vec::new();
        let mut grown: Option<(u32, usize, usize)> = None;
        let mut at = row.start;
        while at < row.end {
            Self::close_inked(&mut open, &mut grown, at, into);
            let command = into.commands[at];
            let is_moved = into.loop_at(at).is_some();
            match command.step {
                Step::Group { effect: Effect::Transform(_) | Effect::Clip(_) | Effect::Opacity(_), end } if !is_moved => open.push((at, end as usize, None)),
                Step::Group { end, .. } => {
                    at = (end as usize).max(at + 1);
                    continue;
                }
                step => {
                    let inside = |part: u32| command.element == part || self.is_inside(command.element, part);
                    let is_icon = into.tab_parts.icons.iter().any(|&icon| inside(icon));
                    let item = into.tab_parts.items.iter().copied().find(|&(item, _)| inside(item)).filter(|_| is_raised);
                    let copy = match ink.filter(|_| is_icon) {
                        Some(ink) => ink.inked(step),
                        None => Some(step).filter(|_| is_raised && (is_icon || item.is_some()) && is_shown(step)),
                    };
                    if let Some(copy) = copy.filter(|_| !is_moved) {
                        if growth.is_some() {
                            into.commands[at].step = clear.inked(step).unwrap_or(step);
                        }
                        if grown.is_some_and(|(shown, ..)| item.is_none_or(|(next, _)| shown != next)) {
                            Self::close_grown(&mut grown, into);
                        }
                        for group in open.iter_mut().filter(|group| group.2.is_none()) {
                            group.2 = Some(into.repeat_group(group.0));
                        }
                        if let Some((growth, (item, frame))) = growth.filter(|&growth| growth != 1.).zip(item)
                            && grown.is_none()
                        {
                            let [x, y] = [frame.x + frame.width / 2., frame.y + frame.height / 2.];
                            let effect = Effect::Transform(Affine::moved(-x, -y).then(Affine::scaled(growth, growth)).then(Affine::moved(x, y)));
                            grown = Some((item, into.commands.len(), open.len()));
                            into.commands.push(Command { element: item, instance: self.instance_of(item), step: Step::Group { effect, end: 0 } });
                        }
                        into.commands.push(Command { step: copy, ..command });
                    }
                }
            }
            at += 1;
        }
        Self::close_inked(&mut open, &mut grown, usize::MAX, into);
        Self::close_grown(&mut grown, into);
    }

    fn close_grown(grown: &mut Option<(u32, usize, usize)>, into: &mut Scene) {
        let now = into.commands.len() as u32;
        if let Some(Step::Group { end, .. }) = grown.take().map(|(_, group, _)| &mut into.commands[group].step) {
            *end = now;
        }
    }

    fn close_inked(open: &mut Vec<(usize, usize, Option<usize>)>, grown: &mut Option<(u32, usize, usize)>, at: usize, into: &mut Scene) {
        while let Some(group) = open.pop_if(|group| group.1 <= at) {
            if grown.is_some_and(|(_, _, depth)| open.len() < depth) {
                Self::close_grown(grown, into);
            }
            let now = into.commands.len() as u32;
            if let Some(Step::Group { end, .. }) = group.2.map(|copy| &mut into.commands[copy].step) {
                *end = now;
            }
        }
    }

    fn mark_tabs(&self, e: u32, origin: [f64; 2], into: &mut Scene) {
        let first = into.commands.len();
        self.put_tab_marker(e, origin, into);
        into.tab_parts.marker = first..into.commands.len();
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
        let shown = tabs.lens.as_ref().and_then(|lens| lens.shown);
        if shown.is_some() {
            self.note_tab_parts(tabs, [x, y], pen.scene());
        }
        pen.scene().tab_parts.press = self.pressed_bar(tabs);
        if let Some(shown) = shown {
            return self.put_tab_lens(tabs, shown, opacity, [x, y], false, pen);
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
        self.put_tab_lens(tabs, shown, 1., [x + left - right, y + top - down], true, pen);
    }

    fn note_tab_parts(&self, tabs: &TabGroup, [x, y]: [f64; 2], into: &mut Scene) {
        let [left, top] = self.element_origin(tabs.container);
        let parts = &mut into.tab_parts;
        parts.clear();
        parts.whole = !tabs.follows_tabs();
        parts.items.extend(tabs.items.iter().map(|&item| {
            let [own, above] = self.element_origin(item);
            let [offset, _] = tabs.shown(item, self).unwrap_or([0., 1.]);
            let frame = Frame {
                x: x + own - left + offset,
                y: y + above - top,
                ..self.layout.tree.n(item).frame
            };
            (item, frame)
        }));
        parts.icons.extend(&tabs.icons);
        parts.inks = tabs.colors.filter(|_| *tabs.pill.target() > 0.);
    }

    fn pressed_bar(&self, tabs: &TabGroup) -> Option<TabPress> {
        let [x, y, right, down] = tabs.stretch.value(tabs.now);
        let glow = tabs.glow.as_ref().map(|glow| glow.state(tabs.now));
        self.tab_glass(tabs.group)
            .filter(|_| tabs.on_glass && (glow.is_some() || [x, y, right, down] != UNPRESSED))
            .map(|glass| TabPress {
                element: tabs.group,
                stretch: [x, y],
                radius: glass.radius.unwrap_or(16.),
                glow,
            })
    }

    fn tab_glass(&self, group: u32) -> Option<super::GlassStyle> {
        let glass = self.effects.get(&group).and_then(|effects| effects.glass());
        glass.filter(|glass| glass.lens)
    }

    fn put_tab_lens(
        &self,
        tabs: &TabGroup,
        shown: Shown,
        opacity: f64,
        [x, y]: [f64; 2],
        picked: bool,
        pen: &mut Pen<'_>,
    ) {
        let glass = self.tab_glass(tabs.group);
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
            row: Frame {
                x,
                y,
                ..self.layout.tree.n(tabs.container).frame
            },
            on_glass: glass.is_some(),
            picked,
        };
        let has_scene = !look.whole && (look.on_glass || look.is_raised());
        let is_put = self.put_tab_pill(shell(frame, f64::INFINITY), opacity, pen);
        if is_put && look.whole && opacity == 1. || has_scene {
            if !is_put {
                pen.put(Step::Fill {
                    shell: shell(frame, f64::INFINITY),
                    color: self.solid("text", 0.),
                });
            }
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
