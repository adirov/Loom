use super::super::{Frame as Recorded, Shape};
use super::{
    Batch, Error, Item,
    exit_groups::{adjust_opacity, copy_shape, fit_sheet},
    layer, soft, stage,
};
use gpui::{Bounds, Pixels, Point, px};
use loom_render::drawing::{Swap, SwapMove, SwapPart, SwapPose};
use loom_render::{geometry::Affine, runtime::PageLayout};
use std::{collections::HashMap, ops::Range, rc::Rc};

const TEXT_TURNS: u32 = 1 << 31;

#[derive(Clone)]
struct Picture {
    record: Rc<Recorded>,
    items: Range<usize>,
    origin: [f64; 2],
    bounds: super::Frame,
    background: bool,
    frozen: Option<(Rc<super::resources::DecodedPicture>, f64)>,
    parts: Option<Rc<[Part]>>,
    live: bool,
    alpha: f64,
    own: Option<f64>,
    #[cfg(feature = "capture")]
    unbound: Rc<[String]>,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    id: u64,
    items: Range<usize>,
    guarded: bool,
    place: [f64; 2],
    shown: [f64; 2],
    fade: Option<loom_render::motion::element_transition::EnteringOpacity>,
}

#[derive(Default)]
pub(super) struct Marks {
    pub depth: usize,
    pub follows_layers: bool,
    pub found: Vec<(usize, usize, bool, usize)>,
    pub cuts: Vec<super::exit_groups::Cut>,
    pub round: Option<(super::BoxShape, super::exit_groups::Closing)>,
    pub fades: Vec<super::exit_groups::Fade>,
    /// What the exits hosted by a view drew into it, with the ids of those exits.
    pub ghosts: Vec<(Range<usize>, Vec<u64>)>,
    pub lifted: Vec<(Range<usize>, u64)>,
}

impl Marks {
    pub(super) fn count(&self) -> [usize; 5] {
        [self.found.len(), self.cuts.len(), self.fades.len(), self.ghosts.len(), self.lifted.len()]
    }

    pub(super) fn truncate(&mut self, [found, cuts, fades, ghosts, lifted]: [usize; 5]) {
        self.found.truncate(found);
        self.cuts.truncate(cuts);
        self.fades.truncate(fades);
        self.ghosts.truncate(ghosts);
        self.lifted.truncate(lifted);
    }

    fn follows(&self, from: [usize; 5]) -> bool {
        self.follows_layers || self.ghosts.len() > from[3] || self.lifted.len() > from[4]
    }

    pub(super) fn drop_layer(&mut self, from: [usize; 5]) {
        if self.follows_layers {
            self.truncate(from);
        }
        self.lifted.truncate(from[4]);
    }

    pub(super) fn close_layer<T>(batch: &mut Batch<'_>, (from, start): ([usize; 5], usize), close: impl FnOnce(&mut Batch<'_>) -> T) -> T {
        let is_marked = batch.marks.follows(from) && batch.marks.count() != from;
        if !is_marked && batch.wholes.last().is_none_or(|whole| whole.items.start < start) {
            return close(batch);
        }
        let look = || stage(|s| {
            let inside = s.frame.items.get(start..).unwrap_or_default();
            let keeps = inside.iter().take_while(|item| matches!(item.shape, Shape::Group(crate::desktop::group::Group::Keep { .. }, _))).count();
            (inside.len(), keeps)
        });
        let (inside, before) = look();
        let closed = close(batch);
        let (left, after) = look();
        let added = after.saturating_sub(before);
        let is_whole = left >= inside + added;
        shift_wholes(batch, start, is_whole.then_some(added));
        if is_marked && is_whole {
            batch.marks.shift(from, added);
        } else if is_marked {
            batch.marks.truncate(from);
        }
        closed
    }

    pub(super) fn close_picture<T>(batch: &mut Batch<'_>, (from, start): ([usize; 5], usize), close: impl FnOnce(&mut Batch<'_>) -> T) -> T {
        let picture = || stage(|s| match s.frame.items.get(start..) {
            Some([Item { shape: Shape::Image(draw), .. }]) => Some(draw.data.id),
            _ => None,
        });
        let before = picture();
        let closed = Self::close_layer(batch, (from, start), close);
        if picture().is_some_and(|drawn| before != Some(drawn)) && batch.marks.follows(from) {
            batch.marks.cuts.truncate(from[1]);
        }
        closed
    }

    pub(super) fn close_group(batch: &mut Batch<'_>, (from, start): ([usize; 5], usize), close: impl FnOnce() -> bool) -> bool {
        let inside = count();
        let closed = close();
        if count() != inside + 1 {
            shift_wholes(batch, start, None);
            batch.marks.drop_layer(from);
        }
        if let Some(region) = batch.marks.cuts.get_mut(from[1]) {
            region.ends(count());
        }
        closed
    }

    pub(super) fn close_shadow(batch: &mut Batch<'_>, (from, start): ([usize; 5], usize), close: impl FnOnce() -> bool) {
        let inside = count();
        close();
        let added = count().checked_sub(inside);
        shift_wholes(batch, start, added);
        if batch.marks.follows(from) {
            batch.marks.shift(from, count() - inside);
        }
    }

    fn shift(&mut self, [found, cuts, fades, ghosts, lifted]: [usize; 5], by: usize) {
        for (span, _) in &mut self.lifted[lifted..] {
            *span = span.start + by..span.end + by;
        }
        for (span, _) in &mut self.ghosts[ghosts..] {
            *span = span.start + by..span.end + by;
        }
        for (.., items) in &mut self.found[found..] {
            *items += by;
        }
        for cut in &mut self.cuts[cuts..] {
            cut.shift(by);
        }
        for fade in &mut self.fades[fades..] {
            fade.shift(by);
        }
    }

    pub(super) fn here(&self) -> ([usize; 5], usize) {
        (self.count(), count())
    }

    pub(super) fn note(&mut self, at: usize) {
        self.found.push((at, self.depth, false, count()));
    }

    pub(super) fn note_end(&mut self, at: usize) {
        self.found.push((at, self.depth, true, count()));
    }

    pub(super) fn spans(&self, from: usize, range: &Range<usize>) -> Vec<(usize, Range<usize>, bool)> {
        let mut spans = Vec::new();
        let found = self.found.get(from..).unwrap_or_default();
        let first = found.partition_point(|mark| mark.0 < range.start);
        let last = found.partition_point(|mark| mark.0 <= range.end);
        for (index, pair) in found[..(last + 1).min(found.len())].windows(2).enumerate().skip(first) {
            let (&(at, depth, is_end, first), &(_, next, _, last)) = (&pair[0], &pair[1]);
            let around = if is_end { next.min(depth - 1) } else { next };
            let opened = || self.found[..from + index].iter().rfind(|mark| mark.1 <= around).map(|mark| mark.0);
            let owner = if around < depth { opened() } else { Some(at) };
            if let Some(owner) = owner.filter(|owner| first < last && range.contains(owner)) {
                spans.push((owner, first..last, is_end && next >= depth));
            }
        }
        spans
    }

    fn parts<'a>(&self, from: usize, start: usize, parts: impl Iterator<Item = &'a SwapPart>) -> Option<Rc<[Part]>> {
        let found = self.found.get(from..)?;
        parts.map(|part| {
            let first = part.range.start as usize;
            let end = first + part.range.count as usize;
            let &(_, depth, _, items) = found.iter().find(|mark| mark.0 == first)?;
            let &(.., last) = found.iter().rev().find(|mark| mark.0 == end && mark.1 == depth)?;
            Some(Part {
                id: part.id,
                items: items.checked_sub(start)?..last.checked_sub(start)?,
                guarded: part.guarded,
                place: part.place,
                shown: part.shown,
                fade: part.fade,
            })
        }).collect()
    }
}

