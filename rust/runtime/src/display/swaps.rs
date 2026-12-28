use super::{Shell, Stage};
use crate::{
    hashing::Map,
    identity::InstanceId,
    layout::{page::PageLayout, tree::{NIL, bit}},
    model::{Frame, TableRange},
};
use loom_motion::{Curve, digit, is_format};
use std::sync::Arc;

const LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapMove {
    Fade,
    Flip,
    Push(Edge),
    MoveIn(Edge),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwapPose {
    pub offset: [f64; 2],
    pub opacity: f64,
}

impl Edge {
    fn across(self, [width, height]: [f64; 2]) -> f64 {
        if matches!(self, Self::Left | Self::Right) {
            width
        } else {
            height
        }
    }

    fn pose(self, distance: f64, opacity: f64) -> SwapPose {
        SwapPose {
            offset: match self {
                Self::Left => [-distance, 0.],
                Self::Right => [distance, 0.],
                Self::Top => [0., -distance],
                Self::Bottom => [0., distance],
            },
            opacity: opacity.min(1.),
        }
    }
}

impl SwapMove {
    pub fn poses(self, progress: f64, size: [f64; 2]) -> [SwapPose; 2] {
        let left = 1. - progress;
        let still = |opacity| SwapPose {
            offset: [0.; 2],
            opacity,
        };
        match self {
            Self::Fade => [still(left), still(progress)],
            Self::Flip if progress < 0.5 => [still(1.), still(0.)],
            Self::Flip => [still(0.), still(1.)],
            Self::Push(edge) | Self::MoveIn(edge) => {
                let way = edge.across(size);
                let gone = (way * progress).round();
                let leaves = if matches!(self, Self::Push(_)) { -gone } else { 0. };
                [edge.pose(leaves, 2. * left), edge.pose(way - gone, 2. * progress)]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub movement: SwapMove,
    pub duration: f64,
    pub eases_out: bool,
}

impl Transition {
    fn new(movement: SwapMove, duration: f64) -> Self {
        Self {
            movement,
            duration,
            eases_out: true,
        }
    }

    fn text(name: &str, old: &str, new: &str, reduced: bool) -> Option<Self> {
        if name.is_empty() || old == new {
            return None;
        }
        Some(match name {
            "pushNumeric" => {
                let (from, to) = (number(old)?, number(new)?);
                if reduced || from == to {
                    return None;
                }
                let edge = if to > from { Edge::Bottom } else { Edge::Top };
                Self::new(SwapMove::Push(edge), 0.2)
            }
            "stream" if reduced => return None,
            "stream" => Self::new(SwapMove::Fade, 0.14),
            "push" | "pushDown" => Self::new(SwapMove::Push(Edge::Bottom), 0.22),
            "pushUp" => Self::new(SwapMove::Push(Edge::Top), 0.22),
            _ => Self::new(SwapMove::Fade, 0.22),
        })
    }

    fn container(name: &str, animation: f64, mirrored: bool) -> Self {
        let seconds = if animation > 0. { animation } else { 0.18 };
        let side = |left: bool| {
            if left != mirrored {
                Edge::Left
            } else {
                Edge::Right
            }
        };
        match name {
            "pushFromLeft" => Self::new(SwapMove::Push(side(true)), seconds),
            "pushFromRight" => Self::new(SwapMove::Push(side(false)), seconds),
            "moveInFromTop" => Self::new(SwapMove::MoveIn(Edge::Bottom), seconds),
            "flipOrFade" => Self::new(SwapMove::Fade, 0.2),
            _ => Self {
                eases_out: name != "fadeWithDefaultTiming",
                ..Self::new(SwapMove::Fade, seconds)
            },
        }
    }

    fn progress(self, elapsed: f64) -> f64 {
        let curve = if self.eases_out { "easeOut" } else { "linear" };
        Curve::named(curve, self.duration, 0.).progress(elapsed)
    }
}

fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    let digits = || text.chars().filter_map(digit);
    digits().next()?;
    let value = digits().fold(0., |value, digit| value * 10. + f64::from(digit));
    let sign = text
        .chars()
        .find(|&c| !is_format(c))
        .is_some_and(|c| matches!(c, '-' | '\u{2212}'));
    Some(if sign { -value } else { value })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Watched {
    Text { style: Arc<str>, text: Arc<str> },
    Children { style: Arc<str>, animation: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub movement: SwapMove,
    pub progress: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swap {
    pub range: TableRange,
    pub id: u64,
    pub turn: u32,
    pub base: [f64; 2],
    pub shell: Shell,
    pub size: [f64; 2],
    pub motion: Option<Motion>,
    pub snapshot: Option<(Frame, bool)>,
    pub live: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwapPart {
    pub swap: u32,
    pub id: u64,
    pub range: TableRange,
    pub guarded: bool,
    pub place: [f64; 2],
    pub shown: [f64; 2],
    pub fade: Option<loom_motion::element_transition::EnteringOpacity>,
}

pub(crate) struct Track {
    pub(super) drawn: bool,
    shown: Watched,
    children: Vec<InstanceId>,
    turn: u32,
    active: Option<(Transition, f64)>,
    place: (u32, [f64; 2]),
}

impl Track {
    fn update(&mut self, next: &Watched, children: Vec<InstanceId>, mirrored: bool, stage: Stage) {
        if self
            .active
            .is_some_and(|(t, start)| stage.time < start || stage.time >= start + t.duration)
        {
            self.active = None;
        }
        let reduced = stage.reduces_motion;
        let found = match (&self.shown, next) {
            (Watched::Text { text: old, .. }, Watched::Text { style, text }) => {
                if old == text {
                    None
                } else {
                    Transition::text(style, old, text, reduced)
                }
            }
            (Watched::Children { .. }, Watched::Children { style, animation }) => {
                if reduced {
                    self.active = None;
                }
                let leaves = self.children.iter().any(|old| !children.contains(old));
                let interrupts_flip = self.active.is_some_and(|(t, _)| t.movement == SwapMove::Flip);
                if leaves {
                    self.active = None;
                }
                (leaves && !reduced && !style.is_empty()).then(|| {
                    if style.as_ref() == "flip" || (style.as_ref() == "flipOrFade" && !interrupts_flip) {
                        Transition::new(SwapMove::Flip, 0.4)
                    } else {
                        Transition::container(style, *animation, mirrored)
                    }
                })
            }
            _ => {
                self.active = None;
                None
            }
        };
        if let Some(transition) = found {
            self.active = Some((transition, stage.time));
            self.turn = self.turn.wrapping_add(1);
        }
        self.shown = next.clone();
        self.children = children;
    }
}

#[derive(Default)]
pub(crate) struct Swaps {
    pub(super) table: Vec<Swap>,
    pub(super) parts: Vec<SwapPart>,
    tracks: Map<InstanceId, Track>,
}

impl super::Scene {
    pub fn container_transition(&self, id: InstanceId, at: usize) -> Option<(u32, Option<(SwapMove, f64, bool)>)> {
        if !self.native_loops { return None; }
        let track = self.swaps.tracks.get(&id)?;
        if !track.drawn || !matches!(track.shown, Watched::Children { .. }) { return None; }
        let swap = self.swaps.table.iter().find(|s| s.id == id.0 && s.range.start as usize == at)?;
        Some((swap.turn, track.active.map(|(t, _)| (t.movement, t.duration, t.eases_out))))
    }

    pub fn text_transition(&self, id: InstanceId) -> Option<(SwapMove, f64)> {
        let track = self.swaps.tracks.get(&id)?;
        let (transition, _) = track.active?;
        (track.drawn && matches!(track.shown, Watched::Text { .. })).then_some((transition.movement, transition.duration))
    }
}

impl Swaps {
    pub(super) fn cleanup(&self, id: InstanceId) -> Option<f64> {
        let (transition, start) = self.tracks.get(&id)?.active?;
        Some(start + transition.duration)
    }

    pub(super) fn clear(&mut self) {
        self.table.clear();
        self.parts.clear();
    }

    pub(super) fn begin(&mut self) {
        self.tracks.retain(|_, track| std::mem::take(&mut track.drawn));
    }

    pub(super) fn open(
        &mut self,
        page: &PageLayout,
        element: u32,
        stage: Stage,
        start: usize,
        origin: [f64; 2],
        frame: Frame,
    ) -> Option<(usize, bool)> {
        let watched = page.watched.get(&element)?;
        if self.table.len() >= LIMIT || !stage.time.is_finite() {
            return None;
        }
        let id = page.identity(element);
        let mut children = Vec::new();
        if matches!(watched, Watched::Children { .. }) {
            page.swapped_children(element, &mut children);
        }
        let morph = page.text_morph(element);
        if morph.is_some_and(|morph| !morph.streams) {
            return None;
        }
        let track = self.tracks.entry(id).or_insert_with(|| Track {
            drawn: true,
            shown: match (watched, page.text_morphs.leaving(element)) {
                (Watched::Text { style, .. }, Some(text)) => Watched::Text { style: style.clone(), text: text.into() },
                _ => watched.clone(),
            },
            children: children.clone(),
            turn: 0,
            active: None,
            place: (element, origin),
        });
        track.drawn = true;
        track.place = (element, origin);
        if morph.is_some() {
            (track.shown, track.active) = (watched.clone(), None);
        }
        let mirrored = page.layout.tree.n(element).has(bit::RTL);
        track.update(watched, children, mirrored, stage);
        let motion = track.active.map(|(transition, start)| Motion {
            movement: transition.movement,
            progress: transition.progress(stage.time - start),
        });
        let height = match watched {
            Watched::Text { text, .. } if text.is_empty() => 0.,
            _ => frame.height,
        };
        self.table.push(Swap {
            range: TableRange {
                start: start as u32,
                count: 0,
            },
            id: id.0,
            turn: track.turn,
            base: page.layer_base(element, origin),
            shell: Shell { frame, radii: [0.; 4], smooth: false },
            size: [frame.width, height],
            motion,
            snapshot: None,
            live: false,
        });
        Some((self.table.len() - 1, motion.is_some()))
    }

    pub(super) fn keep(&mut self, page: &PageLayout, mut swap: Swap, [dx, dy]: [f64; 2]) {
        if let Some(track) = self.tracks.get_mut(&InstanceId(swap.id)) {
            track.drawn = true;
            let (element, [x, y]) = track.place;
            track.place = (element, [x + dx, y + dy]);
            swap.base = page.layer_base(element, track.place.1);
        }
        self.table.push(swap);
    }

    pub(super) fn close(&mut self, index: usize, end: usize, shell: Shell, snapshot: Option<(Frame, bool)>) {
        if let Some(swap) = self.table.get_mut(index) {
            swap.shell = shell;
            swap.snapshot = snapshot;
            swap.range.count = (end as u32).saturating_sub(swap.range.start);
        }
    }
}

impl PageLayout {
    fn swapped_owner(&self, mut at: u32, container: u32) -> Option<(u32, bool)> {
        let (mut child, mut guarded) = (None, false);
        while at != container {
            if at == NIL {
                return None;
            }
            guarded |= self.effects.get(&at).is_some_and(|fx| fx.guarded);
            if !self.layout.tree.n(at).kind.transparent() {
                child = Some(at);
            }
            at = self.layout.tree.n(at).parent;
        }
        child.map(|child| (child, guarded))
    }

    pub(super) fn swaps_children(&self, container: u32) -> bool {
        matches!(self.watched.get(&container), Some(Watched::Children { .. }))
    }

    pub(super) fn part_swap(&self, container: u32, swap: usize, first: usize, commands: &[super::Command], into: &mut Swaps) {
        if !self.swaps_children(container) {
            return;
        }
        let [x, y] = into.table.get(swap).map_or([0.; 2], |swap| [swap.shell.frame.x - swap.base[0], swap.shell.frame.y - swap.base[1]]);
        let mut last = [None::<(usize, u32)>; 2];
        for (at, command) in commands.iter().enumerate().skip(first) {
            let owner = self.swapped_owner(command.element, container);
            for hidden in [false, true] {
                let Some((child, _)) = owner.filter(|&(_, guarded)| guarded || !hidden) else {
                    last[usize::from(hidden)] = None;
                    continue;
                };
                if let Some((index, _)) = last[usize::from(hidden)].filter(|&(_, known)| known == child) {
                    into.parts[index].range.count += 1;
                    continue;
                }
                if into.parts.len() >= LIMIT {
                    return;
                }
                let layer = self.layer(child, self.layout.tree.n(child).frame);
                let shown = self.movers.shown(child).map_or(layer, |shown| shown.frame);
                last[usize::from(hidden)] = Some((into.parts.len(), child));
                into.parts.push(SwapPart {
                    swap: swap as u32,
                    id: self.identity(child).0,
                    range: TableRange { start: at as u32, count: 1 },
                    guarded: hidden,
                    place: [x + layer.x, y + layer.y],
                    shown: [x + shown.x, y + shown.y],
                    fade: self.entrances.fade_in(child),
                });
            }
        }
    }

    pub(crate) fn watch(&mut self, element: u32, next: Option<Watched>) {
        match next {
            Some(next) => {
                if self.watched.get(&element) != Some(&next) {
                    self.watched.insert(element, next);
                    self.layout.tree.forget_reach(element);
                }
            }
            None if self.watched.is_empty() => {}
            None => {
                self.watched.remove(&element);
            }
        }
    }

    fn swapped_children(&self, element: u32, into: &mut Vec<InstanceId>) {
        let tree = &self.layout.tree;
        for &child in tree.children(element) {
            if tree.is_lazy(child) {
                continue;
            }
            if tree.n(child).kind.transparent() {
                self.swapped_children(child, into);
            } else {
                into.push(self.identity(child));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Watched {
        Watched::Text {
            style: "pushNumeric".into(),
            text: text.into(),
        }
    }

    fn track(shown: Watched) -> Track {
        Track {
            drawn: true,
            shown,
            children: vec![],
            turn: 0,
            active: None,
            place: (0, [0.; 2]),
        }
    }

    #[test]
    fn numbers_push_towards_the_larger_one() {
        let up = Transition::text("pushNumeric", "9", "10", false).unwrap();
        assert_eq!(up.movement, SwapMove::Push(Edge::Bottom));
        let down = Transition::text("pushNumeric", "3", "\u{200e}\u{2212}3", false).unwrap();
        assert_eq!(down.movement, SwapMove::Push(Edge::Top));
        let arabic = Transition::text("pushNumeric", "٩", "١٠ views", false).unwrap();
        assert_eq!(arabic.movement, SwapMove::Push(Edge::Bottom));
        assert_eq!(Transition::text("pushNumeric", "Edit", "3", false), None);
        assert_eq!(Transition::text("pushNumeric", "2", "3", true), None);
        assert_eq!(Transition::text("push", "a", "a", false), None);
        assert_eq!(Transition::text("opacity", "a", "b", true).unwrap().duration, 0.22);
    }

    #[test]
    fn containers_mirror_their_edge_and_keep_their_own_duration() {
        let left = Transition::container("pushFromLeft", 0., false);
        assert_eq!((left.movement, left.duration), (SwapMove::Push(Edge::Left), 0.18));
        let mirrored = Transition::container("pushFromLeft", 0.3, true);
        assert_eq!((mirrored.movement, mirrored.duration), (SwapMove::Push(Edge::Right), 0.3));
        assert!(!Transition::container("fadeWithDefaultTiming", 0., false).eases_out);
    }

    #[test]
    fn poses_move_by_whole_points() {
        let [old, new] = SwapMove::Push(Edge::Bottom).poses(0.25, [40., 21.]);
        assert_eq!((old.offset, old.opacity), ([0., -5.], 1.));
        assert_eq!((new.offset, new.opacity), ([0., 16.], 0.5));
        let [old, new] = SwapMove::MoveIn(Edge::Left).poses(0.75, [40., 21.]);
        assert_eq!((old.offset, old.opacity), ([0., 0.], 0.5));
        assert_eq!((new.offset, new.opacity), ([-10., 0.], 1.));
    }

    #[test]
    fn a_swap_ends_with_its_time_and_starts_again_from_the_next_text() {
        let mut shown = track(text("1"));
        shown.update(&text("2"), vec![], false, Stage::at(0.));
        assert_eq!(shown.turn, 1);
        shown.update(&text("2"), vec![], false, Stage::at(0.19));
        assert!(shown.active.is_some());
        shown.update(&text("2"), vec![], false, Stage::at(0.2));
        assert!(shown.active.is_none());
        shown.update(&text("3"), vec![], false, Stage::at(5.));
        assert!(shown.active.is_some_and(|(_, start)| start == 5.));
        assert_eq!(shown.turn, 2);
    }

    #[test]
    fn only_a_child_that_leaves_swaps_the_children() {
        let children = |ids: &[u64]| ids.iter().map(|&id| InstanceId(id)).collect::<Vec<_>>();
        let style = Watched::Children {
            style: "fade".into(),
            animation: 0.,
        };
        let mut shown = Track {
            children: children(&[1]),
            ..track(style.clone())
        };
        shown.update(&style, children(&[1, 2]), false, Stage::at(0.));
        assert!(shown.active.is_none());
        shown.update(&style, children(&[3]), false, Stage::at(1.));
        assert!(shown.active.is_some());
        let calm = Stage {
            reduces_motion: true,
            ..Stage::at(1.1)
        };
        shown.update(&style, children(&[3]), false, calm);
        assert!(shown.active.is_none());
    }
    #[test]
    fn interrupted_optional_flip_fades_while_a_forced_flip_restarts() {
        for (name, second) in [("flip", SwapMove::Flip), ("flipOrFade", SwapMove::Fade)] {
            let style = Watched::Children {
                style: name.into(),
                animation: 0.,
            };
            let mut swap = Track {
                children: vec![InstanceId(1)],
                ..track(style.clone())
            };
            swap.update(&style, vec![InstanceId(2)], false, Stage::at(0.));
            let (first, _) = swap.active.unwrap();
            assert_eq!((first.movement, first.duration), (SwapMove::Flip, 0.4));
            swap.update(&style, vec![InstanceId(3)], false, Stage::at(0.1));
            assert_eq!(swap.active.unwrap().0.movement, second);
            swap.update(&style, vec![InstanceId(3)], false, Stage::at(0.6));
            assert!(swap.active.is_none());
        }
    }
}
