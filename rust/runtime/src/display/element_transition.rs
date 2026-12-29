mod exit_groups;
pub use exit_groups::{ExitGroups, Exits, ExitPlacementSample, ExitShadowSample, Sample as ExitSample, Source as ExitSource};
pub(crate) use exit_groups::Partings;
use super::{Grid, Stage, keyframes::Channel, motion::FRAME};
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
pub(super) struct Members {
    words: Vec<u64>,
    count: usize,
}

impl Members {
    #[inline]
    fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    fn contains(&self, e: u32) -> bool {
        self.words
            .get(e as usize / 64)
            .is_some_and(|word| word & (1 << (e % 64)) != 0)
    }

    fn insert(&mut self, e: u32) -> bool {
        let is_new = !self.contains(e);
        if is_new {
            let word = e as usize / 64;
            if word >= self.words.len() {
                self.words.resize(word + 1, 0);
            }
            self.words[word] |= 1 << (e % 64);
            self.count += 1;
        }
        is_new
    }

    pub(super) fn insert_way(&mut self, tree: &crate::layout::tree::Tree, mut e: u32) {
        while e != NIL && self.insert(e) {
            e = tree.n(e).parent;
        }
    }

    fn remove(&mut self, e: u32) {
        if self.contains(e) {
            self.words[e as usize / 64] &= !(1 << (e % 64));
            self.count -= 1;
        }
    }

    fn clear(&mut self) {
        self.words.clear();
        self.count = 0;
    }
}

#[derive(PartialEq, Eq)]
struct LoopKey {
    size: u64,
    active: bool,
    sliding: bool,
}

#[derive(Default)]
pub(crate) struct Entrances {
    realized: Members,
    gained: Members,
    pub(super) paths: Members,
    edits: Map<InstanceId, std::ops::Range<usize>>,
    moved: Vec<(InstanceId, u32)>,
    screen: Option<(InstanceId, Size, Grid)>,
    pending: Map<u32, Box<str>>,
    styles: Map<u32, std::sync::Arc<str>>,
    styled: Members,
    pub(crate) time: f64,
    pub(crate) retained: bool,
    pub(crate) hosted: bool,
    pub(crate) update_duration: f64,
    pub(crate) timer_pending: bool,
    running: f64,
    active: Map<u32, Moving>,
    names: Option<Map<u32, Box<str>>>,
    pub(super) slides: Map<u32, super::row_slides::Slide>,
    pub(crate) skips_next: bool,
    cached_loops: std::cell::RefCell<Map<u32, (LoopKey, super::Loop)>>,
}

impl Entrances {
    pub(crate) fn observes(&self) -> bool {
        self.screen.is_some()
    }

    fn has_style(&self, e: u32) -> bool {
        self.styled.contains(e)
    }

    fn remove_style(&mut self, e: u32) {
        if self.has_style(e) {
            self.styled.remove(e);
            self.styles.remove(&e);
        }
    }

    pub(crate) fn style(&mut self, e: u32, text: &str) {
        if text.is_empty() || (!matches!(text, "fade" | "opacity") && sides(text).1.is_none()) {
            self.remove_style(e);
        } else if self.styles.get(&e).is_none_or(|old| old.as_ref() != text) {
            self.styled.insert(e);
            self.styles.insert(e, text.into());
        }
    }

    pub(crate) fn set_names_views(&mut self, names_views: bool) {
        self.names = names_views.then(Map::default);
    }

    #[inline(always)]
    pub(crate) fn names_views(&self) -> bool {
        self.names.is_some()
    }

    pub(crate) fn name(&mut self, e: u32, id: &str) {
        let Some(names) = &mut self.names else { return };
        if id.is_empty() {
            names.remove(&e);
        } else if names.get(&e).is_none_or(|old| old.as_ref() != id) {
            names.insert(e, id.into());
        }
    }

    fn name_of(&self, e: u32) -> &str {
        self.names.as_ref().and_then(|names| names.get(&e)).map_or("", |name| name)
    }

