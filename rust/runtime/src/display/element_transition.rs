mod exit_groups;
pub use exit_groups::{ExitGroups, Sample as ExitSample};
use super::{Grid, Stage, motion::FRAME};
use crate::{
    hashing::Map,
    identity::InstanceId,
    layout::{
        box_model::Size,
        page::PageLayout,
        tree::{Kind, NIL, bit},
    },
};
use loom_motion::{
    Rect,
    element_transition::{Context, Moving, Pose, Side, sides},
};

#[derive(Default)]
pub(crate) struct Entrances {
    realized: std::collections::HashSet<u32>,
    paths: std::collections::HashSet<u32>,
    edits: Map<InstanceId, std::ops::Range<usize>>,
    screen: Option<(InstanceId, Size, Grid)>,
    pending: Map<u32, Box<str>>,
    styles: Map<u32, std::sync::Arc<str>>,
    styled: Vec<u64>,
    time: f64,
    pub(crate) update_duration: f64,
    running: f64,
    active: Map<u32, Moving>,
}

impl Entrances {
    pub(crate) fn observes(&self) -> bool {
        self.screen.is_some()
    }

    fn has_style(&self, e: u32) -> bool {
        self.styled.get(e as usize / 64).is_some_and(|word| word & (1 << (e % 64)) != 0)
    }

    fn remove_style(&mut self, e: u32) {
        if self.has_style(e) {
            self.styled[e as usize / 64] &= !(1 << (e % 64));
            self.styles.remove(&e);
        }
    }

    pub(crate) fn style(&mut self, e: u32, text: &str) {
        if text.is_empty() || (!matches!(text, "fade" | "opacity") && sides(text).1.is_none()) {
            self.remove_style(e);
        } else if self.styles.get(&e).is_none_or(|old| old.as_ref() != text) {
            let word = e as usize / 64;
            if word >= self.styled.len() {
                self.styled.resize(word + 1, 0);
            }
            self.styled[word] |= 1 << (e % 64);
            self.styles.insert(e, text.into());
        }
    }

    pub(crate) fn edited(&mut self, list: InstanceId, rows: std::ops::Range<usize>) {
        if !rows.is_empty() {
            self.edits.insert(list, rows);
        }
    }

    pub(crate) fn row(&mut self, element: u32, list: InstanceId, index: usize) {
        if !self.edits.get(&list).is_some_and(|rows| rows.contains(&index)) {
            self.realized.insert(element);
        }
    }

    pub(crate) fn inserted(&mut self, e: u32, text: &str, animated_media: bool) {
        let side = sides(text).0;
        if (animated_media || !side.is_empty()) && side != "none" {
            self.pending.insert(e, side.into());
        }
    }

    pub(crate) fn forget(&mut self, e: u32) {
        self.remove_style(e);
        if !self.realized.is_empty() {
            self.realized.remove(&e);
        }
        if !self.active.is_empty() {
            self.active.remove(&e);
        }
        if !self.pending.is_empty() {
            self.pending.remove(&e);
        }
    }

    pub(crate) fn arrived(&mut self, e: u32) {
        self.active.remove(&e);
    }

    pub(crate) fn pose(&self, e: u32) -> Option<Pose> {
        self.active.get(&e).map(|moving| moving.pose(self.time))
    }

    pub(crate) fn moves(&self) -> bool {
        !self.active.is_empty() || !self.paths.is_empty()
    }

    pub(crate) fn affects_reach(&self, e: u32) -> bool {
        self.paths.contains(&e)
    }
}

impl PageLayout {
    fn entrance_silenced(&self, e: u32) -> bool {
        let mut at = self.layout.tree.n(e).parent;
        while at != NIL {
            if self.entrances.styles.get(&at).is_some_and(|style| style.as_ref() == "none") {
                return true;
            }
            if self.owns_layer(at) {
                return false;
            }
            at = self.layout.tree.n(at).parent;
        }
        false
    }

    pub fn has_entrances(&self) -> bool { !self.entrances.active.is_empty() || self.matching.moving() || self.row_flights.iter().any(|r|r.moving()) }