struct Kept {
    turn: u32,
    in_layer: bool,
    local: Option<Box<Picture>>,
    now: Picture,
    old: Option<Picture>,
}

#[derive(Default)]
pub(super) struct Groups {
    kept: HashMap<(u64, bool), Kept>,
}

pub(super) struct Card {
    pub shape: super::BoxShape,
    pub time: Option<f64>,
    pub scale: f64,
    pub alpha: f64,
}

pub(super) struct Drawn {
    id: u64,
    bent: bool,
    direct: bool,
    turn: u32,
    origin: [f64; 2],
    bounds: super::Frame,
    background: bool,
    now: Side,
    old: Option<Picture>,
    parts: Option<Rc<[Part]>>,
    live: bool,
    alpha: f64,
    own: Option<f64>,
    #[cfg(feature = "capture")]
    unbound: Rc<[String]>,
}

enum Side {
    Items(Range<usize>),
    Copied(Rc<Recorded>),
}

fn count() -> usize {
    stage(|s| s.frame.items.len())
}

fn shift_wholes(batch: &mut Batch<'_>, start: usize, added: Option<usize>) {
    let first = batch.wholes.partition_point(|whole| whole.items.start < start);
    let Some(added) = added else {
        batch.wholes.truncate(first);
        return;
    };
    for whole in &mut batch.wholes[first..] {
        whole.items = whole.items.start + added..whole.items.end + added;
    }
}

pub(super) fn rewind(start: usize) {
    stage(|s| cut(s, start));
}

pub(super) fn cut(s: &mut super::Stage, start: usize) {
    s.frame.items.truncate(start);
    s.layers.forget(start);
}

pub(super) fn copied(items: Range<usize>) -> Option<Rc<Recorded>> {
    stage(|s| {
        let mut record = Recorded::default();
        for item in s.frame.items.get(items)? {
            let shape = copy_shape(&item.shape, &s.frame, &mut record, 0, Point::default(), s.scale).ok()?;
            record.items.push(Item {
                clip: item.clip,
                shape,
                curve: item.curve,
            });
        }
        Some(Rc::new(record))
    })
}

pub(super) fn local_fade(swap: &Swap) -> bool {
    matches!(swap.snapshot, Some((_, false)))
        && swap.motion.is_none_or(|m| m.movement == SwapMove::Fade)
}

// A straight stretch can draw locally and retry in window coordinates.
// Keep the local snapshot for a fade, but still place paths as straight paths.
// A blend records the picture in the coordinates of the mixing layer.
pub(super) fn stretched(t: Affine, mixing: bool) -> bool {
    !mixing && t.straight() && !loom_render::turns::even(t)
}

impl Groups {
    pub(super) fn fits(&self, swap: &Swap, bent: bool, bounds: super::Frame) -> bool {
        self.old(swap, bent, bounds).is_some_and(|old| old.bounds == bounds)
    }

    fn old(&self, swap: &Swap, bent: bool, bounds: super::Frame) -> Option<&Picture> {
        self.before(swap.id, swap.turn, bent, local_fade(swap).then_some(bounds))
    }

    fn before(&self, id: u64, turn: u32, bent: bool, bounds: Option<super::Frame>) -> Option<&Picture> {
        let kept = self.kept.get(&(id, bent))?;
        if kept.turn == turn {
            kept.old.as_ref()
        } else if let Some(local) = kept.local.as_deref() && Some(local.bounds) == bounds {
            Some(local)
        } else {
            Some(&kept.now)
        }
    }

    #[cfg(feature = "capture")]
    pub(super) fn departing(&self) -> Option<(&Rc<Recorded>, bool)> {
        let mut old = self.kept.values().filter_map(|item| item.old.as_ref());
        let image = old.next()?;
        old.next().is_none().then_some((&image.record, !image.items.is_empty()))
    }

    fn is_new(&self, swap: &Swap, bent: bool) -> bool {
        self.kept.get(&(swap.id, bent)).is_some_and(|kept| kept.turn != swap.turn)
    }

    pub(super) fn commit(&mut self, frame: Option<Rc<Recorded>>, drawn: Vec<Drawn>) {
        self.kept.clear();
        for swap in drawn {
            let in_layer = matches!(swap.now, Side::Copied(_));
            let now = match swap.now {
                Side::Copied(record) => Picture {
                    items: 0..record.items.len(),
                    record,
                    origin: swap.origin,
                    bounds: swap.bounds,
                    background: swap.background,
                    frozen: None,
                    parts: swap.parts,
                    live: swap.live,
                    alpha: swap.alpha,
                    own: swap.own,
                    #[cfg(feature = "capture")]
                    unbound: swap.unbound,
                },
                Side::Items(items) => {
                    let record = match frame.clone() {
                        Some(record) => record,
                        None if items.is_empty() => Rc::new(Recorded::default()),
                        None => continue,
                    };
                    Picture {
                        record,
                        items,
                        origin: swap.origin,
                        bounds: swap.bounds,
                        background: swap.background,
                        frozen: None,
                        parts: swap.parts,
                        live: swap.live,
                        alpha: swap.alpha,
                        own: swap.own,
                        #[cfg(feature = "capture")]
                        unbound: swap.unbound,
                    }
                }
            };
            let key = (swap.id, swap.bent);
            let local = if swap.direct {
                self.kept.remove(&key)
                    .filter(|first| first.turn == swap.turn && (first.in_layer || first.local.is_some()))
                    .map(|first| first.local.unwrap_or_else(|| Box::new(first.now)))
            } else {
                None
            };
            self.kept.insert(
                key,
                Kept {
                    turn: swap.turn,
                    in_layer,
                    local,
                    now,
                    old: swap.old,
                },
            );
        }
    }

    pub(super) fn texts(&self) -> impl Iterator<Item = u32> {
        self.kept
            .values()
            .flat_map(|kept| [Some(&kept.now), kept.old.as_ref(), kept.local.as_deref()])
            .flatten()
            .filter_map(|picture| picture.record.items.get(picture.items.clone()))
            .flatten()
            .filter_map(|item| super::text_handle(&item.shape))
    }
}