    pub(crate) fn edited(&mut self, list: InstanceId, rows: std::ops::Range<usize>) {
        if !rows.is_empty() {
            self.edits.insert(list, rows);
        }
    }

    pub(crate) fn moved(&mut self, rows: &[(InstanceId, u32)]) {
        if !self.edits.is_empty() {
            self.moved.extend_from_slice(rows);
        }
    }

    pub(crate) fn clear_edits(&mut self) {
        self.edits.clear();
        self.moved.clear();
    }

    fn gained_row(&self, list: InstanceId, index: usize) -> bool {
        self.edits.get(&list).is_some_and(|rows| rows.contains(&index)) && !self.moved.contains(&(list, index as u32))
    }

    pub(crate) fn row(&mut self, element: u32, list: InstanceId, index: usize) {
        if self.gained_row(list, index) {
            self.gained.insert(element);
        } else {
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
        self.realized.remove(e);
        self.gained.remove(e);
        if !self.active.is_empty() {
            self.active.remove(&e);
            self.cached_loops.get_mut().remove(&e);
        }
        if !self.pending.is_empty() {
            self.pending.remove(&e);
        }
        if let Some(names) = &mut self.names {
            names.remove(&e);
        }
        if !self.slides.is_empty() {
            self.slides.remove(&e);
            self.cached_loops.get_mut().remove(&e);
        }
    }

    pub(super) fn land(&mut self, e: u32) {
        self.pending.remove(&e);
        self.active.remove(&e);
        self.cached_loops.get_mut().remove(&e);
    }

    pub(crate) fn arrived(&mut self, e: u32) {
        self.active.remove(&e);
        self.cached_loops.get_mut().remove(&e);
    }

    #[inline(always)]
    pub(crate) fn pose(&self, e: u32) -> Option<Pose> {
        if self.active.is_empty() && self.slides.is_empty() {
            return None;
        }
        self.at(e, self.time)
    }

    #[inline]
    fn at(&self, e: u32, time: f64) -> Option<Pose> {
        let own = if self.active.is_empty() { None } else { self.active.get(&e).map(|moving| moving.pose(time)) };
        if self.slides.is_empty() {
            return own;
        }
        match self.slides.get(&e) {
            Some(slide) => slide.pose(own, time),
            None => own,
        }
    }

    pub(super) fn fade_in(&self, e: u32) -> Option<loom_motion::element_transition::EnteringOpacity> {
        self.active.get(&e)?.fade_in(self.time)
    }

    pub(super) fn interval(&self, e: u32) -> Option<[f64; 2]> {
        if !self.hosted { return None; }
        let slide = self.slides.get(&e);
        let active = self.active.get(&e);
        match (active, slide) {
            (Some(moving), Some(slide)) => {
                let (a, b) = (moving.interval()?, slide.interval()?);
                Some([a[0].min(b[0]), a[1].max(b[1])])
            }
            (Some(moving), None) => moving.interval(),
            (None, Some(slide)) => slide.interval(),
            _ => None,
        }
    }

    pub(super) fn invalidate_loop(&mut self, e: u32) {
        self.cached_loops.get_mut().remove(&e);
    }

    pub(super) fn playback(&self, e: u32, size: f64) -> Option<super::Loop> {
        let span = self.interval(e)?;
        let key = LoopKey {
            size: size.to_bits(),
            active: self.active.contains_key(&e),
            sliding: self.slides.contains_key(&e),
        };
        if let Some((cached_key, cached_loop)) = self.cached_loops.borrow().get(&e)
            && *cached_key == key
        {
            return Some(cached_loop.clone());
        }
        let mut tracks = super::finite::Tracks { rows: Vec::with_capacity(24), end: 0., entrance: true };
        if let Some(moving) = self.active.get(&e)
            && moving.has_constant_offset() && !self.slides.contains_key(&e)
        {
            tracks.pose(span, size, |time| {
                let pose = moving.pose(time);
                [pose.opacity, pose.scale]
            });
        } else {
            tracks.pose(span, size, |time| self.at(e, time).map_or([1., 1., 0., 0.], |pose| {
                [pose.opacity, pose.scale, pose.offset.x, pose.offset.y]
            }));
        }
        let played = tracks.play(super::LoopPart::Turn);
        self.cached_loops.borrow_mut().insert(e, (key, played.clone()));
        Some(played)
    }

    pub(crate) fn projected(&self) -> impl Iterator<Item = (u32, Pose)> + '_ {
        let slides = self.slides.keys().filter(|e| !self.active.contains_key(*e));
        self.active.keys().chain(slides).filter_map(|&e| {
            self.interval(e)?;
            Some((e, self.pose(e)?))
        })
    }