    pub(crate) fn begin_entrances(&mut self, stage: Option<Stage>, size: Size, grid: Grid, wake: &mut Option<f64>) {
        let duration = std::mem::take(&mut self.entrances.update_duration);
        self.entrances.running = duration;
        self.entrances.edits.clear();
        self.entrances.paths.clear();
        let root = self.root();
        let screen = stage.filter(|_| root != NIL).map(|_| (self.identity(root), size, grid));
        if screen != self.entrances.screen || stage.is_none_or(|s| s.reduces_motion) {
            self.entrances.pending.clear();
            self.entrances.realized.clear();
            self.entrances.active.clear();
            self.entrances.screen = screen;
            return;
        }
        let Some(stage) = stage else { return };
        self.entrances.time = stage.time;
        self.entrances.active.retain(|_, moving| moving.moves(stage.time));
        let mut rows = Map::default();
        for (e, text) in std::mem::take(&mut self.entrances.pending) {
            let tree = &self.layout.tree;
            let node = tree.n(e);
            if node.kind.transparent() || text.is_empty() && duration <= 0. {
                continue;
            }
            let mut id = e;
            let mut shown = true;
            while id != NIL {
                let n = tree.n(id);
                let parent = n.parent;
                if tree.style(id).has(crate::layout::style::flag::HIDDEN)
                    || self.entrances.realized.contains(&id)
                    || !self.shows_row(id, size, &mut rows)
                    || parent != NIL && tree.n(parent).kind == Kind::Fits && tree.chosen(parent) != id
                {
                    shown = false;
                    break;
                }
                id = parent;
            }
            if !shown || text.is_empty() && self.entrance_silenced(e) {
                continue;
            }
            let f = node.frame;
            let motions = self.effects.get(&e).and_then(|effects| effects.motions.as_ref());
            let context = Context {
                frame: Rect::new(f.x, f.y, f.width, f.height),
                container_width: tree.host(e).map(|host| tree.n(host).frame.width),
                mirrored: node.has(bit::MIRRORED),
                own: motions.and_then(|m| m.curve),
                animation: motions.map_or(0., |m| m.duration),
                update_duration: duration,
                blur_limit: self.limits.blur,
            };
            let moving = Moving::entering(Side::read(&text, crate::number::parse_double), context, stage.time);
            if moving.moves(stage.time) {
                self.entrances.active.insert(e, moving);
            }
        }
        self.entrances.realized.clear();
        for (&e, _) in self.entrances.active.iter().filter(|(_, moving)| moving.travels()) {
            let mut at = e;
            while at != NIL && self.entrances.paths.insert(at) {
                at = self.layout.tree.n(at).parent;
            }
        }
        if !self.entrances.active.is_empty() {
            *wake = Some(FRAME);
        }
    }
}

#[derive(Clone)]
enum ExitStyle {
    Side(std::sync::Arc<str>, Context),
    Fade(Option<loom_motion::Curve>),
}

#[derive(Clone)]
pub struct Departure {
    pub element: InstanceId,
    pub owner: InstanceId,
    pub sinks: bool,
    pub lifts: bool,
    motion: Moving,
    settled: bool,
    style: ExitStyle,
}

impl Departure {
    fn stays(&self, page: &PageLayout, e: u32) -> bool {
        let tree = &page.layout.tree;
        let (node, f) = (tree.n(e), tree.n(e).frame);
        let m = page.effects.get(&e).and_then(|fx| fx.motions.as_ref());
        self.settled && !page.entrances.active.contains_key(&e) && self.element == page.identity(e) && match &self.style {
            ExitStyle::Fade(_) => false,
            ExitStyle::Side(text, c) => page.entrances.styles.get(&e).is_some_and(|style| sides(style).1 == Some(&**text))
                && c.own == m.and_then(|m| m.curve)
                && c.animation == m.map_or(0., |m| m.duration)
                && c.blur_limit == page.limits.blur
                && c.frame == Rect::new(f.x, f.y, f.width, f.height)
                && c.mirrored == node.has(bit::MIRRORED)
                && c.container_width == tree.host(e).map(|h| tree.n(h).frame.width),
        }
    }

    pub fn during(mut self, update: f64) -> Self {
        if matches!(self.style, ExitStyle::Fade(None)) && update > 0. {
            self.style = ExitStyle::Fade(Some(loom_motion::Curve::named("linear", update, 0.)));
        }
        self
    }

    pub fn retain<T>(self, visual: T, now: f64) -> Option<loom_motion::retiring::Retired<T>> {
        use loom_motion::retiring::Retired;
        match self.style {
            ExitStyle::Side(text, context) => Retired::departing(
                visual,
                self.motion,
                Side::read(&text, crate::number::parse_double),
                context,
                now,
            ),
            ExitStyle::Fade(curve) => Retired::fading(visual, self.motion, curve?, now),
        }
    }
}

