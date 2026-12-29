use super::{Departure, ExitStyle, FRAME, Grid, InstanceId, Kind, NIL, PageLayout, Side, Size, Stage, sides};
use crate::display::{
    ExitColor, ExitOpacity, ExitSlides, MaskKind, Op, Rgba, Turn,
    affine::Affine,
    keyframes::{Channel, ExitScale, Playing},
    motion::{ExitGeometry, SlideScratch, Track},
};
use crate::{
    display::{Command, Effect, Step},
    layout::tree::bit,
    model::Frame,
    page::hosted::HostedExit,
};
use loom_motion::element_transition::Pose;
use std::{ops::Range, sync::Arc};

mod memory;
mod partings;

pub(crate) use partings::Partings;
use partings::WayOut;

const LIMIT: usize = 512;
const TRAIL: usize = 64;

type Host = Option<(u32, u64)>;

#[derive(Clone, Copy)]
struct Row {
    list: (u32, u64),
    child: (u32, u64),
    key: u64,
}

type Followers = Arc<[(u32, u64)]>;

struct Place {
    scope: usize,
    parent: u32,
    host: Option<u32>,
    start: usize,
    run: Range<usize>,
    element: u32,
    id: u64,
}

pub struct Source {
    pub scope: usize,
    pub is_unseen: bool,
    scale: Option<ExitScale>,
    motion: Option<ExitMotion>,
    host: Host,
    parent: Host,
    carrier: Host,
    carrier_origin: [f64; 2],
    pub scales: Vec<(Range<usize>, ExitScale)>,
    pub fades: Vec<(Range<usize>, ExitOpacity)>,
    pub colors: Vec<(Range<usize>, ExitColor)>,
    pub matched: Vec<(Range<usize>, u32)>,
    pub slides: Range<usize>,
    waves: Vec<u64>,
    pub entered: Option<Pose>,
    pub id: u64,
    pub start: usize,
    pub end: usize,
    pub element: u32,
    pub lifts: bool,
    pub lifted: Vec<usize>,
    frame: Frame,
    anchor: [f64; 2],
    departure: Arc<Departure>,
    row: Option<Row>,
    depth: f64,
}

enum ExitMotion {
    Geometry(Box<ExitPlacement>),
    Translation(Box<Translation>),
}

struct Translation {
    center: Track<[f64; 2]>,
    from: [f64; 2],
}

struct ExitPlacement {
    motion: ExitGeometry,
    origin: [f64; 2],
    anchor: [f64; 2],
    captured: Affine,
    shadow: Option<ExitShadow>,
}

struct ExitShadow {
    frame: Frame,
    offset: [f64; 2],
    radius: f64,
    color: Rgba,
    track: Playing,
}

#[derive(Clone, Copy)]
pub struct ExitShadowSample {
    pub frame: Frame,
    pub offset: [f64; 2],
    pub radius: f64,
    pub color: Rgba,
}

#[derive(Clone, Copy)]
pub struct ExitPlacementSample {
    pub frame: Frame,
    pub placed: Affine,
    pub delta: Affine,
    pub shadow: Option<ExitShadowSample>,
}

impl ExitShadow {
    fn sample(&self, time: f64) -> Option<ExitShadowSample> {
        let progress = self.track.progress(time)?;
        let opacity = self.track.value(Channel::ShadowOpacity, progress)?.clamp(0., 1.);
        let mut color = self.color;
        color[3] *= opacity;
        (color[3] > 0.).then_some(ExitShadowSample { frame: self.frame, offset: self.offset, radius: self.radius, color })
    }
}

impl ExitPlacement {
    fn placed(frame: Frame, turn: Turn, [u, v]: [f64; 2]) -> Option<Affine> {
        let [x, y] = turn.scale;
        if turn.angle != 0. || x <= 0. || y <= 0. {
            return None;
        }
        let dx = frame.x + (1. - x) * frame.width * u + turn.offset[0];
        let dy = frame.y + (1. - y) * frame.height * v + turn.offset[1];
        [x, y, dx, dy].into_iter().all(f64::is_finite)
            .then(|| Affine::scaled(x, y).then(Affine::moved(dx, dy)))
    }

    fn sample(&self, time: f64) -> Option<ExitPlacementSample> {
        let (mut frame, turn) = self.motion.at(time);
        frame.x += self.origin[0];
        frame.y += self.origin[1];
        let placed = Self::placed(frame, turn, self.anchor)?;
        let delta = self.captured.then(placed);
        let shadow = self.shadow.as_ref().and_then(|shadow| shadow.sample(time));
        Some(ExitPlacementSample { frame, placed, delta, shadow })
    }
}

#[derive(Clone, Copy)]
pub struct Sample {
    pub zoom: Option<(f64, [f64; 2])>,
    pub geometry: Option<ExitPlacementSample>,
    pub host: Option<u32>,
    pub time: f64,
    pub id: u64,
    pub frame: Frame,
    pub anchor: [f64; 2],
    pub pose: Pose,
    pub before: Option<usize>,
    pub scope: Option<usize>,
    /// The exit this one leaves inside of: both leave, and this one is drawn within the other.
    pub inside: Option<u64>,
}

impl Sample {
    pub fn since(&self, entered: Option<Pose>) -> (Pose, Affine) {
        let pose = entered.map_or(self.pose, |drawn| self.pose.since(drawn));
        let (scale, center) = (pose.scale, [self.frame.x + self.frame.width / 2., self.frame.y + self.frame.height / 2.]);
        let about = |scale: f64, [x, y]: [f64; 2]| Affine::moved(-x, -y).then(Affine::scaled(scale, scale)).then(Affine::moved(x, y));
        let inner = match (&self.geometry, self.zoom) {
            (Some(geometry), _) => geometry.delta,
            (None, Some((zoom, at))) => about(zoom, at),
            _ => Affine::moved(0., 0.),
        };
        (pose, inner.then(about(scale, center)).then(Affine::moved(pose.offset.x, pose.offset.y)))
    }

    pub fn painted_at(&self, commands: &[Command]) -> usize {
        let end = || commands.iter().rev().find_map(|command| match command.step {
            Step::Group { effect: Effect::Clip(_) | Effect::Opacity(_) | Effect::Blur(_) | Effect::Transform(_), end }
                if Some(command.element) == self.host => Some(end as usize),
            _ => None,
        });
        self.before.or_else(end).unwrap_or(commands.len())
    }
}

struct Active {
    concealed: bool,
    element: u32,
    frame: Frame,
    anchor: [f64; 2],
    host: Host,
    scale: Option<ExitScale>,
    motion: Option<ExitMotion>,
    parent: Host,
    carrier: Host,
    origin: [f64; 2],
    waves: Vec<u64>,
    is_moved: bool,
    front: Option<[f64; 2]>,
}

struct OrderedExit {
    exit: HostedExit<Active>,
    carried: [f64; 2],
    since: f64,
    is_front: bool,
    under: Host,
    trail: Trail,
    place: (usize, bool),
    order: Order,
}

#[derive(Clone, Copy)]
struct Order {
    painted: usize,
    parent: Host,
    depth: f64,
    rank: usize,
    is_sunk: bool,
    under: Option<u64>,
}

struct Trail {
    views: Followers,
    over: Arc<[(u32, u64, usize)]>,
    parent: Host,
    is_sunk: bool,
}

#[derive(Clone, Copy, Default)]
struct Found {
    round: u32,
    host: Option<u32>,
    own: Option<u32>,
    last: Option<u32>,
    inside: Option<u32>,
    any: u32,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Exits {
    #[default]
    Drawn,
    Hosted,
    Skipped,
}

#[derive(Clone, Copy)]
struct OuterTurn {
    parent: u32,
    end: u32,
    element: u32,
    transform: Option<Affine>,
}

#[derive(Default)]
pub struct ExitGroups {
    pub(in crate::display) is_hosted: bool,
    pub(in crate::display) cleanup: Option<f64>,
    pub marker: Range<usize>,
    pub(in crate::display) picked: Option<usize>,
    pub unseen: Vec<usize>,
    pub sources: Vec<Source>,
    pub samples: Vec<Sample>,
    pub skipped: Vec<(u64, u32)>,
    pub out_of_sight: Vec<u64>,
    pub sunk: Vec<(u64, Arc<[(u32, u64)]>, f64)>,
    pub(in crate::display) waves: Vec<u64>,
    active: Vec<OrderedExit>,
    places: Vec<Place>,
    starts: Vec<usize>,
    places_sorted: bool,
    pending: Vec<(usize, usize, Host, Host, Host, u32)>,
    outer_turns: Vec<OuterTurn>,
    chain: Vec<u32>,
    open: Vec<(u32, u32)>,
    orders: Vec<Order>,
    beyond: partings::Beyond,
    found: Vec<Found>,
    round: u32,
    taken: Vec<(u64, u32)>,
    taken_parts: Vec<(u64, u32, Option<u32>)>,
    dressed: Vec<u32>,
    dresses: Vec<u32>,
    contents: Vec<usize>,
    turned: Vec<(u32, [f64; 2])>,
    turning: Vec<(Range<usize>, u32, [f64; 2])>,
    origin_round: u32,
    origins: Vec<(u32, [f64; 2])>,
    origin_chain: Vec<u32>,
    row_round: u32,
    row_key: Option<[u64; 4]>,
    row_slots: Vec<(u32, u32)>,
    row_values: Vec<Row>,
    leaving_hosts: Vec<u32>,
    screen: Option<(InstanceId, Size, Grid)>,
    pub time: f64,
    known: [usize; 2],
    pub slides: Arc<ExitSlides>,
    slide_scratch: SlideScratch,
    pub fades: Vec<(Range<usize>, ExitOpacity)>,
    leaving: Vec<(u64, f64)>,
    arrange_order: Vec<usize>,
    arrange_sorted: Vec<Sample>,
    memory: memory::Memory,
}

impl Source {
    fn is_carried(&self) -> bool {
        matches!(self.motion, Some(ExitMotion::Translation(_)))
    }
}

impl PageLayout {
    pub(crate) fn has_exit_styles(&self) -> bool {
        !self.entrances.styles.is_empty() || self.structural_animation > 0. || self.animates || !self.row_moves.watched.is_empty()
    }