    pub(super) fn cleanup(&self) -> Option<f64> {
        self.active.keys().chain(self.slides.keys()).filter_map(|&e| Some(self.interval(e)?[1])).reduce(f64::min)
    }

    #[inline(always)]
    pub(crate) fn moves(&self) -> bool {
        !self.active.is_empty() || !self.paths.is_empty() || !self.slides.is_empty()
    }

    #[inline(always)]
    pub(crate) fn affects_reach(&self, e: u32) -> bool {
        self.paths.contains(e)
    }
}

impl PageLayout {
    pub fn gained_row(&self, list: InstanceId, index: u32) -> bool {
        self.entrances.gained_row(list, index as usize)
    }

    fn replaces_row_content(&self, e: u32) -> bool {
        let tree = &self.layout.tree;
        let mut row = e;
        loop {
            let parent = tree.n(row).parent;
            if parent == NIL {
                return false;
            }
            if tree.is_lazy(parent) {
                return !self.entrances.gained.contains(row);
            }
            if !tree.n(parent).kind.transparent() {
                return false;
            }
            row = parent;
        }
    }

    pub(super) fn keeps_entrance(&self, e: u32) -> bool {
        self.entrances.styles.get(&e)
            .and_then(|style| sides(style).1)
            .map_or(self.entrances.timer_pending && self.animates, |exit| {
                !Side::read(exit, crate::number::parse_double).immediate
            })
    }

    pub(super) fn returns_while_leaving(&self, e: u32) -> bool {
        self.layout.tree.n(e).kind != Kind::Media
            && (self.entrances.has_style(e) || self.leaves_alone(e))
            && self.movers.channel_track(&self.layout.tree, e, Channel::Opacity).is_some()
    }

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

    pub fn is_in_shown_rows(&self, e: u32, viewport: Size) -> bool {
        let mut rows = Map::default();
        std::iter::successors(Some(e).filter(|&e| e != NIL), |&e| Some(self.layout.tree.n(e).parent).filter(|&e| e != NIL))
            .all(|e| self.shows_row(e, viewport, &mut rows))
    }

    pub fn has_entrances(&self) -> bool { !self.entrances.active.is_empty() || self.matching.moving() || self.row_flights.iter().any(|r|r.moving()) }

    pub(crate) fn needs_entrance_frames(&self) -> bool {
        self.entrances.active.keys().any(|&e| self.entrances.interval(e).is_none())
            || self.matching.needs_frames() || self.row_flights.iter().any(|r| r.moving())
    }

    fn fade_moved_rows(&mut self, time: f64) {
        let (coming, seconds) = self.start_row_moves(time);
        self.row_moves.start_ghosts(time);
        for e in coming {
            let f = self.layout.tree.n(e).frame;
            let context = Context {
                frame: Rect::new(f.x, f.y, f.width, f.height),
                container_width: None,
                mirrored: false,
                own: Some(loom_motion::Curve::named("easeOut", seconds, 0.)),
                animation: 0.,
                update_duration: seconds,
                blur_limit: self.limits.blur,
            };
            self.entrances.active.insert(e, Moving::entering(Side::read("fade", crate::number::parse_double), context, time));
            self.entrances.cached_loops.get_mut().remove(&e);
            self.repaint(e);
        }
    }