impl PageLayout {
    pub fn update_duration(&self) -> f64 {
        self.entrances.running
    }

    pub fn media_departure(&self, instance: usize) -> Option<(Departure, Option<u64>)> {
        let mut at = self.element(instance)?;
        while at != NIL {
            if self.entrances.has_style(at) || self.leaves_alone(at) {
                let root = self.instance(at)? as usize;
                let departure = self.departure(instance, root, 0.)?;
                let mut parent = self.layout.tree.n(at).parent;
                let owner_parent = loop {
                    if parent == NIL {
                        break None;
                    }
                    if !self.layout.tree.n(parent).kind.transparent() {
                        break Some(self.identity(parent).0);
                    }
                    parent = self.layout.tree.n(parent).parent;
                };
                return Some((departure, owner_parent));
            }
            at = self.layout.tree.n(at).parent;
        }
        self.departure(instance, instance, 0.)
            .map(|departure| (departure, None))
    }

    pub fn departure(&self, instance: usize, removed_root: usize, animation: f64) -> Option<Departure> {
        let (e, root) = (self.element(instance)?, self.element(removed_root)?);
        let mut explicit = None;
        let mut at = e;
        loop {
            if at == NIL {
                return None;
            }
            if explicit.is_none()
                && let Some(style) = self.entrances.styles.get(&at)
                && let Some(text) = sides(style).1
            {
                explicit = Some((at, text));
            }
            if at == root {
                break;
            }
            at = self.layout.tree.n(at).parent;
        }
        let (owner, style, sinks, lifts) = if let Some((owner, text)) = explicit {
            let side = Side::read(text, crate::number::parse_double);
            if side.immediate {
                return None;
            }
            let node = self.layout.tree.n(e);
            let f = node.frame;
            let m = self.effects.get(&owner).and_then(|fx| fx.motions.as_ref());
            let c = Context {
                frame: Rect::new(f.x, f.y, f.width, f.height),
                container_width: self.layout.tree.host(e).map(|h| self.layout.tree.n(h).frame.width),
                mirrored: node.has(bit::MIRRORED),
                own: m.and_then(|m| m.curve),
                animation: m.map_or(0., |m| m.duration),
                update_duration: animation,
                blur_limit: self.limits.blur,
            };
            (owner, ExitStyle::Side(text.into(), c), side.sinks, side.lifts)
        } else {
            let explicit_fade = self
                .entrances
                .styles
                .get(&root)
                .is_some_and(|s| matches!(s.as_ref(), "fade" | "opacity"));
            let own = self
                .effects
                .get(&root)
                .and_then(|fx| fx.motions.as_ref())
                .and_then(|m| m.curve)
                .filter(|_| explicit_fade);
            let curve = own.or_else(|| (animation > 0.).then(|| loom_motion::Curve::named("linear", animation, 0.)));
            if curve.is_none() && !self.animates {
                return None;
            }
            (root, ExitStyle::Fade(curve), false, false)
        };
        Some(Departure {
            element: self.identity(e),
            owner: self.identity(owner),
            motion: self.entrances.active.get(&e).cloned().unwrap_or_default(),
            settled: !self.entrances.active.contains_key(&e),
            style,
            sinks,
            lifts,
        })
    }
}

#[test]
fn exit_style_membership_follows_reused_elements() {
    let mut entrances = Entrances::default();
    for e in [64, 0, 63, 257, 127] {
        entrances.style(e, "fade");
        assert!(entrances.has_style(e));
        entrances.style(e, "opacity");
        assert!(entrances.has_style(e));
    }
    entrances.forget(64);
    entrances.style(0, "");
    entrances.style(257, "none");
    assert!(entrances.has_style(257));
    entrances.style(257, "grow");
    for e in 0..=320 {
        assert_eq!(entrances.has_style(e), matches!(e, 63 | 127));
        assert_eq!(entrances.has_style(e), entrances.styles.contains_key(&e));
    }
}

#[test]
fn a_second_look_at_a_list_keeps_the_rows_it_gained() {
    let mut entrances = Entrances::default();
    let list = InstanceId(4);
    entrances.edited(list, 1..3);
    entrances.edited(list, 2..2);
    entrances.row(7, list, 0);
    entrances.row(8, list, 1);
    entrances.row(9, list, 2);
    assert!(entrances.realized.contains(&7));
    assert!(!entrances.realized.contains(&8) && !entrances.realized.contains(&9));
}