fn card_frames(batch: &Batch<'_>, from: usize, start: usize, card: &Card) -> HashMap<usize, Bounds<Pixels>> {
    use loom_render::{clip::RoundedRect, geometry::Edges};
    let scale = stage(|s| f64::from(s.scale));
    let clip = RoundedRect::pixels(card.shape, scale);
    let mut frames = HashMap::new();
    stage(|s| {
        for whole in batch.wholes.get(from..).unwrap_or_default() {
            if whole.depth != 1 || whole.round != Some(clip) || whole.items.len() != 1
                || whole.items.start < start || whole.quad.border != 0. {
                continue;
            }
            let frame = whole.quad.shape.frame;
            let area = Edges::frame(frame).device(scale, true);
            if clip.rect.intersect(area) != area || clip.reaches(area) {
                continue;
            }
            let Some(items) = s.frame.items.get(whole.items.clone()) else { continue };
            if super::exit_groups::look(items) == Some(whole.look) {
                let [x, y, w, h] = super::placement(frame);
                frames.insert(whole.items.start - start, super::rect(x, y, w, h));
            }
        }
    });
    frames
}

impl Picture {
    fn redrawn(&self, now: &Rc<Recorded>, frames: &HashMap<usize, Bounds<Pixels>>, parts: &[Part], time: Option<f64>, origin: [f64; 2], alpha: f64, turn: impl Fn([f64; 2]) -> [f64; 2]) -> Result<Self, Error> {
        let old = self.parts.as_deref().ok_or(Error::Effect)?;
        let scale = stage(|s| s.scale);
        let strength = alpha.max(self.alpha);
        let share = if alpha > 0. { strength / alpha } else { 1. };
        let mut record = Recorded::default();
        let mut add = |from: &Recorded, items: Range<usize>, base: usize, hidden: &[Part], by: [f64; 2], share: f64| {
            let by = Point { x: px(by[0] as f32), y: px(by[1] as f32) };
            let mut skipped = Vec::new();
            for at in items {
                if hidden.iter().any(|part| part.guarded && part.items.contains(&at)) {
                    skipped.push(at);
                    continue;
                }
                let item = from.items.get(base + at).ok_or(Error::Index)?;
                let mut shape = copy_shape(&item.shape, from, &mut record, 0, by, scale)?;
                if std::ptr::eq(from, now.as_ref())
                    && let Shape::Quad(bounds, ..) = &mut shape
                    && let Some(original) = frames.get(&at)
                {
                    *bounds = *original + by;
                }
                if share != 1. {
                    adjust_opacity(&mut shape, &mut record.stops, share);
                }
                fit_sheet(&mut shape, at, &skipped);
                record.items.push(Item { clip: item.clip + by, shape, curve: item.curve });
            }
            Ok::<_, Error>(())
        };
        let end = self.items.len();
        let first = old.iter().map(|part| part.items.start).min().unwrap_or(end);
        let last = old.iter().map(|part| part.items.end).max().unwrap_or(end);
        let moved = [0, 1].map(|axis| origin[axis] - self.origin[axis]);
        add(&self.record, 0..first, self.items.start, &[], moved, strength / self.alpha)?;
        let mut drawn = Vec::new();
        for part in old.iter().filter(|part| !part.guarded) {
            let shift = |shown: [f64; 2]| turn([part.place[0] - shown[0], part.place[1] - shown[1]]);
            let mut live = parts.iter().filter(|next| next.id == part.id && !next.guarded).peekable();
            if live.peek().is_none() {
                let by = shift(part.shown);
                let fade = part.fade.zip(time).map_or(1., |(fade, time)| fade.factor(time));
                add(&self.record, part.items.clone(), self.items.start, old, [moved[0] + by[0], moved[1] + by[1]], strength / self.alpha * fade)?;
            } else if !drawn.contains(&part.id) {
                drawn.push(part.id);
                for next in live {
                    add(now, next.items.clone(), 0, parts, shift(next.shown), share)?;
                }
            }
        }
        add(&self.record, last..end, self.items.start, &[], moved, strength / self.alpha)?;
        Ok(Self {
            items: 0..record.items.len(),
            record: Rc::new(record),
            origin,
            bounds: self.bounds,
            background: self.background,
            frozen: None,
            parts: None,
            live: false,
            alpha: strength,
            own: None,
            #[cfg(feature = "capture")]
            unbound: Rc::new([]),
        })
    }

    fn strengthens(&self) -> bool {
        let items = self.record.items.get(self.items.clone()).unwrap_or_default();
        items.iter().all(|item| matches!(item.shape, Shape::Quad(..) | Shape::Path(..) | Shape::Shadow(..) | Shape::Text(..) | Shape::Image(..)))
    }

    fn freeze(&mut self, batch: &mut Batch<'_>) -> Result<(), Error> {
        if self.frozen.is_some() {
            return Ok(());
        }
        let bounds = self.bounds;
        if bounds.width <= 0. || bounds.height <= 0. {
            return Ok(());
        }
        let mut children = self.clone();
        if self.background {
            if self.items.len() <= 1
                || !self
                    .record
                    .items
                    .get(self.items.start)
                    .is_some_and(|item| matches!(item.shape, Shape::Quad(..)))
            {
                return Ok(());
            }
            children.items.start += 1;
        }
        if children
            .record
            .items
            .get(children.items.clone())
            .is_some_and(|items| items.iter().any(|item| has_glass(&item.shape)))
        {
            return Ok(());
        }
        let image = super::resources::DecodedPicture::create();
        let id = image.handle()?;
        soft::loom_snapshot_begin();
        let strength = if children.strengthens() { 1. } else { self.alpha };
        let captured = children.replay(batch, self.origin, [-bounds.x, -bounds.y], strength);
        let done = soft::loom_snapshot_children(id, bounds.width as f32, bounds.height as f32);
        captured?;
        if done {
            self.frozen = Some((Rc::new(image), strength));
        }
        Ok(())
    }

    fn paint(
        &self,
        batch: &mut Batch<'_>,
        origin: [f64; 2],
        shift: [f64; 2],
        alpha: f64,
    ) -> Result<(), Error> {
        let Some((image, strength)) = self
            .frozen
            .as_ref()
            .filter(|_| self.bounds.width > 0. && self.bounds.height > 0.)
        else {
            return self.replay(batch, origin, shift, alpha);
        };
        if self.background {
            let mut background = self.clone();
            background.items.end = self.items.start + 1;
            background.replay(batch, origin, shift, alpha)?;
        }
        super::media::loom_snapshot_paint(
            image.handle()?,
            (origin[0] - self.origin[0] + self.bounds.x + shift[0]) as f32,
            (origin[1] - self.origin[1] + self.bounds.y + shift[1]) as f32,
            self.bounds.width as f32,
            self.bounds.height as f32,
            (alpha / strength).min(1.) as f32,
        );
        Ok(())
    }

    fn show(&self, batch: &mut Batch<'_>, origin: [f64; 2], shift: [f64; 2], alpha: f64) -> Result<(), Error> {
        let Some(own) = self.own else { return self.paint(batch, origin, shift, alpha) };
        let pose = SwapPose { offset: shift, opacity: alpha * own };
        faded(batch, pose, |batch, shift, alpha| self.paint(batch, origin, shift, alpha))
    }