    pub(crate) fn begin_entrances(&mut self, stage: Option<Stage>, size: Size, grid: Grid, wake: &mut Option<f64>) {
        let mut duration = std::mem::take(&mut self.entrances.update_duration);
        if std::mem::take(&mut self.entrances.skips_next) {
            self.entrances.pending.clear();
            duration = 0.;
        }
        self.entrances.running = duration;
        self.entrances.clear_edits();
        self.entrances.paths.clear();
        if let Some(stage) = stage
            && self.begin_slides(stage.time)
            && self.entrances.slides.keys().any(|&e| self.entrances.interval(e).is_none())
        {
            *wake = Some(FRAME);
        }
        let root = self.root();
        let screen = stage.filter(|_| root != NIL).map(|_| (self.identity(root), size, grid));
        let former = std::mem::replace(&mut self.entrances.screen, screen);
        let resets = stage.is_none_or(|s| s.rests) || former.map(|(root, ..)| root) != screen.map(|(root, ..)| root);
        if resets || former != screen {
            self.entrances.pending.clear();
            self.entrances.realized.clear();
            self.entrances.gained.clear();
            self.clear_row_moves();
        }
        if resets {
            self.entrances.active.clear();
            self.entrances.cached_loops.get_mut().clear();
            if let Some(stage) = stage {
                self.row_moves.start_ghosts(stage.time);
            }
            return;
        }
        let Some(stage) = stage else { return };
        self.entrances.time = stage.time;
        self.entrances.active.retain(|_, moving| moving.moves(stage.time));
        let (active, slides, cached) = (&self.entrances.active, &self.entrances.slides, self.entrances.cached_loops.get_mut());
        cached.retain(|e, _| active.contains_key(e) || slides.contains_key(e));
        let mut rows = Map::default();
        for (e, text) in std::mem::take(&mut self.entrances.pending) {
            let tree = &self.layout.tree;
            let node = tree.n(e);
            if node.kind.transparent() || text.is_empty() && duration <= 0. || self.replaces_row_content(e) {
                continue;
            }
            let mut id = e;
            let mut view = e;
            let mut shown = true;
            while id != NIL {
                let n = tree.n(id);
                let parent = n.parent;
                if !n.kind.transparent() {
                    view = id;
                }
                if tree.style(id).has(crate::layout::style::flag::HIDDEN)
                    || self.entrances.realized.contains(id)
                    || !self.shows_row(id, size, &mut rows)
                    || parent != NIL && tree.n(parent).kind == Kind::Fits && tree.chosen(parent) != view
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
                self.entrances.cached_loops.get_mut().remove(&e);
                self.repaint(e);
            }
        }
        self.fade_moved_rows(stage.time);
        self.entrances.realized.clear();
        self.entrances.gained.clear();
        for (&e, _) in self.entrances.active.iter().filter(|(_, moving)| moving.travels()) {
            self.entrances.paths.insert_way(&self.layout.tree, e);
        }
        *wake = self.entrances.active.iter().filter(|(e, _)| self.entrances.interval(**e).is_none()).filter_map(|(&e, moving)| {
            if self.is_near_view(e, size) { moving.travels().then_some(FRAME) } else { Some((moving.end() - stage.time).max(FRAME)) }
        }).chain(*wake).reduce(f64::min);
    }
}

#[derive(Clone)]
enum ExitStyle {
    Side(std::sync::Arc<str>, Context),
    Fade(Option<loom_motion::Curve>),
    OnlyMoved,
}

#[derive(Clone)]
pub struct Departure {
    pub element: InstanceId,
    pub owner: InstanceId,
    pub lifts: bool,
    lifts_out: bool,
    motion: Moving,
    settled: bool,
    style: ExitStyle,
    branch: Option<(u32, u64)>,
}

