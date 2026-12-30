use super::{Canvas, Painter, Picture, even};
use crate::desktop::{
    media,
    stage::{
        replay::{LoomStretch, record, loom_record_end, loom_replay, loom_replay_number},
        retained::MIN_ITEMS,
        runtime_render::{Batch, Error, Surface},
        stage, Shape,
    },
};
use gpui::{Bounds, Pixels};
use loom_render::{
    drawing::{Command, Effect, MaskKind, Scene, Step},
    planes::Part,
    runtime::{Bindings, KeptRange, Op},
};
use std::{cell::RefCell, ops::Range};

const LONGEST: u8 = 120;

thread_local! {
    static SEEN: RefCell<Option<Vec<[u32; 3]>>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct Row {
    command: u32,
    count: u32,
    look: [f64; 5],
    origin: [f64; 2],
    clip: Bounds<Pixels>,
    stretch: LoomStretch,
    pictures: Range<usize>,
    age: u8,
    is_still: bool,
    has_path: bool,
    is_refused: bool,
}

#[derive(Default)]
pub(in super::super) struct Rows {
    drawn: Option<(Surface, u64)>,
    turn: u64,
    number: u32,
    rows: Vec<Row>,
    pictures: Vec<[u32; 3]>,
    seen: Vec<[u32; 3]>,
    kept: Vec<KeptRange>,
    children: Vec<Rows>,
}

impl Rows {
    fn previous(&self, kept: &KeptRange) -> Option<&Row> {
        let at = self.rows.binary_search_by_key(&kept.before, |row| row.command).ok()?;
        self.rows.get(at).filter(|row| row.count == kept.count)
    }

    pub(in super::super) fn clear(&mut self) {
        self.drawn = None;
        self.rows.clear();
        self.pictures.clear();
        self.children.clear();
    }

    pub(in super::super) fn kept(&self, index: usize) -> (usize, usize, [u32; 3]) {
        let rows = self.rows.iter().filter(|row| !row.is_refused && row.stretch.end > row.stretch.start).count();
        (rows, self.pictures.len(), self.pictures.get(index).copied().unwrap_or_default())
    }

    #[cfg(test)]
    pub(in super::super) fn replayed(&self) -> usize {
        self.rows.iter().filter(|row| row.age > 0 && !row.is_refused).count()
            + self.children.iter().map(Self::replayed).sum::<usize>()
    }

    #[cfg(test)]
    pub(in super::super) fn recorded(&self, has_path: bool) -> usize {
        self.rows.iter().filter(|row| row.age == 0 && !row.is_refused && row.has_path == has_path).count()
    }
}

pub(in super::super) struct KeptWalk<'a> {
    last: &'a Rows,
    now: Rows,
    depth: usize,
    used: usize,
}

impl<'a> KeptWalk<'a> {
    pub(in super::super) fn new(scene: Option<&Scene>, resources: &dyn Bindings, last: &'a Rows, mut now: Rows, surface: Surface, session: u64, part: Option<Part<'_>>) -> Self {
        now.rows.clear();
        now.pictures.clear();
        now.kept.clear();
        now.drawn = Some((surface, session));
        let Some(scene) = scene else {
            now.turn = 0;
            return Self { last, now, depth: 0, used: 0 };
        };
        now.turn = scene.turn();
        now.number = loom_replay_number();
        let is_plain = scene.swap_parts().is_empty()
            && scene.exits.slides.is_empty()
            && scene.exits.samples.is_empty()
            && !scene.exits.sources.iter().any(|source| source.is_unseen);
        if is_plain && last.drawn == now.drawn {
            now.kept.extend(scene.kept_since(last.turn).iter().filter(|kept| resources.keeps(kept.first..kept.first + kept.count) && !part.is_some_and(|part| part.cuts(kept.first as usize..(kept.first + kept.count) as usize))));
        }
        if is_plain && scene.has_rows() {
            let prior = now.kept.len();
            for (row, spans_viewport) in scene.row_candidates(MIN_ITEMS) {
                if part.is_some_and(|part| part.cuts(row.start as usize..row.end as usize)) { continue; }
                let at = now.kept[..prior].partition_point(|k| k.first + k.count <= row.start);
                let mut overlaps = now.kept[at..prior].iter().take_while(|k| k.first < row.end);
                if overlaps.any(|k| !spans_viewport || k.count as usize >= row.len() || last.previous(k).is_some()) { continue; }
                now.kept.push(KeptRange { first: row.start, before: u32::MAX, count: row.end - row.start });
            }
            if now.kept.len() > prior {
                now.kept.sort_unstable_by_key(|k| (k.first, std::cmp::Reverse(k.count), k.before));
                let mut end = 0;
                now.kept.retain(|k| {
                    if k.first < end { return false; }
                    end = k.first + k.count;
                    true
                });
            }
        }
        Self { last, now, depth: 0, used: 0 }
    }

    pub(in super::super) fn first(&self) -> usize {
        self.now.kept.first().map_or(usize::MAX, |kept| kept.first as usize)
    }