    fn exit_scale(
        &self,
        command: &Command,
        (before, outer_turns, outer_head, turned): (&[Command], &[OuterTurn], u32, &[(u32, [f64; 2])]),
        element: u32,
        time: f64,
        fill: Option<Frame>,
    ) -> Option<ExitScale> {
        if self.movers.runs == 0 || !self.movers.has_exit_scale() {
            return None;
        }
        let t = match command.step {
            Step::Group { effect: Effect::Transform(t), .. } => t,
            Step::Fill { .. } if fill.is_some() => Affine::moved(0., 0.),
            _ => return None,
        };
        if command.element != element
            || t.a <= 0.
            || t.a != t.d
            || t.b != 0.
            || t.c != 0.
        {
            return None;
        }
        let track = self.movers.channel_track_ref(&self.layout.tree, element, Channel::Scale)?;
        if self
            .effects
            .get(&element)?
            .motions
            .as_ref()?
            .scrub
            .is_some()
        {
            return None;
        }
        let [x, y] = self.pivot(element, fill.unwrap_or_else(|| {
            let node = self.layout.tree.n(element);
            let [x, y] = self.content_origin(node.parent, false);
            Frame { x: x + node.frame.x, y: y + node.frame.y, ..node.frame }
        }));
        let mut center = Affine::moved(x, y).then(t);
        let pos = before.len();
        let mut cursor = outer_head;
        while cursor != NIL {
            let outer = outer_turns[cursor as usize];
            cursor = outer.parent;
            if outer.end as usize <= pos {
                continue;
            }
            if let Some(&(_, [x, y])) = turned.iter().find(|(element, _)| *element == outer.element) {
                center = center.then(Affine::moved(x, y));
                break;
            }
            if let Some(t) = outer.transform {
                center = center.then(t);
            }
        }
        #[cfg(debug_assertions)]
        {
            let mut expected = Affine::moved(x, y).then(t);
            for outer in before.iter().rev() {
                let Step::Group { effect: effect @ (Effect::Transform(_) | Effect::Project { .. }), end } = outer.step else { continue };
                if end as usize <= pos {
                    continue;
                }
                if let Some(&(_, [x, y])) = turned.iter().find(|(element, _)| *element == outer.element) {
                    expected = expected.then(Affine::moved(x, y));
                    break;
                }
                if let Effect::Transform(t) = effect {
                    expected = expected.then(t);
                }
            }
            debug_assert_eq!(center, expected);
        }
        ExitScale::capture_ref(track, time, [center.tx, center.ty])
    }

    fn exit_geometry(
        &self,
        element: u32,
        frame: Frame,
        commands: &[Command],
        departure: &Departure,
        shown: Option<(Frame, Turn)>,
        arriving: Option<Frame>,
    ) -> Option<Box<ExitPlacement>> {
        if self.movers.runs == 0 || !self.movers.has_exit_geometry(element) {
            return None;
        }
        let kind = self.layout.tree.n(element).kind;
        if !matches!(kind, Kind::HStack | Kind::VStack | Kind::ZStack)
            || arriving.is_some()
            || (!self.entrances.active.is_empty() && self.entrances.active.contains_key(&element))
            || self.effects.get(&element)?.motions.as_ref()?.scrub.is_some()
        {
            return None;
        }
        let traits = self.traits(element, kind);
        let motion = self.movers.exit_geometry(&self.layout.tree, element, &traits)?;
        let (shown_frame, shown_turn) = shown?;
        let origin = [frame.x - shown_frame.x, frame.y - shown_frame.y];
        let captured = ExitPlacement::placed(frame, shown_turn, traits.anchor)?.inverse()?;
        let fades_without_distortion = match &departure.style {
            ExitStyle::Fade(_) | ExitStyle::OnlyMoved => true,
            ExitStyle::Side(text, _) => {
                let side = Side::read(text, crate::number::parse_double);
                matches!(side.name, "fade" | "opacity") && side.blur.is_none()
            }
        };
        let shadow = fades_without_distortion.then(|| self.exit_image_shadow(element, shown_frame, commands)).flatten();
        Some(Box::new(ExitPlacement { motion, origin, anchor: traits.anchor, captured, shadow }))
    }

    fn exit_image_shadow(&self, element: u32, owner: Frame, commands: &[Command]) -> Option<ExitShadow> {
        let (image, mut frame) = exit_picture(element, commands)?;
        if self.layout.tree.n(image).kind != Kind::Image {
            return None;
        }
        let shown = self.movers.shown(image)?;
        let plan = shown.shadow?;
        if plan.follows_content || shown.shadow_opacity.unwrap_or(plan.opacity) > 0.
            || shown.radii != [0.; 4]
        {
            return None;
        }
        let track = self.movers.channel_track(&self.layout.tree, image, Channel::ShadowOpacity)?;
        let [x, y] = self.content_origin(self.layout.tree.n(element).parent, false);
        frame.x -= owner.x + x;
        frame.y -= owner.y + y;
        Some(ExitShadow {
            frame,
            offset: plan.offset,
            radius: plan.radius,
            color: self.theme.color(plan.ink, "black"),
            track,
        })
    }

    fn exit_fade(&self, commands: &[Command], time: f64) -> Option<ExitOpacity> {
        if self.movers.runs == 0 {
            return None;
        }
        let (leaf, around) = commands.split_last()?;
        if !matches!(leaf.step, Step::Fill { .. } | Step::Content(_)) {
            return None;
        }
        let track = self.movers.channel_track_ref(&self.layout.tree, leaf.element, Channel::Opacity)?;
        if around.iter().any(|c| !matches!(c.step, Step::Group { .. }))
            || self
                .effects
                .get(&leaf.element)?
                .motions
                .as_ref()?
                .scrub
                .is_some()
        {
            return None;
        }
        ExitOpacity::capture_ref(track, time)
    }

    fn exit_color(&self, commands: &[Command], time: f64) -> Option<ExitColor> {
        if self.movers.runs == 0 {
            return None;
        }
        let (leaf, around) = commands.split_last()?;
        let Step::Fill { color, .. } = leaf.step else { return None };
        if around.iter().any(|c| !matches!(c.step, Step::Group { .. })) {
            return None;
        }
        ExitColor::capture(self.movers.fill_track(&self.layout.tree, leaf.element)?, color, time)
    }

    fn matched_owner(&self, mut e: u32, stop: u32) -> Option<u32> {
        if !self.matching.watches() {
            return None;
        }
        while e != NIL && e != stop {
            if self.matching.named(e) {
                return Some(e);
            }
            e = self.layout.tree.n(e).parent;
        }
        None
    }

    pub fn nested_entrance(&self, element: u32) -> Option<&loom_motion::element_transition::Moving> {
        let moving = self.entrances.active.get(&element)?;
        if moving.travels() || moving.pose(self.entrances.time).opacity != 0. {
            return None;
        }
        let parent = self.layout.tree.n(element).parent;
        self.exit_owner(parent, None).map(|_| moving)
    }

    pub fn entering(&self, element: u32, [x, y]: [f64; 2]) -> Option<(f64, f64, Affine)> {
        let pose = self.entrances.pose(element).filter(|pose| pose.opacity > 0. && self.leaves_whole(element))?;
        let blur = pose.blur(0., self.limits.blur);
        if pose.scale == 1. && pose.offset.x == 0. && pose.offset.y == 0. {
            return Some((pose.opacity, blur, Affine::moved(0., 0.)));
        }
        let Frame { width, height, .. } = self.layer(element, self.layout.tree.n(element).frame);
        let turn = Turn { scale: [pose.scale; 2], ..Turn::STILL };
        let turned = self.turned(element, turn, Frame { x, y, width, height });
        Some((pose.opacity, blur, turned.then(Affine::moved(pose.offset.x, pose.offset.y))))
    }

    pub(in crate::display) fn leave_unseen(&mut self, element: u32) {
        let mut rest = self.layout.tree.children(element).to_vec();
        while let Some(child) = rest.pop() {
            self.movers.leave_unseen(child);
            rest.extend_from_slice(self.layout.tree.children(child));
        }
    }

    fn leaves_whole(&self, element: u32) -> bool {
        (self.entrances.has_style(element) || self.leaves_alone(element))
            && !(self.matching.matches_views && self.holds_matched(element))
    }

    fn holds_matched(&self, element: u32) -> bool {
        let tree = &self.layout.tree;
        tree.n(element).kind == Kind::Media || self.matching.named(element)
            || tree.children(element).iter().any(|&child| self.holds_matched(child))
    }

    fn exit_owner(&self, mut e: u32, host: Host) -> Option<u32> {
        while e != NIL && host.is_none_or(|(stop, _)| stop != e) {
            if self.owns_exit(e) {
                return Some(e);
            }
            e = self.layout.tree.n(e).parent;
        }
        None
    }

    #[inline(always)]
    fn owns_exit(&self, e: u32) -> bool {
        self.entrances.has_style(e) || self.leaves_alone(e) || self.watches_leaving(e)
    }

    #[inline]
    pub(super) fn leaves_alone(&self, e: u32) -> bool {
        let tree = &self.layout.tree;
        if tree.n(e).kind.transparent() || self.structural_animation <= 0. && !self.animates {
            return false;
        }
        let mut at = tree.n(e).parent;
        let mut found = false;
        while at != NIL {
            let kind = tree.n(at).kind;
            if !kind.transparent() {
                return found && !matches!(self.watched.get(&at), Some(super::super::Watched::Children { .. }));
            }
            found |= matches!(kind, Kind::Conditional | Kind::ForEach);
            if !found && self.entrances.has_style(at) {
                return false;
            }
            at = tree.n(at).parent;
        }
        found
    }

    fn way_out(&self, e: u32) -> WayOut {
        let (mut root, mut explicit) = (e, None);
        loop {
            let style = self.entrances.styles.get(&root);
            explicit = explicit.or_else(|| style.and_then(|style| sides(style).1));
            let parent = self.layout.tree.n(root).parent;
            if parent == NIL || self.present(parent, self.identity(parent).0) {
                break;
            }
            if !self.layout.tree.n(parent).kind.transparent() {
                return WayOut::Inner;
            }
            root = parent;
        }
        if let Some(text) = explicit {
            let side = Side::read(text, crate::number::parse_double);
            return if side.immediate { WayOut::None } else { WayOut::Own };
        }
        let fades = self.entrances.styles.get(&root).is_some_and(|s| matches!(s.as_ref(), "fade" | "opacity"));
        let curve = self.effects.get(&root).and_then(|fx| fx.motions.as_ref()).and_then(|m| m.curve);
        if fades && curve.is_some() { WayOut::Own } else { WayOut::Timed }
    }