impl Departure {
    fn stays(&self, page: &PageLayout, e: u32) -> bool {
        if !self.settled || self.element != page.identity(e) {
            return false;
        }
        if !page.entrances.active.is_empty() && page.entrances.active.contains_key(&e) {
            return false;
        }
        let tree = &page.layout.tree;
        let node = tree.n(e);
        match &self.style {
            ExitStyle::Fade(own) => {
                let explicit = page.entrances.has_style(e).then(|| page.entrances.styles.get(&e)).flatten();
                if explicit.and_then(|style| sides(style).1).is_some() {
                    return false;
                }
                let explicit_fade = explicit.is_some_and(|s| matches!(s.as_ref(), "fade" | "opacity"));
                let current_own = if explicit_fade {
                    page.effects.get(&e).and_then(|fx| fx.motions.as_ref()).and_then(|m| m.curve)
                } else {
                    None
                };
                if *own != current_own
                    || self.owner != self.element
                    || self.lifts
                    || (current_own.is_none() && page.structural_animation <= 0. && !page.animates)
                {
                    return false;
                }
                let parent = node.parent;
                let current_branch = (current_own.is_some() && parent != NIL && tree.n(parent).kind.transparent())
                    .then(|| (parent, page.identity(parent).0));
                self.branch == current_branch
            }
            ExitStyle::OnlyMoved => page.is_dropped_row(e),
            ExitStyle::Side(text, c) => {
                let f = node.frame;
                if c.blur_limit != page.limits.blur
                    || c.mirrored != node.has(bit::MIRRORED)
                    || c.frame != Rect::new(f.x, f.y, f.width, f.height)
                    || !page.entrances.has_style(e)
                {
                    return false;
                }
                let m = page.effects.get(&e).and_then(|fx| fx.motions.as_ref());
                c.own == m.and_then(|m| m.curve)
                    && c.animation == m.map_or(0., |m| m.duration)
                    && page.entrances.styles.get(&e).is_some_and(|style| sides(style).1 == Some(&**text))
                    && c.container_width == tree.host(e).map(|h| tree.n(h).frame.width)
            }
        }
    }

    fn has_side(&self) -> bool {
        matches!(self.style, ExitStyle::Side(..))
    }

    fn lifts_out(&self) -> bool {
        self.lifts && self.lifts_out
    }

    pub fn during(mut self, page: &PageLayout) -> Self {
        let update = page.entrances.running;
        let left_with_branch = self.branch.is_some_and(|(element, id)| !page.present(element, id));
        if let ExitStyle::Fade(curve) = &mut self.style
            && (curve.is_none() || left_with_branch)
        {
            *curve = (update > 0.).then(|| loom_motion::Curve::named("linear", update, 0.));
        }
        self
    }

    fn fading(mut self, curve: loom_motion::Curve) -> Self {
        (self.style, self.branch) = (ExitStyle::Fade(Some(curve)), None);
        self.lifts = false;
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
            ExitStyle::OnlyMoved => None,
        }
    }
}

impl PageLayout {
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

    fn is_dropped_row(&self, e: u32) -> bool {
        let tree = &self.layout.tree;
        self.watches_leaving(e) || self.fades_moved_rows() && self.entrances.styles.get(&e).is_some_and(|style| sides(style).1 == Some("none"))
            && std::iter::successors(Some(tree.n(e).parent), |&at| Some(tree.n(at).parent))
                .take_while(|&at| at != NIL)
                .find(|&at| !tree.n(at).kind.transparent() || tree.is_lazy(at))
                .is_some_and(|at| tree.is_lazy(at))
    }

    fn move_departure(&self, e: u32) -> Option<Departure> {
        let id = self.identity(e);
        self.is_dropped_row(e).then(|| Departure {
            element: id,
            owner: id,
            motion: self.entrances.active.get(&e).cloned().unwrap_or_default(),
            settled: !self.entrances.active.contains_key(&e),
            style: ExitStyle::OnlyMoved,
            lifts: false,
            lifts_out: false,
            branch: None,
        })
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
        let mut branch = None;
        let (owner, style, lifts, lifts_out) = if let Some((owner, text)) = explicit {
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
            (owner, ExitStyle::Side(text.into(), c), side.lifts, owner == e && side.lifts && side.blur.is_some())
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
            let parent = self.layout.tree.n(root).parent;
            if own.is_some() && parent != NIL && self.layout.tree.n(parent).kind.transparent() {
                branch = Some((parent, self.identity(parent).0));
            }
            if own.is_none() && self.structural_animation <= 0. && !self.animates {
                return None;
            }
            (root, ExitStyle::Fade(own), false, false)
        };
        Some(Departure {
            element: self.identity(e),
            owner: self.identity(owner),
            motion: self.entrances.active.get(&e).cloned().unwrap_or_default(),
            settled: !self.entrances.active.contains_key(&e),
            style,
            lifts,
            lifts_out,
            branch,
        })
    }
}