    fn starting_at(&self, at: usize) -> (Option<KeptRange>, usize) {
        let from = self.now.kept.partition_point(|kept| (kept.first as usize) < at);
        let found = self.now.kept.get(from).copied().filter(|kept| kept.first as usize == at);
        let next = self.now.kept.get(from + usize::from(found.is_some()));
        (found, next.map_or(usize::MAX, |kept| kept.first as usize))
    }

    pub(in super::super) fn finish(mut self) -> Rows {
        self.now.children.truncate(self.used);
        self.now
    }

    fn child(&mut self, depth: usize, scene: &Scene, resources: &dyn Bindings, part: Option<Part<'_>>) -> Option<Self> {
        if !scene.has_rows() && resources.hosted_pages().is_empty() { return None; }
        let (surface, _) = self.now.drawn?;
        static EMPTY: std::sync::LazyLock<Rows> = std::sync::LazyLock::new(Rows::default);
        let last = self.last.children.get(self.used).unwrap_or(&EMPTY);
        let current = self.now.children.get_mut(self.used).map(std::mem::take).unwrap_or_default();
        let walk = Self::new(Some(scene), resources, last, current, surface, scene.session_id, part);
        Some(Self { depth, ..walk })
    }
}

impl Batch<'_> {
    pub(in super::super) fn hosted_rows<T>(&mut self, scene: &Scene, resources: &dyn Bindings, part: Option<Part<'_>>, draw: impl FnOnce(&mut Self) -> T) -> T {
        let Some(mut parent) = self.kept.take() else { return draw(self) };
        let next = self.next_row;
        self.kept = parent.child(self.hosted_depth, scene, resources, part);
        self.next_row = self.kept.as_ref().map_or(usize::MAX, KeptWalk::first);
        let result = draw(self);
        if let Some(child) = self.kept.take() {
            if let Some(rows) = parent.now.children.get_mut(parent.used) {
                *rows = child.finish();
            } else {
                parent.now.children.push(child.finish());
            }
            parent.used += 1;
        }
        self.kept = Some(parent);
        self.next_row = next;
        result
    }
}

pub(in super::super) fn note(picture: &Picture, is_drawn: bool) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            let tint = picture.tint.unwrap_or(0);
            let stamp = if is_drawn && picture.time == 0. { media::loom_image_keep(picture.handle, tint) } else { 0 };
            seen.push([picture.handle, tint, stamp]);
        }
    });
}

fn repeats(command: &Command) -> bool {
    match command.step {
        Step::Fill { .. } | Step::Shadow { .. } | Step::Border { .. } | Step::Shade { .. } => true,
        Step::Content(op) => !matches!(op, Op::Vector { .. }),
        Step::Group { effect: Effect::Transform(t), .. } => t.a == 1. && t.b == 0. && t.c == 0. && t.d == 1.,
        Step::Group { effect, .. } => matches!(effect, Effect::Clip(_) | Effect::Opacity(_)
            | Effect::Mask { kind: MaskKind::Circle | MaskKind::Capsule | MaskKind::Image, .. }),
        _ => false,
    }
}

fn extras(batch: &Batch<'_>) -> [usize; 12] {
    [
        batch.sources.len(),
        batch.arrivals.len(),
        batch.exit_media.len(),
        batch.exit_blurs.len(),
        batch.exit_drops.len(),
        batch.exit_alphas.len(),
        batch.lenses.len(),
        batch.joined.len(),
        batch.waves.len(),
        batch.stops.len(),
        batch.wholes.len(),
        batch.swapped.len(),
    ]
}

fn spot(commands: &[Command]) -> Option<[f64; 2]> {
    commands.iter().find_map(|command| {
        let frame = match command.step {
            Step::Fill { shell, .. } | Step::Shadow { shell, .. } | Step::Border { shell, .. } | Step::Shade { shell, .. } => shell.frame,
            Step::Group { effect: Effect::Clip(shell), .. } => shell.frame,
            Step::Content(op) => op.frame(),
            _ => return None,
        };
        Some([frame.x, frame.y])
    })
}