    fn placed_frame_with(&self, element: u32, own: Frame, shown: Option<(Frame, Turn)>) -> Frame {
        match shown {
            Some((shown_frame, _)) => {
                let layer = self.layer(element, own);
                Frame {
                    x: own.x + shown_frame.x - layer.x,
                    y: own.y + shown_frame.y - layer.y,
                    width: own.width + shown_frame.width - layer.width,
                    height: own.height + shown_frame.height - layer.height,
                }
            }
            None => own,
        }
    }

    pub(in crate::display) fn still_place(&self, e: u32) -> [f64; 2] {
        let tree = &self.layout.tree;
        let own = tree.n(e).frame;
        let [x, y] = self.still_origin(tree.n(e).parent);
        [x + own.x, y + own.y]
    }

    fn still_origin(&self, mut e: u32) -> [f64; 2] {
        let mut origin = self.content_origin(e, true);
        while e != NIL {
            let slide = self.movers.updates.slide(e);
            origin = [origin[0] + slide[0], origin[1] + slide[1]];
            e = self.layout.tree.n(e).parent;
        }
        origin
    }

    fn layer_around(&self, element: u32) -> Option<u32> {
        std::iter::successors(self.layout.tree.host(element), |&e| self.layout.tree.host(e)).find(|&e| self.element_needs_layer(e))
    }

    #[inline]
    pub(in crate::display) fn content_origin_step(&self, element: u32, include_offsets: bool) -> ([f64; 2], bool) {
        let tree = &self.layout.tree;
        let node = tree.n(element);
        if node.kind.transparent() {
            return ([0., 0.], false);
        }
        let arrival = self.matching.arriving_frame(element);
        let shown = if arrival.is_none() || include_offsets {
            self.movers.shown_pose(element)
        } else {
            None
        };
        let frame = arrival.unwrap_or_else(|| self.placed_frame_with(element, node.frame, shown));
        let offset = if include_offsets {
            match shown {
                Some((_, turn)) => turn.offset,
                None if self.poses.is_empty() => [0.; 2],
                None => match self.poses.get(&element) {
                    Some(pose) => {
                        let [x, y] = pose.offset;
                        [if node.has(bit::MIRRORED) { -x } else { x }, y]
                    }
                    None => [0.; 2],
                },
            }
        } else {
            [0.; 2]
        };
        let mut delta = [frame.x + offset[0], frame.y + offset[1]];
        if matches!(node.kind, Kind::Scroll | Kind::HScroll) {
            let scroll = tree.offset(element);
            let slide = self.movers.updates.slide(element);
            delta[0] -= scroll.x + slide[0];
            delta[1] -= scroll.y + slide[1];
        }
        (delta, arrival.is_some())
    }

    pub(in crate::display) fn content_origin(&self, mut element: u32, include_offsets: bool) -> [f64; 2] {
        let tree = &self.layout.tree;
        let mut origin = [0., 0.];
        while element != NIL {
            let (delta, stops) = self.content_origin_step(element, include_offsets);
            origin[0] += delta[0];
            origin[1] += delta[1];
            if stops {
                break;
            }
            element = tree.n(element).parent;
        }
        origin
    }

    #[inline]
    fn turned_frame_with(&self, element: u32, frame: Frame, shown: Option<(Frame, Turn)>, arriving: Option<Frame>) -> Frame {
        let turn = shown.map_or_else(|| self.turn(element), |(_, turn)| turn);
        if turn == Turn::STILL || arriving.is_some() {
            return frame;
        }
        if turn.angle == 0.0 && turn.scale == [1.0, 1.0] {
            return Frame { x: frame.x + turn.offset[0], y: frame.y + turn.offset[1], ..frame };
        }
        let [x, y] = self.pivot(element, frame);
        let placed = self.turned(element, turn, frame).bounds(Frame { x, y, width: 0., height: 0. });
        Frame { x: frame.x + placed.x - x, y: frame.y + placed.y - y, ..frame }
    }

    fn shown_frame_at_with(&self, element: u32, origin: [f64; 2], shown: Option<(Frame, Turn)>, arriving: Option<Frame>) -> Frame {
        let own = self.layout.tree.n(element).frame;
        let layer = self.layer(element, own);
        if let Some(arrival) = arriving {
            return Frame {
                x: arrival.x + (layer.x - own.x),
                y: arrival.y + (layer.y - own.y),
                width: (arrival.width + (layer.width - own.width)).max(0.),
                height: (arrival.height + (layer.height - own.height)).max(0.),
            };
        }
        let mut frame = shown.map_or(layer, |(frame, _)| frame);
        frame.x += origin[0];
        frame.y += origin[1];
        frame
    }

    fn left_out_of_sight(&self, row: &Row) -> bool {
        let there = |(element, id)| self.present(element, id);
        there(row.list) && !there(row.child)
            && (self.holds_row_key(row.list.0, row.key) || !self.partings.showed(row.list.1, row.child.1))
    }

    pub(in crate::display) fn present(&self, element: u32, id: u64) -> bool {
        self.instance(element)
            .and_then(|n| self.element(n as usize))
            == Some(element)
            && self.identity(element).0 == id
    }
}

impl OrderedExit {
    fn playback(&self) -> Option<(&loom_motion::element_transition::Moving, [f64; 2])> {
        let (moving, active) = self.exit.moving()?;
        if active.motion.is_some() || active.scale.is_some() { return None; }
        Some((moving, moving.interval()?))
    }
}

impl ExitGroups {
    pub fn playback(&self, sample: &Sample, entered: Option<Pose>, before: Affine, after: Affine) -> Option<(Pose, Affine, crate::display::Loop)> {
        self.cleanup?;
        let (moving, interval) = self.active.iter().find(|e| e.exit.id() == sample.id)?.playback()?;
        let original = moving.pose(sample.time);
        let at = |time| {
            let mut current = *sample;
            current.pose = moving.pose(time);
            current.pose.offset.x += sample.pose.offset.x - original.offset.x;
            current.pose.offset.y += sample.pose.offset.y - original.offset.y;
            let (pose, turn) = current.since(entered);
            (pose, before.then(turn).then(after))
        };
        let mut tracks = crate::display::finite::Tracks::default();
        tracks.pose(interval, sample.frame.width.hypot(sample.frame.height), |time| {
            let (pose, turn) = at(time);
            [pose.opacity.min(1.), turn.a.hypot(turn.b), turn.tx, turn.ty]
        });
        let (pose, turn) = at(interval[1]);
        Some((pose, turn, tracks.play(crate::display::LoopPart::Turn)))
    }

    pub(crate) fn holds_items(&self) -> bool {
        !self.sources.is_empty() || !self.active.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.cleanup = None;
        self.samples.clear();
        self.waves.clear();
        self.skipped.clear();
        self.out_of_sight.clear();
        self.sunk.clear();
        self.orders.clear();
        self.dressed.clear();
        self.dresses.clear();
        self.turned.clear();
        self.sources.clear();
        self.slides = Default::default();
        self.fades.clear();
        self.places = Vec::new();
        self.places_sorted = true;
        self.active.clear();
        self.taken.clear();
        self.taken_parts.clear();
        self.leaving_hosts.clear();
        self.row_key = None;
        self.screen = None;
        self.memory.reset();
    }

    fn rebuild_leaving_hosts(&mut self) {
        self.leaving_hosts.clear();
        let mut last_host = NIL;
        let mut last_parent = NIL;
        for source in &self.sources {
            if let Some((host, _)) = source.host && host != last_host {
                last_host = host;
                self.leaving_hosts.push(host);
            }
            if let Some((parent, _)) = source.parent && parent != last_parent && parent != last_host {
                last_parent = parent;
                self.leaving_hosts.push(parent);
            }
        }
        for sample in &self.samples {
            if let Some(host) = sample.host && self.leaving_hosts.last() != Some(&host) {
                self.leaving_hosts.push(host);
            }
        }
        for entry in &self.active {
            if let Some((parent, _)) = entry.order.parent && self.leaving_hosts.last() != Some(&parent) {
                self.leaving_hosts.push(parent);
            }
        }
        self.leaving_hosts.sort_unstable();
        self.leaving_hosts.dedup();
    }

    #[inline(always)]
    pub(crate) fn dresses(&self, element: u32) -> bool {
        !self.dresses.is_empty() && self.dresses.binary_search(&element).is_ok()
    }

    pub fn spaces(&self, commands: &[Command]) -> Vec<(Range<usize>, Affine)> {
        let mut spaces = Vec::new();
        if self.turned.is_empty() {
            return spaces;
        }
        let mut open: Vec<(usize, Affine)> = Vec::new();
        for (at, command) in commands.iter().enumerate() {
            let Step::Group { effect: Effect::Transform(by), end } = command.step else { continue };
            open.retain(|group| group.0 > at);
            let turn = open.last().map_or(by, |outer| by.then(outer.1));
            open.push((end as usize, turn));
            if let Some([x, y]) = self.turned(command.element) {
                spaces.push((at..end as usize, Affine::moved(-x, -y).then(turn)));
            }
        }
        spaces
    }

    pub fn turned(&self, element: u32) -> Option<[f64; 2]> {
        let at = self.turned.binary_search_by_key(&element, |&(turned, _)| turned).ok()?;
        Some(self.turned[at].1)
    }

    pub fn is_open(&self, element: u32) -> bool {
        (!self.sources.is_empty() || !self.samples.is_empty()) && self.dressed.binary_search(&element).is_ok()
    }

    pub fn opens(&self, content: usize) -> bool {
        self.contents.binary_search(&content).is_ok()
    }

    pub fn is_leaving(&self) -> bool {
        !self.active.is_empty()
    }

    #[inline]
    pub fn leaves_from(&self, element: u32) -> bool {
        let found = if self.leaving_hosts.len() <= 8 {
            self.leaving_hosts.contains(&element)
        } else {
            self.leaving_hosts.binary_search(&element).is_ok()
        };
        debug_assert_eq!(
            found,
            self.sources.iter().any(|source| source.host.is_some_and(|(h, _)| h == element) || source.parent.is_some_and(|(h, _)| h == element))
                || self.samples.iter().any(|sample| sample.host == Some(element))
                || self.active.iter().any(|entry| entry.order.parent.is_some_and(|(h, _)| h == element))
        );
        found
    }