    fn replay(
        &self,
        batch: &mut Batch<'_>,
        origin: [f64; 2],
        shift: [f64; 2],
        alpha: f64,
    ) -> Result<(), Error> {
        let items = self.record.items.get(self.items.clone()).ok_or(Error::Index)?;
        let share = alpha / self.alpha;
        batch.spend(items.len())?;
        let by = [0, 1].map(|axis| (origin[axis] - self.origin[axis] + shift[axis]) as f32);
        let by = Point {
            x: px(by[0]),
            y: px(by[1]),
        };
        let start = count();
        let whole = stage(|s| {
            let Some(outer) = s.visible_clip(None) else {
                return true;
            };
            let mut skipped = Vec::new();
            for (at, item) in items.iter().enumerate() {
                let clip = (item.clip + by).intersect(&outer);
                if clip.is_empty() {
                    skipped.push(at);
                    continue;
                }
                let shape = match &item.shape {
                    Shape::Path(path, fill) if !batch.turned_swap => s.placed_path(path, fill, by, &self.record.stops),
                    shape => copy_shape(shape, &self.record, &mut s.frame, 0, by, s.scale).ok(),
                };
                let Some(mut shape) = shape else { return false };
                if share != 1. && !adjust_opacity(&mut shape, &mut s.frame.stops, share) && share < 1. {
                    return false;
                }
                fit_sheet(&mut shape, at, &skipped);
                s.frame.items.push(Item { clip, shape, curve: item.curve });
            }
            true
        });
        if whole {
            return Ok(());
        }
        rewind(start);
        if by == Point::default() && share >= 1. || !soft::loom_turn_begin() {
            return Err(Error::Effect);
        }
        self.replay(batch, self.origin, [0.; 2], self.alpha)?;
        soft::loom_turn_end(1., 0., 0., 1., by.x.into(), by.y.into(), share.min(1.) as f32)
            .then_some(())
            .ok_or(Error::Effect)
    }
}

pub(super) fn crossed<'a>(
    batch: &mut Batch<'a>,
    progress: f32,
    mut draw: impl FnMut(&mut Batch<'a>, bool) -> Result<(), Error>,
) -> Result<bool, Error> {
    let (start, marks) = (count(), batch.marks.count());
    if !layer::loom_fade_begin() {
        return Ok(false);
    }
    draw(batch, true)?;
    if layer::loom_fade_begin() {
        draw(batch, false)?;
        if layer::loom_cross_end(progress) {
            return Ok(true);
        }
    } else {
        layer::loom_fade_end(0.);
    }
    rewind(start);
    batch.marks.truncate(marks);
    Ok(false)
}

pub(super) fn dissolved<'a>(
    batch: &mut Batch<'a>,
    progress: f32,
    opacity: f64,
    mut draw: impl FnMut(&mut Batch<'a>, bool, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    if progress == 0. || progress == 1. {
        return draw(batch, progress == 0., opacity);
    }
    if crossed(batch, progress, |batch, leaving| draw(batch, leaving, opacity))? {
        return Ok(());
    }
    for (leaving, pose) in [true, false].into_iter().zip(SwapMove::Fade.poses(f64::from(progress), [0.; 2])) {
        let pose = SwapPose { opacity: pose.opacity * opacity, ..pose };
        faded(batch, pose, |batch, _, alpha| draw(batch, leaving, alpha))?;
    }
    Ok(())
}

pub(super) struct ShownText<'a> {
    pub layout: &'a PageLayout,
    pub element: u32,
    pub t: Affine,
    pub alpha: f64,
    pub own: f64,
}

pub(super) struct FormerText(Picture);

impl ShownText<'_> {
    fn turn(&self) -> u32 {
        TEXT_TURNS | self.layout.text_morph(self.element).map_or(0, |morph| morph.turn)
    }

    fn origin(&self) -> [f64; 2] {
        let [x, y] = self.layout.content_base(self.element);
        self.t.apply(x, y).into()
    }

    pub(super) fn former(&self, batch: &Batch<'_>) -> Option<FormerText> {
        let id = self.layout.identity(self.element).0;
        batch.former?.before(id, self.turn(), batch.bending.is_some(), None).cloned().map(FormerText)
    }

    pub(super) fn keep<'a>(
        &self,
        batch: &mut Batch<'a>,
        start: usize,
        draw: impl FnMut(&mut Batch<'a>, f64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let items = start.min(count())..count();
        let alpha = self.alpha * self.own;
        let is_single = || stage(|s| matches!(&s.frame.items[items.clone()], [] | [Item { shape: Shape::Text(..), .. }]));
        if alpha > 0. && alpha < 1. && !is_single() {
            let whole = self.whole(batch, draw)?;
            self.push(batch, whole, None, 1.);
        } else if stage(|s| s.is_layered()) {
            self.push(batch, copied(items).map(Side::Copied), None, alpha);
        } else {
            self.push(batch, Some(Side::Items(items)), None, alpha);
        }
        Ok(())
    }

    fn whole<'a>(
        &self,
        batch: &mut Batch<'a>,
        mut draw: impl FnMut(&mut Batch<'a>, f64) -> Result<(), Error>,
    ) -> Result<Option<Side>, Error> {
        let alpha = self.alpha * self.own;
        let (start, marks) = (count(), batch.marks.count());
        draw(batch, if alpha > 0. { 1. / alpha } else { 1. })?;
        let whole = copied(start.min(count())..count()).map(Side::Copied);
        rewind(start);
        batch.marks.truncate(marks);
        Ok(whole)
    }

    fn push(&self, batch: &mut Batch<'_>, now: Option<Side>, old: Option<Picture>, alpha: f64) {
        let Some(now) = now else { return };
        batch.swapped.push(Drawn {
            id: self.layout.identity(self.element).0,
            bent: batch.bending.is_some(),
            direct: false,
            turn: self.turn(),
            origin: self.origin(),
            bounds: super::Frame::default(),
            background: false,
            now,
            old,
            parts: None,
            live: false,
            alpha: if alpha > 0. { alpha } else { 1. },
            own: Some(self.own),
            #[cfg(feature = "capture")]
            unbound: Rc::new([]),
        });
    }

    pub(super) fn dissolve<'a>(
        &self,
        batch: &mut Batch<'a>,
        FormerText(old): FormerText,
        progress: f32,
        mut draw: impl FnMut(&mut Batch<'a>, f64) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let (start, marks, origin) = (count(), batch.marks.count(), self.origin());
        let whole = self.whole(batch, &mut draw)?;
        let shown = dissolved(batch, progress, 1., |batch, leaving, strength| {
            if !leaving {
                return draw(batch, strength);
            }
            old.show(batch, origin, [0.; 2], self.alpha * strength)
        });
        if shown.is_err() {
            rewind(start);
            batch.marks.truncate(marks);
            draw(batch, 1.)?;
        }
        self.push(batch, whole, shown.is_ok().then_some(old), 1.);
        Ok(())
    }
}

pub(super) fn faded<'a>(
    batch: &mut Batch<'a>,
    pose: SwapPose,
    mut draw: impl FnMut(&mut Batch<'a>, [f64; 2], f64) -> Result<(), Error>,
) -> Result<(), Error> {
    if pose.opacity <= 0. {
        return Ok(());
    }
    if pose.opacity < 1. && layer::loom_fade_begin() {
        let (start, marks) = (count(), batch.marks.count());
        draw(batch, pose.offset, 1.)?;
        if layer::loom_fade_end(pose.opacity as f32) {
            return Ok(());
        }
        rewind(start);
        batch.marks.truncate(marks);
    }
    draw(batch, pose.offset, pose.opacity)
}