#[test]
fn entrance_tracks_match_sampling_all_four_channels() {
    use loom_motion::{Curve, Point};

    let mut entrances = Entrances { hosted: true, ..Default::default() };
    let context = Context { frame: Rect::ZERO, container_width: None, mirrored: false, own: None,
        animation: 0.2, update_duration: 0.2, blur_limit: 0. };
    let compare = |entrances: &Entrances| {
        let span = entrances.interval(0).unwrap();
        let mut full = super::finite::Tracks::default();
        full.pose(span, 180., |time| {
            let pose = entrances.at(0, time).unwrap();
            [pose.opacity, pose.scale, pose.offset.x, pose.offset.y]
        });
        let playback = entrances.playback(0, 180.).unwrap();
        assert!(playback.is_entrance());
        assert_eq!(playback.cleanup().unwrap().to_bits(), full.end.to_bits());
        let bits = |rows: Vec<[f64; 7]>| rows.into_iter().map(|row| row.map(f64::to_bits)).collect::<Vec<_>>();
        assert_eq!(bits(playback.rows(super::LoopPart::Turn)), bits(full.rows));
    };
    for (name, x) in [("fade", 0.), ("scale", 7.), ("slide", 0.), ("grow@0.9", f64::NAN), ("grow@0.9", 0.)] {
        let mut moving = Moving::entering(Side::read(name, crate::number::parse_double), context, 2.);
        moving.carry(Point { x, y: 0. }, Point::default(), Point::default(), Point::default());
        entrances.active.insert(0, moving);
        entrances.invalidate_loop(0);
        compare(&entrances);
    }
    entrances.slides.entry(0).or_default().add(super::RowSlide {
        offset: Some([0., 20.]), fades: true, height: None, start: 2.1, curve: Curve::named("linear", 0.3, 0.),
    });
    entrances.invalidate_loop(0);
    compare(&entrances);
    let slide = entrances.slides.remove(&0).unwrap();
    compare(&entrances);
    entrances.slides.insert(0, slide);
    entrances.invalidate_loop(0);
    compare(&entrances);
    entrances.active.remove(&0);
    let remaining = entrances.playback(0, 180.).unwrap();
    entrances.invalidate_loop(0);
    assert_eq!(remaining, entrances.playback(0, 180.).unwrap());
    entrances.hosted = false;
    assert!(entrances.playback(0, 180.).is_none());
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
fn members_answer_like_a_hash_set() {
    let (mut members, mut expected) = (Members::default(), std::collections::HashSet::new());
    let mut seed = 7u32;
    for step in 0..20_000 {
        seed = seed.wrapping_mul(0x915f_77f5).wrapping_add(1);
        let e = (seed >> 16) % if step % 4000 < 2000 { 130 } else { 5000 };
        match seed >> 8 & 7 {
            0..=3 => assert_eq!(members.insert(e), expected.insert(e)),
            4..=6 => {
                members.remove(e);
                expected.remove(&e);
            }
            _ if step % 97 == 0 => {
                members.clear();
                expected.clear();
            }
            _ => {}
        }
        assert_eq!(members.contains(e), expected.contains(&e));
        assert_eq!(members.count, expected.len());
        assert_eq!(members.is_empty(), expected.is_empty());
    }
    assert!((0..6000).all(|e| members.contains(e) == expected.contains(&e)));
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
    assert!(entrances.realized.contains(7));
    assert!(!entrances.realized.contains(8) && !entrances.realized.contains(9));
    assert!(!entrances.gained.contains(7));
    assert!(entrances.gained.contains(8) && entrances.gained.contains(9));
}