impl Painter<'_> {
    pub(super) fn kept_row(&mut self, batch: &mut Batch<'_>, canvas: Canvas, at: usize, limit: usize) -> Result<Option<usize>, Error> {
        let Some((found, next)) = batch.kept.as_ref().filter(|walk| batch.hosted_depth == walk.depth).map(|walk| walk.starting_at(at)) else { return Ok(None) };
        batch.next_row = next;
        let Some(kept) = found else { return Ok(None) };
        let end = at + kept.count as usize;
        let t = canvas.t;
        let look = [t.a, t.b, t.c, t.d, canvas.alpha];
        if end > limit
            || batch.depth > 0
            || batch.marks.depth > 0
            || batch.blend.is_some()
            || batch.bending.is_some()
            || !self.departing.is_empty()
            || self.image_blur.is_some()
            || canvas.flat
            || canvas.mixing
            || canvas.shifted
            || canvas.refused.is_some()
            || !even(t)
        {
            return Ok(None);
        }
        let walk = batch.kept.as_mut().unwrap();
        let last = walk.last;
        let old = last.previous(&kept).filter(|old| old.look == look && old.age < LONGEST);
        if let Some(old) = old.filter(|old| old.is_refused) {
            walk.now.rows.push(Row { command: kept.first, age: old.age + 1, ..old.clone() });
            return Ok(None);
        }
        let commands = &self.scene.commands[at..end];
        let Some([x, y]) = spot(commands) else { return Ok(None) };
        let origin = <[f64; 2]>::from(t.apply(x, y));
        let Some((clip, scale)) = stage(|s| Some((*s.clips.last()?, f64::from(s.scale)))) else { return Ok(None) };
        let resources = self.frame.resources;
        if !(resources.hosted_pages().is_empty() && resources.hosted_pictures().is_empty() && resources.dust_layers().is_empty() && resources.blinks().is_empty())
            && commands.iter().any(|command| self.frame.has_hosted_content(command.instance))
        {
            return Ok(None);
        }
        let walk = batch.kept.as_mut().unwrap();
        let first = walk.now.pictures.len();
        let mut old = old;
        if !self.scene.masks.is_empty() {
            for command in commands {
                let Step::Group { effect: Effect::Mask { kind: MaskKind::Image, operand, .. }, .. } = command.step else { continue };
                let Some(asset) = resources.mask_image(operand) else { return Ok(None) };
                if asset.time != 0. || media::loom_image_frame_count(asset.handle) != 1 || media::loom_image_duration(asset.handle) > 0. {
                    return Ok(None);
                }
                old = old.filter(|row| {
                    let held = &last.pictures[row.pictures.clone()];
                    !held.is_empty() && held.iter().all(|p| p[0] == asset.handle)
                });
            }
        }
        if let Some(old) = old {
            let pictures = &last.pictures[old.pictures.clone()];
            let [dx, dy] = [0, 1].map(|axis| (origin[axis] - old.origin[axis]) * scale);
            let is_whole = [dx, dy].iter().all(|d| (d - d.round()).abs() < 0.001);
            let is_seen = old.clip == clip && (!old.is_still || dx == 0. && dy == 0.);
            if old.has_path && (dx != 0. || dy != 0.) {
                walk.now.rows.push(Row { command: kept.first, is_refused: true, ..old.clone() });
                return Ok(None);
            }
            if is_whole && is_seen && pictures.iter().all(|&[id, tint, stamp]| media::loom_image_keep(id, tint) == stamp) {
                let [dx, dy] = [dx, dy].map(|d| (d.round() / scale) as f32);
                let stretch = loom_replay(last.number, old.stretch.start, old.stretch.end, dx, dy);
                if stretch.whole {
                    let row = Row {
                        command: kept.first,
                        origin,
                        stretch,
                        pictures: first..first + pictures.len(),
                        age: old.age + 1,
                        ..old.clone()
                    };
                    let now = &mut batch.kept.as_mut().unwrap().now;
                    now.pictures.extend_from_slice(pictures);
                    now.rows.push(row);
                    batch.spend(commands.len())?;
                    return Ok(Some(end));
                }
            }
        }
        let mut row = Row { command: kept.first, count: kept.count, look, origin, clip, stretch: LoomStretch::default(), pictures: 0..0, age: 0, is_still: false, has_path: false, is_refused: true };
        if !commands.iter().all(repeats) || self.scene.sweeps_in(at..end) || commands.iter().any(|c| matches!(c.step, Step::Group { end: until, .. } if until as usize > end)) {
            walk.now.rows.push(row);
            return Ok(None);
        }
        let seen = std::mem::take(&mut batch.kept.as_mut().unwrap().now.seen);
        batch.next_row = usize::MAX;
        SEEN.set(Some(seen));
        let before = extras(batch);
        record(kept.count as usize >= MIN_ITEMS);
        let result = self.walk_steps(batch, at..end, canvas);
        let mut stretch = loom_record_end();
        let mut seen = SEEN.take().unwrap_or_default();
        let is_alone = extras(batch) == before;
        let walk = batch.kept.as_mut().unwrap();
        batch.next_row = next;
        result?;
        if is_alone && stretch.whole && seen.iter().all(|picture| picture[2] != 0) {
            walk.now.pictures.append(&mut seen);
            let has_path = stage(|s| {
                if batch.hosted_depth > 0 || self.scene.exits.sources.is_empty() { s.retain_row(&mut stretch); }
                s.frame.items[stretch.start as usize..stretch.end as usize].iter().any(|item| matches!(item.shape, Shape::Path(..)))
            });
            row = Row { stretch, pictures: first..walk.now.pictures.len(), is_still: stretch.cut, has_path, is_refused: false, ..row };
        }
        walk.now.rows.push(row);
        seen.clear();
        walk.now.seen = seen;
        Ok(Some(end))
    }
}