pub(super) fn draw<'a>(
    batch: &mut Batch<'_>,
    swap: &Swap,
    pieces: impl Iterator<Item = &'a SwapPart> + Clone,
    origin: [f64; 2],
    bounds: super::Frame,
    alpha: f64,
    turn: impl Fn([f64; 2]) -> [f64; 2],
    card: Option<Card>,
    mut body: impl FnMut(&mut Batch<'_>, [f64; 2], f64, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let retry = batch.turned_swap || batch.stretched_swap;
    if retry
        && local_fade(swap) && swap.motion.is_some_and(|m| m.progress <= 0.)
        && let Some(held) = batch.former.and_then(|groups| groups.kept.get(&(swap.id, batch.bending.is_some())))
        && (held.local.is_some() || held.in_layer)
        && let Some(local) = batch.swapped.iter().rev().find(|side| {
            side.id == swap.id && side.turn == swap.turn && side.bent == batch.bending.is_some()
        })
        && let Some(mut frozen) = local.old.clone().filter(|side| side.frozen.is_some() && side.bounds == local.bounds)
    {
        frozen.bounds = bounds;
        frozen.origin = origin;
        return frozen.show(batch, origin, [0.; 2], alpha);
    }
    let old = swap
        .motion
        .and_then(|_| batch.former.and_then(|groups| groups.old(swap, batch.bending.is_some(), bounds)).cloned());
    let start = count();
    let marked = batch.marks.found.len();
    let keep = |now: Side,
                old: Option<Picture>,
                parts: Option<Rc<[Part]>>,
                #[cfg(feature = "capture")] unbound: Rc<[String]>,
                batch: &mut Batch<'_>| {
        batch.swapped.push(Drawn {
            id: swap.id,
            bent: batch.bending.is_some(),
            direct: retry && swap.motion.is_none() && local_fade(swap),
            turn: swap.turn,
            origin,
            bounds,
            background: swap.snapshot.is_some_and(|(_, background)| background),
            now,
            old,
            parts,
            live: swap.live,
            alpha: if alpha > 0. { alpha } else { 1. },
            own: None,
            #[cfg(feature = "capture")]
            unbound,
        })
    };
    let mut run_body = |batch: &mut Batch<'_>| {
        #[cfg(feature = "capture")]
        let media_start = batch.swap_media.len();
        #[cfg(feature = "capture")]
        {
            batch.swap_depth += 1;
        }
        let outcome = body(batch, [0.; 2], 1., 1.);
        #[cfg(feature = "capture")]
        {
            batch.swap_depth -= 1;
        }
        outcome?;
        #[cfg(feature = "capture")]
        let unbound: Rc<[String]> = {
            let list: Rc<[String]> = batch.swap_media[media_start..].into();
            if batch.swap_depth == 0 {
                batch.swap_media.truncate(media_start);
            }
            list
        };
        #[cfg(not(feature = "capture"))]
        let unbound = ();
        Ok::<_, Error>(unbound)
    };
    let (Some(motion), Some(mut old)) = (swap.motion, old) else {
        let _unbound = run_body(batch)?;
        let items = start.min(count())..count();
        let parts = batch.marks.parts(marked, start, pieces);
        if !stage(|s| s.is_layered()) {
            keep(
                Side::Items(items),
                None,
                parts,
                #[cfg(feature = "capture")]
                _unbound,
                batch,
            );
        } else if let Some(now) = copied(items) {
            keep(
                Side::Copied(now),
                None,
                parts,
                #[cfg(feature = "capture")]
                _unbound,
                batch,
            );
        }
        return Ok(());
    };
    let inner = batch.swapped.len();
    let is_new = batch.former.is_some_and(|groups| groups.is_new(swap, batch.bending.is_some()));
    let capture = card.as_ref().filter(|_| is_new && old.live && swap.snapshot.is_some());
    let held = batch.wholes.len();
    let keeping = batch.keeps_wholes;
    batch.keeps_wholes |= capture.is_some();
    let outcome = run_body(batch);
    batch.keeps_wholes = keeping;
    let frames = capture.map(|card| card_frames(batch, held, start, card)).unwrap_or_default();
    batch.wholes.truncate(held);
    let _unbound = outcome?;
    let Some(now) = copied(start.min(count())..count()) else {
        return Ok(());
    };
    let parts = batch.marks.parts(marked, start, pieces);
    let settled = batch.marks.count();
    #[cfg(feature = "capture")]
    if is_new && swap.snapshot.is_some() && !old.unbound.is_empty() {
        batch.swapped_media.extend(old.unbound.iter().cloned());
    }
    let progress = motion.progress;
    let result = (|| {
        rewind(start);
        let time = card.as_ref().and_then(|card| card.time);
        let fading = time.is_some() && old.parts.as_ref().is_some_and(|parts| parts.iter().any(|p| p.fade.is_some()));
        if is_new && (old.live || fading) && let Some(parts) = &parts && let Ok(live) = old.redrawn(&now, &frames, parts, time, origin, alpha, &turn) {
            old = live;
        }
        if (card.is_none() || progress <= 0.) && swap.snapshot.is_some() {
            old.freeze(batch)?;
        }
        if progress <= 0. {
            return old.show(batch, origin, [0.; 2], alpha);
        }
        if let Some(card) = card {
            let frame = card.shape.frame;
            let shift = [-frame.x, -frame.y];
            let snapshot = if progress < 0.5 {
                let picture = super::resources::DecodedPicture::create();
                let id = picture.handle()?;
                soft::loom_snapshot_begin();
                let captured = old.replay(batch, origin, shift, alpha);
                let done =
                    soft::loom_snapshot_children(id, frame.width as f32, frame.height as f32);
                captured?;
                if !done {
                    return Err(Error::Effect);
                }
                Some(picture)
            } else {
                None
            };
            return flip(batch, card, progress, |batch, size| {
                if let Some(image) = &snapshot {
                    super::media::loom_snapshot_paint(
                        image.handle()?,
                        0.,
                        0.,
                        (size * frame.width) as f32,
                        (size * frame.height) as f32,
                        1.,
                    );
                    Ok(())
                } else {
                    body(batch, shift, 1., size)
                }
            });
        }
        let poses = motion.movement.poses(progress, swap.size);
        if motion.movement == SwapMove::Fade
            && crossed(batch, progress as f32, |batch, leaving| {
                if leaving {
                    old.show(batch, origin, [0.; 2], alpha)
                } else {
                    body(batch, [0.; 2], 1., 1.)
                }
            })?
        {
            return Ok(());
        }
        let new_first = matches!(motion.movement, SwapMove::Push(_));
        for side in if new_first { [1, 0] } else { [0, 1] } {
            faded(batch, poses[side], |batch, offset, by| {
                if side == 1 {
                    body(batch, offset, by, 1.)
                } else {
                    old.show(batch, origin, turn(offset), alpha * by)
                }
            })?;
        }
        Ok(())
    })();
    if result.is_err() {
        rewind(start);
        body(batch, [0.; 2], 1., 1.)?;
    }
    batch.swapped.truncate(inner);
    batch.marks.truncate(settled);
    keep(
        Side::Copied(now),
        result.is_ok().then_some(old),
        parts,
        #[cfg(feature = "capture")]
        _unbound,
        batch,
    );
    Ok(())
}