    pub(crate) fn update(
        &mut self,
        page: &PageLayout,
        stage: Option<Stage>,
        size: Size,
        grid: Grid,
        commands: &[Command],
        waves: &[(u32, u64)],
        turns: &[(usize, [f64; 2])],
        wake: &mut Option<f64>,
    ) {
        self.cleanup = None;
        self.samples.clear();
        self.skipped.clear();
        self.waves.clear();
        self.orders.clear();
        self.dressed.clear();
        self.turned.clear();
        self.turning.clear();
        if self.origin_round == u32::MAX {
            self.origin_round = 0;
            self.origins.clear();
        }
        self.origin_round += 1;
        let Some(stage) = stage.filter(|s| s.time.is_finite() && !s.rests && page.root() != NIL) else {
            self.clear();
            return;
        };
        let now = stage.time;
        let screen = Some((page.identity(page.root()), size, grid));
        let resets = now < self.time || self.screen.map(|(root, ..)| root) != screen.map(|(root, ..)| root);
        if resets || self.screen != screen {
            self.sources.clear();
        }
        if resets {
            self.active.clear();
            self.places = Vec::new();
            self.places_sorted = true;
            self.taken.clear();
            self.taken_parts.clear();
            self.row_key = None;
        }
        self.time = now;
        self.screen = screen;
        let tracks = page.has_exit_styles();
        if !tracks
            && self.sources.is_empty()
            && self.active.is_empty()
            && self.taken.is_empty()
            && self.taken_parts.is_empty()
            && !page.partings.sinks()
        {
            self.dresses.clear();
            self.places.clear();
            self.places_sorted = true;
            self.leaving_hosts.clear();
            self.row_key = None;
            self.memory.reset();
            return;
        }
        let stamp = page.stamp();
        let row_key = Some([stamp[0], stamp[1], stamp[4], page.identity(page.root()).0]);
        if self.row_key != row_key {
            self.row_key = row_key;
            self.row_values.clear();
            if self.row_round == u32::MAX {
                self.row_round = 0;
                self.row_slots.clear();
            }
            self.row_round += 1;
        }
        let changed = self.memory.begin(page, &mut self.sources);
        if changed {
            self.out_of_sight.clear();
        }
        let mut places = std::mem::take(&mut self.places);
        let mut places_sorted = self.places_sorted;
        self.places_sorted = true;
        for (id, _) in self.taken.drain(..) {
            self.active.retain(|entry| entry.exit.id() != id);
        }
        for (_, _, arrival) in &mut self.taken_parts {
            *arrival = None;
        }
        let mut orders = partings::Orders::default();
        if changed {
            self.sunk.clear();
            partings::sunk(page, &mut self.sunk);
            self.sunk.retain(|sunk| page.row_moves.leaving(sunk.0).is_none());
        }
        for trail in self.active.iter_mut().map(|entry| &mut entry.trail).filter(|_| changed) {
            if let Some(parent) = trail.parent.filter(|_| !trail.is_sunk) {
                trail.views = orders.relinked(page, &trail.views, parent, &self.sunk);
            }
        }
        if changed {
            self.active.retain(|entry| {
                let id = entry.exit.id();
                !page.row_moves.drops(id) && (entry.since == now || page.row_moves.leaving(id).is_none())
            });
        }
        let known = self.active.len();
        let lifted = if changed { self.lift(page) } else { Vec::new() };
        for source in self.memory.former.iter_mut().filter(|_| changed) {
            let moved = page.row_moves.leaving(source.id);
            if self.active.len() >= LIMIT
                || moved.is_none() && page.present(source.element, source.id)
                || self.active.iter().any(|entry| entry.exit.id() == source.id)
            {
                continue;
            }
            if moved.is_none()
                && (source.row.is_some_and(|row| page.left_out_of_sight(&row))
                    || source.parent.is_some_and(|(parent, id)| page.present(parent, id) && !page.is_in_shown_rows(parent, size)))
            {
                self.out_of_sight.push(source.id);
                continue;
            }
            if !places_sorted {
                places.sort_by_key(|place| place.start);
                places_sorted = true;
            }
            let mut origin = source.carrier_origin;
            let front = moved.filter(|moved| moved.under.is_none()).map(|moved| [moved.place[0] - source.frame.x, moved.place[1] - source.frame.y]);
            if front.is_some() {
                (source.scale, source.motion) = (None, None);
                (source.parent, source.host, source.carrier) = (None, None, None);
            }
            if let Some(moved) = moved
                && let Some((parent, _)) = source.carrier
            {
                (source.scale, source.motion) = (None, None);
                let still = page.still_origin(parent);
                origin = [still[0] + source.frame.x - moved.place[0], still[1] + source.frame.y - moved.place[1]];
            }
            let departure = source.departure.as_ref().clone();
            let departure = match moved {
                Some(moved) => departure.fading(moved.curve),
                None => departure.during(page),
            };
            let (lifts, is_lifted) = (departure.lifts, lifted.contains(&source.id));
            let data = Active {
                concealed: page.concealed.sources.iter().any(|id| id.0 == source.id),
                element: source.element,
                frame: source.frame,
                anchor: source.anchor,
                host: source.host,
                scale: source.scale.take(),
                motion: source.motion.take(),
                parent: source.parent,
                carrier: source.carrier,
                origin,
                waves: std::mem::take(&mut source.waves),
                is_moved: moved.is_some(),
                front,
            };
            if let Some(exit) = HostedExit::start(departure, data, now) {
                let parent = source.parent.filter(|_| !lifts || is_lifted);
                let sunk = self.sunk.iter().find(|sunk| sunk.0 == source.id).map(|(_, views, depth)| (views.clone(), (*depth, 0)));
                let former = parent.and_then(|host| match is_lifted {
                    true => Some((partings::above(page, host.0, source.depth), (source.depth, usize::MAX))),
                    false => orders.after(page, source.id, host),
                });
                let is_sunk = sunk.is_some();
                let rank = sunk.as_ref().map(|(_, rank)| *rank).or_else(|| former.as_ref().map(|(_, rank)| *rank));
                let trail = match (sunk, former) {
                    (Some((views, _)), _) => Trail { views, over: Arc::default(), parent, is_sunk },
                    (None, Some((views, _))) => {
                        let around = std::iter::successors(parent.map(|(host, _)| host), |&e| Some(page.layout.tree.n(e).parent).filter(|&e| e != NIL)).collect::<Vec<_>>();
                        let above = places.iter().filter(|place| place.start >= source.end && around.contains(&place.element)).take(TRAIL);
                        Trail { views, over: above.map(|place| (place.element, place.id, place.run.len())).collect(), parent, is_sunk }
                    }
                    (None, None) => Trail { views: later(&places, source).map(|place| (place.element, place.id)).collect(), over: Arc::default(), parent: None, is_sunk },
                };
                let (start, (depth, rank)) = match (rank, source.parent) {
                    (Some(rank), _) => (source.start, rank),
                    _ if lifts => (usize::MAX, (f64::INFINITY, usize::MAX)),
                    (_, Some((owner, _))) => {
                        let earlier = places.iter().take_while(|place| place.start < source.start);
                        (source.start, (0., earlier.filter(|place| place.scope == source.scope && place.parent == owner).count()))
                    }
                    _ => (source.start, (0., 0)),
                };
                let order = Order { painted: self.active.len(), parent: source.parent, depth, rank, is_sunk, under: None };
                let under = moved.and_then(|moved| moved.under).map(|under| (under.element, under.id.0));
                self.active.push(OrderedExit { exit, carried: [0.; 2], since: now, is_front: front.is_some(), under, trail, place: (start, true), order });
                self.taken.extend(page.matching.taker(source.element).map(|new| (source.id, new)));
                for &(_, matched) in &source.matched {
                    if let Some(new) = page.matching.taker(matched)
                        && !self.taken_parts.iter().any(|&(id, m, _)| id == source.id && m == matched)
                    {
                        self.taken_parts.push((source.id, matched, Some(new)));
                    }
                }
            }
        }
        if self.active.len() > known {
            let mut painted: Vec<_> = self.active.iter().enumerate().map(|(at, entry)| (entry.place, entry.order.painted, at)).collect();
            painted.sort_unstable();
            for (painted, (_, _, at)) in painted.into_iter().enumerate() {
                self.active[at].order.painted = painted;
            }
        }
        if !self.active.is_empty() {
            let mut leaving = std::mem::take(&mut self.leaving);
            leaving.clear();
            leaving.extend(self.active.iter().map(|entry| (entry.exit.id(), entry.since)));
            self.active.retain_mut(|OrderedExit { exit, carried, since, .. }| {
                let id = exit.id();
                let mut gone = true;
                exit.sample(
                    now,
                    |active, mut pose| {
                        let inside = active.host.or(active.parent)
                            .filter(|&(parent, key)| key != id && !page.present(parent, key) && leaving.iter().any(|&(other, began)| other == key && began > *since))
                            .map(|(_, key)| key);
                        let kept = |host: Host| host.is_none_or(|(parent, key)| page.present(parent, key) || inside == Some(key));
                        gone = (active.is_moved || !page.present(active.element, id)) && kept(active.parent) && kept(active.host);
                        if active.concealed { return; }
                        if gone {
                            self.waves.extend_from_slice(&active.waves);
                            if !active.is_moved && let Some((parent, key)) = active.carrier {
                                let by = page.exit_carry(parent, key);
                                carried[0] += by[0];
                                carried[1] += by[1];
                            }
                        }
                        if gone && pose.opacity > 0. && pose.scale > 0. {
                            if let Some((parent, _)) = active.carrier {
                                let current = page.content_origin(parent, true);
                                pose.offset.x += current[0] - active.origin[0] + carried[0];
                                pose.offset.y += current[1] - active.origin[1] + carried[1];
                            }
                            if let Some([x, y]) = active.front {
                                pose.offset.x += x;
                                pose.offset.y += y;
                            }
                            let geometry = match &active.motion {
                                Some(ExitMotion::Geometry(placement)) => placement.sample(now),
                                Some(ExitMotion::Translation(translation)) => {
                                    let [x, y] = translation.center.value(now);
                                    pose.offset.x += x - translation.from[0];
                                    pose.offset.y += y - translation.from[1];
                                    None
                                }
                                None => None,
                            };
                            self.samples.push(Sample {
                                host: active.host.filter(|_| inside.is_none()).map(|(e, _)| e),
                                zoom: active.scale.as_ref().and_then(|scale| scale.sample(now)),
                                geometry,
                                time: now,
                                id,
                                frame: active.frame,
                                anchor: active.anchor,
                                pose,
                                before: None,
                                scope: None,
                                inside,
                            });
                        }
                    },
                ) && gone
            });
            self.leaving = leaving;
        }
        if !self.taken_parts.is_empty() {
            self.taken_parts.retain(|&(id, _, _)| self.active.iter().any(|entry| entry.exit.id() == id));
        }
        for entry in &self.active {
            if page.entrances.hosted && let Some((_, [_, end])) = entry.playback() {
                self.cleanup = Some(self.cleanup.map_or(end, |t| t.min(end)));
            } else {
                *wake = Some(wake.map_or(FRAME, |t| t.min(FRAME)));
            }
        }
        if !tracks && self.samples.is_empty() && self.taken.is_empty() && self.taken_parts.is_empty() {
            self.dresses.clear();
            self.rebuild_leaving_hosts();
            return;
        }
        places.clear();
        self.places = places;
        self.starts.clear();
        self.contents.clear();
        if tracks {
            let len = page.layout.tree.nodes.len();
            self.memory.ensure(len);
            if self.origins.len() < len {
                self.origins.resize(len, (0, [0., 0.]));
            }
            if self.row_slots.len() < len {
                self.row_slots.resize(len, (0, NIL));
            }
        }
        let mut pending = std::mem::take(&mut self.pending);
        let mut chain = std::mem::take(&mut self.chain);
        let mut open = std::mem::take(&mut self.open);
        pending.clear();
        open.clear();
        self.outer_turns.clear();
        let watches_matching = page.matching.watches();
        let tracks_fade = !self.is_hosted && page.movers.has_exit_opacity();
        let tracks_scale = !self.is_hosted && page.movers.has_exit_scale();
        let tracks_color = !self.is_hosted && page.movers.has_exit_fill();
        let tracks_effects = watches_matching || tracks_fade || tracks_scale || tracks_color;
        let settle_immediately = !self.is_hosted || !self.samples.is_empty();
        let mut scope = (0, commands.len(), None, None, None, NIL);
        loop {
            let (first, end, host, stop, keeper, outer_turn) = scope;
            let mut at = first;
            let mut last_owner_el = NIL;
            let mut last_owner = None;
            while at < end
                && let Some(command) = commands.get(at)
            {
                let start = at;
                at = match command.step {
                    Step::Group { end, .. } if end as usize > at => end as usize,
                    _ => at + 1,
                };
                if let Step::Group { effect, .. } = command.step {
                    let container = match effect {
                        Effect::Clip(_) => Some((start + 1..at, false)),
                        _ if self.marker.contains(&start) => None,
                        _ => commands.get(start..at).and_then(dressed).and_then(|look| {
                            if look.is_turned {
                                let turn = turns.binary_search_by_key(&start, |&(at, _)| at).ok()?;
                                let [left, top] = turns[turn].1;
                                if settle_immediately {
                                    let [x, y] = self.origin(page, command.element);
                                    self.turned.push((command.element, [x - left, y - top]));
                                } else {
                                    self.turning.push((start..at, command.element, [left, top]));
                                }
                            }
                            if !look.is_clipped {
                                self.dressed.push(command.element);
                            }
                            Some((start + look.content.start..start + look.content.end, look.is_clear))
                        }),
                    };
                    if let Some((content, is_clear)) = container {
                        self.contents.push(content.start);
                        if !content.is_empty() && at <= end && pending.len() < LIMIT {
                            let mut child_outer = outer_turn;
                            for header in &commands[start..content.start] {
                                if let Step::Group { effect, end: g_end } = header.step
                                    && g_end as usize > content.start
                                {
                                    match effect {
                                        Effect::Transform(t) => {
                                            self.outer_turns.push(OuterTurn {
                                                parent: child_outer,
                                                end: g_end,
                                                element: header.element,
                                                transform: Some(t),
                                            });
                                            child_outer = self.outer_turns.len() as u32 - 1;
                                        }
                                        Effect::Project { .. } => {
                                            self.outer_turns.push(OuterTurn {
                                                parent: child_outer,
                                                end: g_end,
                                                element: header.element,
                                                transform: None,
                                            });
                                            child_outer = self.outer_turns.len() as u32 - 1;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            let parent = command.element;
                            let clip = Some((parent, page.identity(parent).0));
                            pending.push((
                                content.start,
                                content.end,
                                clip,
                                clip,
                                if is_clear { keeper } else { clip },
                                child_outer,
                            ));
                        }
                    }
                    if start + 1 < at
                        && at <= end
                        && pending.len() < LIMIT
                        && matches!(effect, Effect::Transform(_) | Effect::Composite(_))
                        && commands.get(start..at).is_some_and(|steps| only_shifts(steps) || holds_cut(steps))
                    {
                        let child_outer = if let Effect::Transform(t) = effect {
                            self.outer_turns.push(OuterTurn {
                                parent: outer_turn,
                                end: at as u32,
                                element: command.element,
                                transform: Some(t),
                            });
                            self.outer_turns.len() as u32 - 1
                        } else {
                            outer_turn
                        };
                        pending.push((start + 1, at, host, Some((command.element, 0)), keeper, child_outer));
                    }
                }
                self.starts.push(start);
                if let Some(place) = self.places.last_mut().filter(|place| place.scope == first && place.element == command.element) {
                    place.run.end += 1;
                } else {
                    let (element, id) = (command.element, page.identity(command.element).0);
                    let parent = page.layout.tree.host(element).unwrap_or(NIL);
                    self.places.push(Place { scope: first, parent, host: host.map(|(e, _)| e), start, run: self.starts.len() - 1..self.starts.len(), element, id });
                }
                if !tracks || self.picked == Some(start) {
                    continue;
                }
                let mut owner = if command.element == last_owner_el {
                    last_owner
                } else {
                    let found = self.memory.owner(page, command.element, stop);
                    last_owner_el = command.element;
                    last_owner = found;
                    found
                };
                let turned = self.turned.len();
                if owner != open.last().map(|&(element, _)| element) {
                    if owner.is_none() {
                        open.clear();
                    } else {
                        chain.clear();
                        while let Some(element) = owner {
                            chain.push(element);
                            let parent = page.layout.tree.n(element).parent;
                            if parent == NIL {
                                break;
                            }
                            owner = self.memory.owner(page, parent, stop);
                        }
                        let kept = open.iter().zip(chain.iter().rev()).take_while(|((element, _), owner)| element == *owner).count();
                        open.truncate(kept);
                        for &element in chain.iter().rev().skip(kept) {
                            let index = self.source(page, element, commands, (first, keeper, outer_turn), start..at, now);
                            open.push((element, index.map_or(NIL, |i| i as u32)));
                        }
                    }
                }
                for &(_, index) in &open {
                    if let Some(source) = self.sources.get_mut(index as usize) {
                        source.end = at;
                    }
                }
                if !tracks_effects || open.is_empty() {
                    continue;
                }
                let is_unseen = (tracks_fade || tracks_scale || watches_matching)
                    && !self.unseen.is_empty()
                    && self.unseen.binary_search(&start).is_ok();
                let fade = if !tracks_fade {
                    None
                } else if is_unseen {
                    page.movers.channel_track(&page.layout.tree, command.element, Channel::Opacity).map(ExitOpacity::unseen)
                } else {
                    commands
                        .get(start..at)
                        .filter(|steps| {
                            steps.last().is_some_and(|leaf| {
                                matches!(leaf.step, Step::Fill { .. } | Step::Content(_))
                                    && page.movers.has_motion(leaf.element)
                            })
                        })
                        .and_then(|steps| page.exit_fade(steps, now))
                };
                let fade = fade.map(|fade| (start..at, fade));
                let shown = start + usize::from(is_unseen);
                let command = commands.get(shown).unwrap_or(command);
                let scaling = if tracks_scale {
                    commands.get(shown..at).and_then(|steps| {
                        let ([fill] | [_, fill]) = steps else { return None };
                        let Step::Fill { shell, .. } = fill.step else { return None };
                        if !page.movers.has_motion(fill.element) {
                            return None;
                        }
                        page.exit_scale(
                            command,
                            (&commands[..start], &self.outer_turns, outer_turn, &self.turned[..turned]),
                            fill.element,
                            now,
                            Some(shell.frame),
                        )
                    })
                } else {
                    None
                };
                let color = if tracks_color {
                    commands
                        .get(start..at)
                        .filter(|steps| {
                            steps.last().is_some_and(|leaf| {
                                matches!(leaf.step, Step::Fill { .. }) && page.movers.has_motion(leaf.element)
                            })
                        })
                        .and_then(|steps| page.exit_color(steps, now))
                        .map(|color| (start..at, color))
                } else {
                    None
                };
                if fade.is_some() || scaling.is_some() || color.is_some() || watches_matching {
                    if open.len() == 1 {
                        if let Some(source) = self.sources.get_mut(open[0].1 as usize) {
                            if command.element != source.element && let Some(scale) = scaling {
                                source.scales.push((start..at, scale));
                            }
                            if let Some(fade) = fade {
                                source.fades.push(fade);
                            }
                            if let Some(color) = color {
                                source.colors.push(color);
                            }
                            if watches_matching
                                && let Some(matched) = page.matched_owner(command.element, source.element)
                            {
                                record_matched(&mut source.matched, start..at, matched);
                            }
                        }
                    } else {
                        for &(_, index) in &open {
                            if let Some(source) = self.sources.get_mut(index as usize) {
                                if command.element != source.element && let Some(scale) = &scaling {
                                    source.scales.push((start..at, scale.clone()));
                                }
                                source.fades.extend(fade.clone());
                                source.colors.extend(color.clone());
                                if watches_matching
                                    && let Some(matched) = page.matched_owner(command.element, source.element)
                                {
                                    record_matched(&mut source.matched, start..at, matched);
                                }
                            }
                        }
                    }
                }
            }
            open.clear();
            let Some(next) = pending.pop() else { break };
            scope = next;
        }
        self.pending = pending;
        self.chain = chain;
        self.open = open;
        self.note_lifted(page);
        for &(at, id) in waves {
            let at = at as usize;
            for source in self.sources.iter_mut().filter(|source| (source.start..source.end).contains(&at)) {
                let around = commands.get(source.start + usize::from(source.is_unseen)..at).unwrap_or_default();
                if !around.iter().any(|c| c.step.is_layer() && matches!(c.step, Step::Group { end, .. } if end as usize > at)) {
                    source.waves.push(id);
                }
            }
        }
        if self.contents.len() > 1 {
            self.contents.sort_unstable();
        }
        if self.dressed.len() > 1 {
            self.dressed.sort_unstable();
            self.dressed.dedup();
        }
        if self.turned.len() > 1 {
            self.turned.sort_unstable_by_key(|&(element, _)| element);
        }
        self.fades.clear();
        if tracks && !self.is_hosted {
            if page.movers.fades && !self.sources.is_empty() {
                self.fades.extend(commands.iter().enumerate().filter_map(|(at, command)| {
                    let Step::Group { effect: Effect::Opacity(_), end } = command.step else { return None };
                    let end = end as usize;
                    if !page.movers.has_motion(command.element)
                        || !self.sources.iter().any(|source| source.start <= at && end <= source.end)
                    {
                        return None;
                    }
                    let track = page.movers.opacity_track(&page.layout.tree, command.element)?;
                    Some((at..end, ExitOpacity::eased(track, now)?))
                }));
            }
            self.follow(page, commands, turns, changed);
        }
        if !self.samples.is_empty() {
            if self.places.len() > 1 {
                self.places.sort_by_key(|place| place.start);
            }
            self.places_sorted = true;
            self.place_samples(page);
            if self.samples.len() > 1 {
                arrange(&mut self.samples, &self.orders, &mut self.arrange_order, &mut self.arrange_sorted);
            }
        } else {
            self.places_sorted = self.places.len() <= 1;
        }
        self.dresses.clear();
        if !self.dressed.is_empty() {
            let hosts = self.sources.iter().filter_map(|source| source.host.map(|(host, _)| host));
            let hosts = hosts.chain(self.samples.iter().filter_map(|sample| sample.host));
            self.dresses.extend(hosts.filter(|host| self.dressed.binary_search(host).is_ok()));
            if self.dresses.len() > 1 {
                self.dresses.sort_unstable();
                self.dresses.dedup();
            }
        }
        for &(id, new) in &self.taken {
            let arrival = commands.iter().position(|command| command.element == new).unwrap_or(commands.len());
            self.samples.retain(|sample| sample.id != id || sample.painted_at(commands) <= arrival);
        }
        for &(id, matched, arrival) in &self.taken_parts {
            let skip = match arrival {
                None => true,
                Some(new) => {
                    let arrival = commands.iter().position(|command| command.element == new).unwrap_or(commands.len());
                    self.samples.iter().any(|sample| sample.id == id && sample.painted_at(commands) > arrival)
                }
            };
            if skip {
                self.skipped.push((id, matched));
            }
        }
        self.rebuild_leaving_hosts();
    }

    fn note_lifted(&mut self, page: &PageLayout) {
        let tree = &page.layout.tree;
        for index in 0..self.sources.len() {
            let view = &self.sources[index];
            if view.is_unseen || !view.departure.lifts_out() {
                continue;
            }
            let (start, end) = (view.start, view.end);
            let mut at = tree.n(view.element).parent;
            while at != NIL {
                if let Some(block) = self.sources.get_mut(self.memory.source(at)).filter(|block| block.element == at) {
                    let is_outer = block.departure.lifts_out();
                    if !block.is_unseen && block.start <= start && end <= block.end {
                        block.lifted.push(index);
                        self.sources[index].lifts = true;
                    }
                    if is_outer {
                        break;
                    }
                }
                at = tree.n(at).parent;
            }
        }
    }

    fn lift(&mut self, page: &PageLayout) -> Vec<u64> {
        let (former, mut lifted) = (&mut self.memory.former, Vec::new());
        let concealed: Vec<_> = if page.concealed.sources.is_empty() {
            Vec::new()
        } else {
            former.iter().filter(|outer| !outer.lifted.is_empty() && page.concealed.sources.iter().any(|key| key.0 == outer.id))
                .flat_map(|outer| outer.lifted.iter().copied()).collect()
        };
        for index in 0..former.len() {
            let block = &former[index];
            let is_drawn = |parent: Host| parent.is_none_or(|(parent, id)| page.present(parent, id));
            if block.lifted.is_empty()
                || lifted.contains(&block.id)
                || !block.departure.has_side()
                || page.present(block.element, block.id)
                || page.row_moves.leaving(block.id).is_some()
                || !is_drawn(block.parent)
            {
                continue;
            }
            let (id, host, parent, carrier, origin) = (block.id, block.host, block.parent, block.carrier, block.carrier_origin);
            for view in std::mem::take(&mut former[index].lifted) {
                if concealed.contains(&view) {
                    continue;
                }
                let view = &mut former[view];
                if page.present(view.element, view.id) {
                    continue;
                }
                (view.host, view.parent, view.carrier, view.carrier_origin) = (host, parent, carrier, origin);
                lifted.push(view.id);
                self.taken_parts.push((id, view.element, None));
            }
        }
        lifted
    }

    fn follow(&mut self, page: &PageLayout, commands: &[Command], origins: &[(usize, [f64; 2])], changed: bool) {
        let movers = &page.movers;
        let was = std::mem::replace(&mut self.known, [movers.runs, commands.len()]);
        let turned = was != self.known || changed || movers.is_turned || !movers.glides || self.slides.is_turned();
        if (!movers.glides || !turned) && self.slides.is_empty() {
            return;
        }
        let keeps = !turned && self.sources.len() == self.memory.former.len()
            && self.sources.iter_mut().zip(&self.memory.former).all(|(source, old)| {
                source.slides = old.slides.clone();
                old.id == source.id && old.start == source.start && old.end == source.end && old.is_carried() == source.is_carried()
            });
        debug_assert!(!keeps || self.slides.fits(commands));
        if keeps {
            return;
        }
        if Arc::get_mut(&mut self.slides).is_none() {
            self.slides = Arc::new(ExitSlides::default());
        }
        let Some(slides) = Arc::get_mut(&mut self.slides) else { return };
        slides.clear();
        if movers.glides && !self.sources.is_empty() {
            self.memory.stir(page);
            let memory = &self.memory;
            let scratch = &mut self.slide_scratch;
            scratch.begin_origins(page.layout.tree.nodes.len());
            for source in &mut self.sources {
                source.slides = if memory.is_stirred(source.element) {
                    slides.capture(
                        page,
                        (commands, origins),
                        source.start..source.end,
                        (source.element, source.is_carried()),
                        |e| memory.is_gliding(e),
                        scratch,
                    )
                } else {
                    0..0
                };
            }
        } else {
            for source in &mut self.sources {
                source.slides = 0..0;
            }
        }
    }

    fn place_samples(&mut self, page: &PageLayout) {
        let tree = &page.layout.tree;
        if self.round == u32::MAX {
            self.round = 0;
            self.found.clear();
        }
        self.round += 1;
        let round = self.round;
        self.found.resize(tree.nodes.len().max(self.found.len()), Found::default());
        for (index, place) in self.places.iter().enumerate() {
            let fresh = Found { round, host: place.host, own: None, last: None, inside: None, any: index as u32 };
            let mut at = place.element;
            while at != NIL && Some(at) != place.host && self.found[at as usize].round != round {
                self.found[at as usize] = fresh;
                at = tree.n(at).parent;
            }
            let own = &mut self.found[place.element as usize];
            if own.round != round {
                continue;
            }
            if own.host == place.host {
                own.own.get_or_insert(index as u32);
                own.last = Some(index as u32);
            } else if Some(place.element) == place.host {
                own.inside = Some(index as u32);
            }
        }
        self.beyond.clear();
        let samples = &self.samples;
        let ghosts: Vec<_> = if self.active.iter().any(|entry| entry.trail.is_sunk) {
            let ghosts = self.active.iter().filter(|entry| !entry.trail.is_sunk && entry.under.is_none()).map(|entry| entry.exit.id());
            ghosts.filter(|&id| samples.iter().any(|sample| sample.id == id)).collect()
        } else {
            Vec::new()
        };
        let mut active = self.active.iter_mut();
        let mut last_under: Option<(u32, Option<usize>, Option<usize>)> = None;
        for sample in &mut self.samples {
            let Some(entry) = active.find(|entry| entry.exit.id() == sample.id) else { break };
            self.orders.push(entry.order);
            if entry.is_front {
                entry.place = (usize::MAX, false);
                continue;
            }
            sample.host = entry
                .order
                .parent
                .and_then(|(parent, _)| dressed_around(page, &self.dressed, parent, sample.host))
                .or(sample.host);
            if let Some((under, _)) = entry.under {
                last_under = last_under.filter(|&(known, ..)| known == under);
                let (_, before, scope) = *last_under.get_or_insert_with(|| {
                    let inside = self.places.iter().filter(|place| place.element != under && page.is_part_of(place.element, &[under]));
                    let (before, scope) = inside.min_by_key(|place| place.start).map(|place| (place.start, place.scope)).unzip();
                    (under, before, scope)
                });
                (sample.before, sample.scope) = (before, scope);
                entry.place = (sample.before.unwrap_or(usize::MAX), false);
                continue;
            }
            let trail = &entry.trail;
            let place = |&(element, id): &(u32, u64)| {
                self.found.get(element as usize).filter(|found| found.round == round && page.present(element, id))
            };
            let own = |view: &(u32, u64), over: bool| {
                let found = place(view)?;
                let own = if over { found.last } else { found.own };
                if Some(view.0) == sample.host { found.inside } else { own.filter(|_| found.host == sample.host) }
            };
            let at = |index: u32| self.places.get(index as usize).map(|place| (place.start, place.scope));
            let parent = entry.order.parent.map(|(parent, _)| parent);
            let is_hosted = self.is_hosted;
            let views = trail.views.iter().filter(|&&(e, _)| is_hosted || !page.effects.cuts(e) || tree.host(e) != parent);
            let before = match trail.parent {
                Some((host, _)) => {
                    let any = |e: u32| self.found.get(e as usize).filter(|found| found.round == round && found.host == sample.host).map(|found| found.any);
                    let next = views.clone().find_map(|view| {
                        let ghost = ghosts.contains(&view.1).then_some(Err(view.1));
                        ghost.filter(|_| trail.is_sunk).or_else(|| place(view).and_then(|_| any(view.0)).map(Ok))
                    });
                    if let Some(Err(ghost)) = next
                        && let Some(order) = self.orders.last_mut()
                    {
                        order.under = Some(ghost);
                        continue;
                    }
                    next.and_then(Result::ok).and_then(at).or_else(|| {
                        let next = self.beyond.first(page, host, sample.host, any);
                        let over = trail.over.iter().find_map(|&(element, id, count)| {
                            let place = self.places.get(own(&(element, id), true)? as usize)?;
                            Some((self.starts[place.run.end - count.min(place.run.len())], place.scope))
                        });
                        next.and_then(at).into_iter().chain(over).min()
                    })
                }
                None => views.clone().find_map(|view| own(view, false)).and_then(at),
            };
            (sample.before, sample.scope) = before.unzip();
            entry.place = (sample.before.unwrap_or(usize::MAX), false);
        }
        for index in 0..self.samples.len() {
            let Some(ghost) = self.orders[index].under.and_then(|ghost| self.samples.iter().find(|sample| sample.id == ghost)) else { continue };
            let (host, before, scope) = (ghost.host, ghost.before, ghost.scope);
            let sample = &mut self.samples[index];
            (sample.host, sample.before, sample.scope) = (host, before, scope);
            if let Some(entry) = self.active.iter_mut().find(|entry| entry.exit.id() == sample.id) {
                entry.place = (before.unwrap_or(usize::MAX), false);
            }
        }
        for sample in self.samples.iter_mut().filter(|sample| sample.inside.is_some()) {
            (sample.host, sample.before, sample.scope) = (None, None, None);
        }
    }

    fn settle_turns(&mut self, page: &PageLayout, inside: Range<usize>) {
        if self.turning.is_empty() {
            return;
        }
        let mut keep = 0;
        for read in 0..self.turning.len() {
            let is_around = {
                let (range, _, _) = &self.turning[read];
                range.start <= inside.start && inside.end <= range.end
            };
            if is_around {
                let (_, element, [left, top]) = self.turning[read];
                let [x, y] = self.origin(page, element);
                self.turned.push((element, [x - left, y - top]));
            } else {
                if keep != read {
                    self.turning.swap(keep, read);
                }
                keep += 1;
            }
        }
        self.turning.truncate(keep);
    }

    #[inline]
    fn origin(&mut self, page: &PageLayout, element: u32) -> [f64; 2] {
        if element == NIL {
            return [0., 0.];
        }
        let round = self.origin_round;
        if let Some(&(seen, cached)) = self.origins.get(element as usize) && seen == round {
            return cached;
        }
        self.origin_miss(page, element)
    }

    fn origin_miss(&mut self, page: &PageLayout, element: u32) -> [f64; 2] {
        let round = self.origin_round;
        let tree = &page.layout.tree;
        self.origin_chain.clear();
        let mut at = element;
        let mut base = [0., 0.];
        while at != NIL {
            if let Some(&(seen, cached)) = self.origins.get(at as usize) && seen == round {
                base = cached;
                break;
            }
            self.origin_chain.push(at);
            let node = tree.n(at);
            if !node.kind.transparent() && page.matching.arriving_frame(at).is_some() {
                break;
            }
            at = node.parent;
        }
        let has_projected = !page.movers.projected_elements.is_empty();
        let has_poses = !page.poses.is_empty();
        let has_slides = !page.movers.updates.slides_empty();
        for &node_id in self.origin_chain.iter().rev() {
            let node = tree.n(node_id);
            if !node.kind.transparent() {
                let arrival = page.matching.arriving_frame(node_id);
                let shown = if has_projected || page.movers.has_motion(node_id) {
                    page.movers.shown_pose(node_id)
                } else {
                    None
                };
                if arrival.is_none() && shown.is_none() {
                    let offset = if has_poses {
                        match page.poses.get(&node_id) {
                            Some(pose) => {
                                let [x, y] = pose.offset;
                                [if node.has(bit::MIRRORED) { -x } else { x }, y]
                            }
                            None => [0.; 2],
                        }
                    } else {
                        [0.; 2]
                    };
                    let mut delta = [node.frame.x + offset[0], node.frame.y + offset[1]];
                    if matches!(node.kind, Kind::Scroll | Kind::HScroll) {
                        let scroll = tree.offset(node_id);
                        let slide = if has_slides { page.movers.updates.slide(node_id) } else { [0.0; 2] };
                        delta[0] -= scroll.x + slide[0];
                        delta[1] -= scroll.y + slide[1];
                    }
                    base[0] += delta[0];
                    base[1] += delta[1];
                } else {
                    let frame = arrival.unwrap_or_else(|| page.placed_frame_with(node_id, node.frame, shown));
                    let offset = match shown {
                        Some((_, turn)) => turn.offset,
                        None if !has_poses => [0.; 2],
                        None => match page.poses.get(&node_id) {
                            Some(pose) => {
                                let [x, y] = pose.offset;
                                [if node.has(bit::MIRRORED) { -x } else { x }, y]
                            }
                            None => [0.; 2],
                        },
                    };
                    let mut delta = [frame.x + offset[0], frame.y + offset[1]];
                    if matches!(node.kind, Kind::Scroll | Kind::HScroll) {
                        let scroll = tree.offset(node_id);
                        let slide = if has_slides { page.movers.updates.slide(node_id) } else { [0.0; 2] };
                        delta[0] -= scroll.x + slide[0];
                        delta[1] -= scroll.y + slide[1];
                    }
                    if arrival.is_some() {
                        base = delta;
                    } else {
                        base[0] += delta[0];
                        base[1] += delta[1];
                    }
                }
            }
            if let Some(slot) = self.origins.get_mut(node_id as usize) {
                *slot = (round, base);
            }
        }
        base
    }

    #[inline]
    fn row_around(&mut self, page: &PageLayout, element: u32) -> Option<Row> {
        let round = self.row_round;
        if let Some(&(seen, slot)) = self.row_slots.get(element as usize) && seen == round {
            return (slot != NIL).then(|| self.row_values[slot as usize]);
        }
        self.row_around_miss(page, element)
    }

    fn row_around_miss(&mut self, page: &PageLayout, element: u32) -> Option<Row> {
        let round = self.row_round;
        let tree = &page.layout.tree;
        let mut at = element;
        let (stop, slot) = loop {
            if let Some(&(seen, slot)) = self.row_slots.get(at as usize) && seen == round {
                break (at, slot);
            }
            let parent = tree.n(at).parent;
            if parent == NIL {
                break (NIL, NIL);
            }
            if tree.is_lazy(parent) {
                let slot = match page.row_key(parent, tree.n(at).row) {
                    Some(key) => {
                        let id = |e| (e, page.identity(e).0);
                        let index = self.row_values.len() as u32;
                        self.row_values.push(Row { list: id(parent), child: id(at), key });
                        index
                    }
                    None => NIL,
                };
                if let Some(entry) = self.row_slots.get_mut(at as usize) {
                    *entry = (round, slot);
                }
                break (at, slot);
            }
            at = parent;
        };
        let mut from = element;
        while from != stop && from != NIL {
            if let Some(entry) = self.row_slots.get_mut(from as usize) {
                *entry = (round, slot);
            }
            from = tree.n(from).parent;
        }
        (slot != NIL).then(|| self.row_values[slot as usize])
    }

    fn source(
        &mut self,
        page: &PageLayout,
        element: u32,
        commands: &[Command],
        (scope, host, outer_turn): (usize, Host, u32),
        range: Range<usize>,
        now: f64,
    ) -> Option<usize> {
        let node = page.layout.tree.n(element);
        if self.sources.len() >= LIMIT || matches!(node.kind, Kind::Media) {
            return None;
        }
        let instance = page.instance(element)? as usize;
        let index = self.sources.len();
        let departure = self.memory.departure(page, element, instance, index)?;
        let parent = page.layout.tree.host(element).map(|e| (e, page.identity(e).0));
        let parent_origin = parent.map_or([0.; 2], |(parent, _)| self.origin(page, parent));
        let shown_pose = page.movers.shown_pose(element);
        let arriving = page.matching.arriving_frame(element);
        let frame = page.shown_frame_at_with(element, parent_origin, shown_pose, arriving);
        let (carrier, carrier_origin) = if self.is_hosted {
            let carrier = page.layer_around(element).map(|e| (e, page.identity(e).0));
            (carrier, carrier.map_or([0.; 2], |(carrier, _)| self.origin(page, carrier)))
        } else {
            (parent, parent_origin)
        };
        self.settle_turns(page, range.clone());
        let is_unseen = !self.unseen.is_empty() && self.unseen.binary_search(&range.start).is_ok();
        let steps = commands.get(range.start + usize::from(is_unseen)..range.end)?;
        let has_running = page.movers.runs > 0;
        let has_motion = has_running && page.movers.has_motion(element);
        let motion = if !has_motion {
            None
        } else if let Some(placement) = page.exit_geometry(element, frame, steps, &departure, shown_pose, arriving) {
            Some(ExitMotion::Geometry(placement))
        } else if arriving.is_none()
            && let Some(center) = page.movers.moving_center(&page.layout.tree, element)
        {
            let from = center.value(now);
            Some(ExitMotion::Translation(Box::new(Translation { center, from })))
        } else {
            None
        };
        let scale = if has_running {
            let first_step = steps.first()?;
            if page.movers.has_exit_scale()
                && has_motion
                && first_step.element == element
                && matches!(first_step.step, Step::Group { effect: Effect::Transform(_), .. })
            {
                page.exit_scale(
                    first_step,
                    (&commands[..range.start], &self.outer_turns, outer_turn, &self.turned),
                    element,
                    now,
                    None,
                )
            } else {
                None
            }
        } else {
            None
        };
        let row = self.row_around(page, element);
        self.sources.push(Source {
            scale,
            motion,
            scope,
            is_unseen: is_unseen && commands[range.start].element == element,
            host,
            parent,
            carrier,
            carrier_origin,
            scales: Vec::new(),
            fades: Vec::new(),
            colors: Vec::new(),
            matched: Vec::new(),
            slides: 0..0,
            waves: Vec::new(),
            entered: page.drawn_tab(element, page.entrances.pose(element).filter(|pose| page.entrances.interval(element).is_none() && pose.opacity > 0. && pose.scale > 0.)),
            id: departure.element.0,
            start: range.start,
            end: range.end,
            element,
            frame: page.turned_frame_with(element, frame, shown_pose, arriving),
            anchor: page.pivot(element, Frame { x: 0., y: 0., width: 1., height: 1. }),
            row,
            departure,
            depth: page.paints[element as usize].depth,
            lifts: false,
            lifted: Vec::new(),
        });
        Some(index)
    }
}

fn exit_picture(owner: u32, commands: &[Command]) -> Option<(u32, Frame)> {
    let (picture, groups) = commands.split_last()?;
    let Step::Content(Op::Picture { frame, radius: 0. }) = picture.step else { return None };
    match groups {
        [] => Some((picture.element, frame)),
        [group] if group.element == owner && matches!(group.step, Step::Group { effect: Effect::Transform(_), .. }) => {
            Some((picture.element, frame))
        }
        _ => None,
    }
}

fn record_matched(matched: &mut Vec<(Range<usize>, u32)>, range: Range<usize>, element: u32) {
    if let Some((last, id)) = matched.last_mut()
        && *id == element
        && last.end == range.start
    {
        last.end = range.end;
    } else {
        matched.push((range, element));
    }
}

fn dressed_around(page: &PageLayout, dressed: &[u32], inner: u32, outer: Option<u32>) -> Option<u32> {
    if dressed.is_empty() {
        return None;
    }
    let mut at = inner;
    while at != NIL && Some(at) != outer {
        if dressed.binary_search(&at).is_ok() {
            return Some(at);
        }
        at = page.layout.tree.n(at).parent;
    }
    None
}

struct Look {
    content: Range<usize>,
    is_turned: bool,
    is_clipped: bool,
    is_clear: bool,
}

fn dressed(steps: &[Command]) -> Option<Look> {
    let [Command { element: own, step: Step::Group { end: last, .. }, .. }, ..] = steps else { return None };
    let start = (*last as usize).checked_sub(steps.len())?;
    let (mut content, mut until) = (0, steps.len());
    let (mut is_dressed, mut is_turned, mut is_clear, mut is_clipped) = (false, false, true, false);
    while !is_clipped
        && let Some(Command { element, step: Step::Group { effect, end }, .. }) = steps.get(content)
        && element == own
        && end == last
    {
        match effect {
            Effect::Transform(by) if content == 0 => {
                is_turned = (by.a, by.b, by.c, by.d) != (1., 0., 0., 1.);
                (is_dressed, is_clear) = (is_turned, !is_turned);
            }
            Effect::Project { .. } => (is_dressed, is_turned, is_clear) = (true, true, false),
            Effect::Opacity(by) => (is_dressed, is_clear) = (true, is_clear && *by == 1.),
            Effect::Mix(_) | Effect::Blur(_) | Effect::Shadow { .. } | Effect::AlphaFilter(_) | Effect::Shader { .. } => (is_dressed, is_clear) = (true, false),
            Effect::Mask { kind, stencil, .. } => {
                (is_dressed, is_clear) = (true, false);
                if *kind == MaskKind::Content {
                    until = until.min((*stencil as usize).checked_sub(start)?);
                }
            }
            Effect::Clip(_) if is_dressed => (is_clipped, is_clear) = (true, false),
            _ => break,
        }
        content += 1;
    }
    if !is_dressed {
        return None;
    }
    let clip = if is_clipped { None } else { own_clip(steps.get(..until)?, *own, start, content) };
    Some(Look {
        is_turned,
        is_clipped: is_clipped || clip.is_some(),
        is_clear: is_clear && clip.is_none(),
        content: clip.unwrap_or(content..until),
    })
}

fn own_clip(steps: &[Command], own: u32, start: usize, mut at: usize) -> Option<Range<usize>> {
    while let Some(Command { element, step, .. }) = steps.get(at)
        && *element == own
    {
        let end = match step {
            Step::Group { end, .. } => (*end as usize).checked_sub(start)?.max(at + 1),
            _ => at + 1,
        };
        if matches!(step, Step::Group { effect: Effect::Clip(_), .. }) {
            let is_last = steps.get(end..)?.iter().all(|command| command.element == own);
            return is_last.then_some(at + 1..end);
        }
        at = end;
    }
    None
}

fn only_shifts(steps: &[Command]) -> bool {
    let [Command { step: Step::Group { effect: Effect::Transform(by), .. }, element, .. }, next, ..] = steps else { return false };
    let dresses = matches!(next.step, Step::Group { effect, .. } if effect.is_look());
    (by.a, by.b, by.c, by.d) == (1., 0., 0., 1.) && (next.element != *element || !dresses)
}

fn holds_cut(steps: &[Command]) -> bool {
    matches!(steps, [Command { step: Step::Group { effect: Effect::Composite(_), .. }, .. }, ..])
}

fn arrange(samples: &mut [Sample], orders: &[Order], order: &mut Vec<usize>, sorted: &mut Vec<Sample>) {
    let place = |sample: &Sample| (sample.host, sample.scope, sample.before);
    order.clear();
    order.extend(0..samples.len());
    order.sort_by_key(|&at| (place(&samples[at]), orders[at].painted));
    for siblings in order.chunk_by_mut(|&a, &b| place(&samples[a]) == place(&samples[b]) && orders[a].parent == orders[b].parent) {
        if siblings.iter().any(|&at| orders[at].is_sunk && orders[at].under.is_none()) {
            let rank = |at: usize| (orders[at].is_sunk, orders[at].rank, at);
            siblings.sort_by(|&a, &b| orders[a].depth.total_cmp(&orders[b].depth).then_with(|| rank(a).cmp(&rank(b))));
        } else if siblings.iter().any(|&at| orders[at].rank == usize::MAX && orders[at].depth.is_finite()) {
            let depth = |at: usize| Some(orders[at].depth).filter(|depth| depth.is_finite()).unwrap_or(0.);
            siblings.sort_by(|&a, &b| depth(a).total_cmp(&depth(b)).then_with(|| (orders[a].rank, a).cmp(&(orders[b].rank, b))));
        } else {
            siblings.sort_by_key(|&at| (orders[at].rank, at));
        }
    }
    for at in 0..samples.len() {
        let Some(ghost) = orders[at].under else { continue };
        order.retain(|&other| other != at);
        let place = order.iter().position(|&other| samples[other].id == ghost).unwrap_or(order.len());
        order.insert(place, at);
    }
    sorted.clear();
    sorted.extend(order.iter().map(|&at| samples[at]));
    order.sort_by_key(|&at| (place(&samples[at]), at));
    for (&slot, &sample) in order.iter().zip(sorted.iter()) {
        samples[slot] = sample;
    }
}

fn later<'a>(places: &'a [Place], source: &Source) -> impl Iterator<Item = &'a Place> + use<'a> {
    let (host, end) = (source.host.map(|(e, _)| e), source.end);
    places.iter().filter(move |place| place.host == host && place.start >= end).take(TRAIL)
}

#[cfg(test)]
mod geometry_cache_tests {
    use super::*;
    use crate::display::paint::Pose;

    #[test]
    fn cached_origin_matches_content_origin_and_refreshes_across_rounds() {
        let mut page = PageLayout::default();
        let root = page.layout.tree.create_default(Kind::ZStack);
        let scroll = page.layout.tree.create_default(Kind::Scroll);
        let row = page.layout.tree.create_default(Kind::VStack);
        let bubble = page.layout.tree.create_default(Kind::Rect);
        for _ in [root, scroll, row, bubble] {
            page.paints.push(Default::default());
        }
        page.layout.tree.set_children(root, &[scroll]);
        page.layout.tree.set_children(scroll, &[row]);
        page.layout.tree.set_children(row, &[bubble]);
        page.layout.tree.put(root, Frame { x: 0., y: 0., width: 400., height: 600. });
        page.layout.tree.put(scroll, Frame { x: 10., y: 20., width: 380., height: 560. });
        page.layout.tree.put(row, Frame { x: 0., y: 120., width: 380., height: 64. });
        page.layout.tree.put(bubble, Frame { x: 24., y: 8., width: 200., height: 48. });
        page.layout.tree.own_scroll(scroll).offset = crate::layout::tree::Point { x: 0., y: 40. };
        page.poses.insert(row, Pose { offset: [6., -4.], ..Default::default() });

        let mut groups = ExitGroups::default();
        groups.origin_round = 1;
        groups.origins.resize(page.layout.tree.nodes.len(), (0, [0., 0.]));
        let first = groups.origin(&page, bubble);
        assert_eq!(first, page.content_origin(bubble, true));
        assert_eq!(groups.origin(&page, row), page.content_origin(row, true));
        assert_eq!(groups.origin(&page, bubble), first);

        page.poses.insert(row, Pose { offset: [16., 12.], ..Default::default() });
        groups.origin_round = 2;
        assert_eq!(groups.origin(&page, bubble), page.content_origin(bubble, true));
    }

    #[test]
    fn turned_frame_with_matches_matrix_bounds_for_offset_and_rotation() {
        let mut page = PageLayout::default();
        let e = page.layout.tree.create_default(Kind::Rect);
        page.paints.push(Default::default());
        let frame = Frame { x: 40., y: 60., width: 120., height: 50. };
        let offset_turn = Turn { scale: [1., 1.], angle: 0., offset: [14., -9.] };
        let fast = page.turned_frame_with(e, frame, Some((frame, offset_turn)), None);
        assert_eq!(fast, Frame { x: 54., y: 51., ..frame });

        let rotated = Turn { scale: [1., 1.], angle: 45., offset: [10., 5.] };
        let slow = page.turned_frame_with(e, frame, Some((frame, rotated)), None);
        let [px, py] = page.pivot(e, frame);
        let placed = page.turned(e, rotated, frame).bounds(Frame { x: px, y: py, width: 0., height: 0. });
        assert_eq!(slow, Frame { x: frame.x + placed.x - px, y: frame.y + placed.y - py, ..frame });
    }

    #[test]
    fn origin_miss_plain_fast_path_matches_mirrored_pose_and_transparent_nodes() {
        let mut page = PageLayout::default();
        let root = page.layout.tree.create_default(Kind::ZStack);
        let wrapper = page.layout.tree.create_default(Kind::Conditional);
        let row = page.layout.tree.create_default(Kind::HStack);
        let child = page.layout.tree.create_default(Kind::Rect);
        for _ in [root, wrapper, row, child] {
            page.paints.push(Default::default());
        }
        page.layout.tree.set_children(root, &[wrapper]);
        page.layout.tree.set_children(wrapper, &[row]);
        page.layout.tree.set_children(row, &[child]);
        page.layout.tree.put(root, Frame { x: 5., y: 10., width: 300., height: 400. });
        page.layout.tree.put(row, Frame { x: 12., y: 30., width: 200., height: 50. });
        page.layout.tree.put(child, Frame { x: 7., y: 4., width: 40., height: 20. });
        page.layout.tree.m(row).bits |= bit::MIRRORED;
        page.poses.insert(row, Pose { offset: [9., -3.], ..Default::default() });

        let mut groups = ExitGroups::default();
        groups.origin_round = 1;
        groups.origins.resize(page.layout.tree.nodes.len(), (0, [0., 0.]));
        assert_eq!(groups.origin(&page, child), page.content_origin(child, true));
        assert_eq!(groups.origin(&page, child), [5. + 12. - 9. + 7., 10. + 30. - 3. + 4.]);
    }
}