fn has_glass(shape: &Shape) -> bool {
    match shape {
        Shape::Glass(_) => true,
        Shape::Masked(inner, _) => has_glass(inner),
        _ => false,
    }
}

fn flip(
    batch: &mut Batch<'_>,
    Card { shape, scale: zoom, alpha, .. }: Card,
    progress: f64,
    face: impl FnOnce(&mut Batch<'_>, f64) -> Result<(), Error>,
) -> Result<(), Error> {
    let bounds = shape.frame;
    let x = bounds.x + bounds.width * 0.5;
    let y = bounds.y + bounds.height * 0.5;
    let wave = (progress * std::f64::consts::PI).sin();
    let angle = (progress - if progress < 0.5 { 0. } else { 1. }) * std::f64::consts::PI;
    let scale = 1. - wave * 0.1;
    let width = angle.cos() * scale;
    let p = angle.sin() / (650. * zoom);
    let hw = bounds.width * 0.5;
    let hh = bounds.height * 0.5;
    let r = 1. - p * hw;
    let near = (1. - p.abs() * hw).max(1e-6);
    let stretch = (width.hypot(hh * scale * p) / near).max(scale) / near;
    let device = stage(|s| f64::from(s.scale));
    let max_size = (8e6 / (bounds.width * bounds.height))
        .sqrt()
        .min(4000. / bounds.width.max(bounds.height))
        / device;
    let size = (((stretch * zoom * 4.).ceil() / 4.).max(0.25) / zoom).min(max_size);
    if !size.is_finite() || size <= 0. || !soft::loom_turn_begin() {
        return Err(Error::Effect);
    }
    let mut local = shape;
    local.frame = super::Frame {
        x: 0.,
        y: 0.,
        width: size * bounds.width,
        height: size * bounds.height,
    };
    local.radii = shape.radii.map(|v| v * size as f32);
    let viewport = batch.viewport;
    let flat = Affine {
        a: width / size,
        d: scale / size,
        tx: x - hw * width,
        ty: y - hh * scale,
        ..Affine::IDENTITY
    };
    batch.viewport = viewport.zip(flat.inverse()).map(|(t, back)| t.then(back));
    let shown = face(batch, size);
    batch.viewport = viewport;
    let drawn = shown.and_then(|()| {
        let color = 0x003a8000 | (wave * 0.55 * 255.).round() as u32;
        stage(|s| {
            batch.quad(
                s,
                super::Quad {
                    shape: local,
                    color,
                    ..Default::default()
                },
                alpha,
            )
        })
    });
    soft::loom_turn_depth((p / size) as f32, 0., r as f32);
    let done = soft::loom_turn_end(
        ((width + x * p) / size) as f32,
        (y * p / size) as f32,
        0.,
        (scale / size) as f32,
        (x * r - hw * width) as f32,
        (y * r - hh * scale) as f32,
        if drawn.is_ok() { 1. } else { f32::NAN },
    );
    drawn?;
    done.then_some(()).ok_or(Error::Effect)
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use super::super::super::Fill;
    use loom_render::drawing::Shell;
    use gpui::{point, size};

    #[test]
    fn a_live_old_side_shows_kept_children_as_they_are_now_without_protected_ones() {
        let area = |x: f32| Bounds { origin: point(px(x), px(0.)), size: size(px(4.), px(4.)) };
        let record = |places: &[f32]| {
            let mut frame = Recorded::default();
            frame.items.extend(places.iter().map(|&x| Item {
                clip: area(x),
                shape: Shape::Quad(area(x), Default::default(), Fill::Solid(gpui::black()), Default::default(), gpui::black()),
                curve: Default::default(),
            }));
            Rc::new(frame)
        };
        let part = |id, items, guarded, place: f64, shown: f64| Part { id, items, guarded, place: [place, 0.], shown: [shown, 0.], fade: None };
        let old = Picture {
            record: record(&[900., 10., 20., 30.]),
            items: 1..4,
            origin: [5., 0.],
            bounds: Default::default(),
            background: false,
            frozen: None,
            parts: Some(Rc::new([part(1, 0..1, false, 10., 10.), part(2, 1..3, false, 20., 23.), part(2, 2..3, true, 20., 23.)])),
            live: true,
            alpha: 1.,
            own: None,
            unbound: Rc::new([]),
        };
        let now = record(&[50., 60.]);
        let parts = [part(1, 0..1, false, 11., 9.), part(3, 1..2, false, 60., 60.)];
        let live = old.redrawn(&now, &HashMap::new(), &parts, None, [105., 0.], 1., |by| by).unwrap();
        let shown: Vec<f32> = live.record.items.iter().map(|item| {
            let Shape::Quad(bounds, ..) = item.shape else { panic!() };
            assert_eq!(bounds, item.clip);
            f32::from(bounds.origin.x)
        }).collect();
        assert_eq!(shown, [51., 117.]);
        assert_eq!((live.items, live.origin, live.live), (0..2, [105., 0.], false));
        assert!(Picture { parts: None, ..old }.redrawn(&now, &HashMap::new(), &parts, None, [105., 0.], 1., |by| by).is_err());
    }

    #[test]
    fn an_empty_swap_reports_its_old_unbound_media_once_on_swap_start() {
        let mut groups = Groups::default();
        let bounds = super::super::Frame { x: 0., y: 0., width: 40., height: 40. };
        let base_swap = Swap {
            range: Default::default(),
            id: 7,
            turn: 1,
            base: [0., 0.],
            shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
            size: [40., 40.],
            motion: None,
            snapshot: Some((bounds, false)),
            live: false,
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(40.)) }, 1.);
        super::super::super::stage(|s| {
            s.frame.items.push(Item {
                clip: Bounds { origin: point(px(0.), px(0.)), size: size(px(4.), px(4.)) },
                shape: Shape::Quad(
                    Bounds { origin: point(px(0.), px(0.)), size: size(px(4.), px(4.)) },
                    Default::default(),
                    Fill::Solid(gpui::black()),
                    Default::default(),
                    gpui::black(),
                ),
                curve: Default::default(),
            });
        });
        let mut batch = Batch::new(Default::default(), false);
        batch.former = Some(&groups);
        draw(&mut batch, &base_swap, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |batch, _, _, _| {
            batch.swap_media.push("participantPhoto:-1".into());
            Ok(())
        }).unwrap();
        assert!(batch.swapped_media.is_empty());
        let first = super::super::super::end();
        groups.commit(first.frame.clone(), batch.swapped);

        let running = Swap {
            turn: 2,
            motion: Some(loom_render::drawing::SwapMotion {
                movement: SwapMove::Fade,
                progress: 0.25,
            }),
            ..base_swap
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(40.)) }, 1.);
        let mut second = Batch::new(Default::default(), false);
        second.former = Some(&groups);
        draw(&mut second, &running, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |_, _, _, _| Ok(())).unwrap();
        assert_eq!(second.swapped_media, ["participantPhoto:-1"]);
        let mid = super::super::super::end();
        groups.commit(mid.frame.clone(), second.swapped);

        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(40.)) }, 1.);
        let mut third = Batch::new(Default::default(), false);
        third.former = Some(&groups);
        draw(&mut third, &running, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |_, _, _, _| Ok(())).unwrap();
        assert!(third.swapped_media.is_empty());
        let _ = super::super::super::end();
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_non_empty_swap_reports_its_old_unbound_media_once_on_swap_start() {
        let mut groups = Groups::default();
        let bounds = super::super::Frame { x: 0., y: 0., width: 40., height: 40. };
        let base_swap = Swap {
            range: Default::default(),
            id: 9,
            turn: 1,
            base: [0., 0.],
            shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
            size: [40., 40.],
            motion: None,
            snapshot: Some((bounds, false)),
            live: false,
        };
        let quad = || Item {
            clip: Bounds { origin: point(px(0.), px(0.)), size: size(px(4.), px(4.)) },
            shape: Shape::Quad(
                Bounds { origin: point(px(0.), px(0.)), size: size(px(4.), px(4.)) },
                Default::default(),
                Fill::Solid(gpui::black()),
                Default::default(),
                gpui::black(),
            ),
            curve: Default::default(),
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(40.)) }, 1.);
        let mut batch = Batch::new(Default::default(), false);
        batch.former = Some(&groups);
        draw(&mut batch, &base_swap, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |batch, _, _, _| {
            super::super::super::stage(|s| s.frame.items.push(quad()));
            batch.swap_media.push("premiumScene:dataRain".into());
            Ok(())
        }).unwrap();
        assert!(batch.swapped_media.is_empty());
        let first = super::super::super::end();
        groups.commit(first.frame.clone(), batch.swapped);

        let running = Swap {
            turn: 2,
            motion: Some(loom_render::drawing::SwapMotion {
                movement: SwapMove::Fade,
                progress: 0.,
            }),
            ..base_swap
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(40.)) }, 1.);
        let mut second = Batch::new(Default::default(), false);
        second.former = Some(&groups);
        draw(&mut second, &running, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |_, _, _, _| Ok(())).unwrap();
        assert_eq!(second.swapped_media, ["premiumScene:dataRain"]);
        let mid = super::super::super::end();
        groups.commit(mid.frame.clone(), second.swapped);

        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(40.)) }, 1.);
        let mut third = Batch::new(Default::default(), false);
        third.former = Some(&groups);
        draw(&mut third, &running, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |_, _, _, _| Ok(())).unwrap();
        assert!(third.swapped_media.is_empty());
        let _ = super::super::super::end();
    }

    #[test]
    fn a_stretched_parent_keeps_the_local_picture_for_the_next_fade() {
        use super::super::super as host;
        let _guard = super::super::media::tests::exclusive();
        let t = Affine { d: 2., ..Affine::IDENTITY };
        let size = loom_render::turns::turned_scale(t);
        let local = super::super::Frame { x: 0., y: 0., width: 40. * size, height: 30. * size };
        let screen = super::super::Frame { width: 40., height: 60., ..local };
        let mut swap = Swap {
            id: 7, turn: 1, range: Default::default(), base: [0.; 2],
            shell: Shell { frame: local, radii: [0.; 4], smooth: false },
            size: [40., 30.], motion: None, snapshot: Some((local, false)), live: true,
        };
        swap.range.count = 1;
        host::begin(host::rect(0., 0., 88., 68.), 1.);
        let mut batch = Batch::new(Default::default(), true);
        let paint = |batch: &mut Batch<'_>, bounds: super::super::Frame| {
            draw(batch, &swap, std::iter::empty(), [0.; 2], bounds, 1., |v| v, None, |_, _, _, _| {
                host::loom_quad(0., 0., bounds.width as f32, bounds.height as f32, 0., 0., 0., 0., 0xff0000ff, 0., 0);
                Ok(())
            }).unwrap();
        };
        assert!(soft::loom_turn_begin());
        paint(&mut batch, local);
        assert!(!soft::loom_turn_end((1. / size) as f32, 0., 0., (2. / size) as f32, 0., 0., 1.));
        batch.stretched_swap = stretched(t, false);
        paint(&mut batch, screen);
        let mut groups = Groups::default();
        groups.commit(host::end().frame.clone(), batch.swapped);
        swap.turn += 1;
        swap.motion = Some(loom_render::drawing::SwapMotion { movement: SwapMove::Fade, progress: 0.5 });
        assert_eq!(groups.old(&swap, false, local).unwrap().bounds, local);
        assert_eq!(groups.old(&swap, false, screen).unwrap().bounds, screen);
        assert!(!stretched(t, true));
        assert!(!stretched(Affine::IDENTITY, false));
    }

    #[test]
    fn a_mirrored_parent_keeps_the_local_swap_and_places_its_first_frame() {
        use super::super::super as host;
        let _guard = super::super::media::tests::exclusive();
        let mut groups = Groups::default();
        let local = super::super::Frame { x: 7., y: 5., width: 40., height: 30. };
        let screen = super::super::Frame { x: 24., y: 19., ..local };
        let mut swap = Swap {
            id: 7, turn: 1, range: Default::default(), base: [0.; 2],
            shell: Shell { frame: local, radii: [0.; 4], smooth: false },
            size: [40., 30.], motion: None, snapshot: Some((local, false)), live: true,
        };
        swap.range.count = 1;
        for first_frame in [false, true] {
            if first_frame {
                swap.turn += 1;
                swap.motion = Some(loom_render::drawing::SwapMotion { movement: SwapMove::Fade, progress: 0. });
            }
            host::begin(host::rect(0., 0., 88., 68.), 1.);
            let mut batch = Batch::new(Default::default(), true);
            batch.former = Some(&groups);
            let paint = |batch: &mut Batch<'_>, origin, bounds: super::super::Frame| {
                draw(batch, &swap, std::iter::empty(), origin, bounds, 1., |v| v, None, |_, _, _, _| {
                    let color = if first_frame { 0x0000ffff } else { 0xff0000ff };
                    if bounds.x == screen.x {
                        host::loom_path_begin();
                        host::loom_path_move(64., 19.);
                        host::loom_path_line(24., 19.);
                        host::loom_path_line(24., 49.);
                        host::loom_path_line(64., 49.);
                        host::loom_path_close();
                        host::loom_path_fill(color, false);
                    } else {
                        host::loom_quad(7., 5., 40., 30., 0., 0., 0., 0., color, 0., 0);
                    }
                    Ok(())
                }).unwrap();
            };
            assert!(soft::loom_turn_begin());
            paint(&mut batch, [0.; 2], local);
            assert!(!soft::loom_turn_end(-1., 0., 0., 1., 71., 14., 1.));
            batch.turned_swap = true;
            paint(&mut batch, [71., 14.], screen);
            let drawn = host::end();
            if first_frame {
                let [item] = drawn.items() else { panic!("expected the old child") };
                match &item.shape {
                    Shape::Quad(area, _, Fill::Solid(color), ..) => {
                        assert_eq!(*area, host::rect(24., 19., 40., 30.));
                        assert_eq!(*color, gpui::red());
                    }
                    Shape::Path(_, Fill::Solid(color)) => assert_eq!(*color, gpui::red()),
                    _ => panic!("expected the old child"),
                }
            }
            groups.commit(drawn.frame.clone(), batch.swapped);
        }
    }

    #[test]
    fn a_fade_keeps_the_old_path_away_from_the_origin() {
        use super::super::super as host;
        let _guard = super::super::media::tests::exclusive();
        let viewport = host::rect(0., 0., 88., 68.);
        host::begin(viewport, 1.);
        host::loom_path_begin();
        host::loom_path_move(24., 19.);
        host::loom_path_line(64., 19.);
        host::loom_path_line(64., 49.);
        host::loom_path_line(24., 49.);
        host::loom_path_close();
        host::loom_path_fill(0xff0000ff, false);
        let record = host::end().frame.clone().unwrap();
        let mut old = Picture {
            record, items: 0..1, origin: [0.; 2],
            bounds: super::super::Frame { x: 24., y: 19., width: 40., height: 30. },
            background: false, frozen: None, parts: None, live: false, alpha: 1., own: None,
            unbound: Rc::new([]),
        };
        host::begin(viewport, 1.);
        let mut batch = Batch::new(Default::default(), true);
        old.freeze(&mut batch).unwrap();
        old.show(&mut batch, old.origin, [0.; 2], 1.).unwrap();
        let shown = host::end();
        let [item] = shown.items() else { panic!("expected the outgoing path") };
        assert!(item.shape == old.record.items[0].shape);
    }

    #[test]
    fn a_frozen_swap_keeps_its_original_bounds_when_the_container_resizes() {
        let _guard = super::super::media::tests::exclusive();
        let mut groups = Groups::default();
        let old_bounds = super::super::Frame { x: 0., y: 0., width: 40., height: 30. };
        let new_bounds = super::super::Frame { x: 0., y: 0., width: 30., height: 50. };
        let base_swap = Swap {
            range: Default::default(),
            id: 11,
            turn: 1,
            base: [0., 0.],
            shell: Shell { frame: old_bounds, radii: [0.; 4], smooth: false },
            size: [40., 30.],
            motion: None,
            snapshot: Some((old_bounds, false)),
            live: false,
        };
        let quad = || Item {
            clip: Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(20.)) },
            shape: Shape::Quad(
                Bounds { origin: point(px(0.), px(0.)), size: size(px(40.), px(20.)) },
                Default::default(),
                Fill::Solid(gpui::white()),
                Default::default(),
                gpui::white(),
            ),
            curve: Default::default(),
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(60.), px(60.)) }, 1.);
        let mut batch = Batch::new(Default::default(), false);
        batch.former = Some(&groups);
        draw(&mut batch, &base_swap, std::iter::empty(), [0., 0.], old_bounds, 1., |v| v, None, |_, _, _, _| {
            super::super::super::stage(|s| s.frame.items.push(quad()));
            Ok(())
        }).unwrap();
        let first = super::super::super::end();
        groups.commit(first.frame.clone(), batch.swapped);

        let resized = Swap {
            turn: 2,
            size: [30., 50.],
            motion: Some(loom_render::drawing::SwapMotion {
                movement: SwapMove::Fade,
                progress: 0.,
            }),
            snapshot: Some((new_bounds, false)),
            ..base_swap
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(60.), px(60.)) }, 1.);
        let mut second = Batch::new(Default::default(), false);
        second.former = Some(&groups);
        draw(&mut second, &resized, std::iter::empty(), [0., 0.], new_bounds, 1., |v| v, None, |_, _, _, _| Ok(())).unwrap();
        let painted = super::super::super::end();
        let frame = painted.frame.as_ref().unwrap();
        let Shape::Quad(drawn, ..) = frame.items[0].shape else { panic!("expected frozen quad") };
        assert_eq!(f32::from(drawn.size.width), 40.);
        assert_eq!(f32::from(drawn.size.height), 20.);
    }

    #[test]
    fn an_outgoing_glass_swap_moves_at_device_scale_without_blank_snapshot() {
        let _guard = super::super::media::tests::exclusive();
        let style = loom_render::drawing::GlassStyle {
            lens: true, baked: false, dark: false, follows_system: true, radius: Some(16.), tint: None,
            strength: 0.3, border: true, shadow: true, force_blur: false, custom_tint: false, clip: false, clear: false,
            outline_blur: None, lens_depth: None, elevation: None, flatten: None, clarity: None,
        };
        let bounds = super::super::Frame { x: 40., y: 20., width: 80., height: 60. };
        let viewport = super::super::Frame { x: 0., y: 0., width: 256., height: 128. };
        let bytes = loom_render::scene_lens::program(style, None, bounds, 16., viewport, 2., true, 1.).unwrap();
        let glass = crate::desktop::glass::Glass::with_content(&bytes).unwrap();
        let start_x = glass.effect.bounds.origin.x.as_f32();
        let mut groups = Groups::default();
        let base_swap = Swap {
            range: Default::default(), id: 19, turn: 1, base: [0., 0.],
            shell: Shell { frame: bounds, radii: [0.; 4], smooth: false },
            size: [80., 60.], motion: None, snapshot: Some((bounds, false)), live: false,
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(256.), px(128.)) }, 2.);
        let mut first = Batch::new(Default::default(), true);
        first.former = Some(&groups);
        draw(&mut first, &base_swap, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |_, _, _, _| {
            super::super::super::stage(|s| s.frame.items.push(Item {
                clip: Bounds { origin: point(px(40.), px(20.)), size: size(px(80.), px(60.)) },
                shape: Shape::Glass(glass.clone()), curve: Default::default(),
            }));
            Ok(())
        }).unwrap();
        let settled = super::super::super::end();
        groups.commit(settled.frame.clone(), first.swapped);

        let moving = Swap {
            turn: 2,
            motion: Some(loom_render::drawing::SwapMotion {
                movement: SwapMove::Push(loom_render::drawing::Edge::Right),
                progress: 0.25,
            }),
            ..base_swap
        };
        super::super::super::begin(Bounds { origin: point(px(0.), px(0.)), size: size(px(256.), px(128.)) }, 2.);
        let mut second = Batch::new(Default::default(), true);
        second.former = Some(&groups);
        draw(&mut second, &moving, std::iter::empty(), [0., 0.], bounds, 1., |v| v, None, |_, _, _, _| Ok(())).unwrap();
        let mid = super::super::super::end();
        let frame = mid.frame.as_ref().unwrap();
        let moved_x = frame.items.iter().find_map(|item| match &item.shape {
            Shape::Glass(g) => Some(g.effect.bounds.origin.x.as_f32()),
            _ => None,
        }).expect("expected outgoing glass lens");
        assert!(!frame.items.iter().any(|item| matches!(item.shape, Shape::Image(_))));
        assert!((moved_x - start_x).abs() > 20., "{moved_x} vs {start_x}");
    }
}
