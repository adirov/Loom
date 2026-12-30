use super::{CULL_MARGIN, Command, Effect, Scene, SceneGradient, Scope, Step};
use crate::display::motion::Movers;
use crate::display::{Affine, KeptRange, Loop, Swap};
use crate::display::list::{MAX_LAYERS, Op};
use crate::display::mask::MaskOperand;
use crate::display::outline::{PathSource, Traces};
use crate::display::theme::{Ink, Rgba};
use crate::layout::page::PageLayout;
use crate::layout::tree::{Kind, NIL, Tree, bit};
use crate::model::{Frame, TableRange};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    Inside,
    Away,
    Across,
    Clipped,
}

impl Place {
    pub(super) fn of([[from, to], [first, last]]: [[f64; 2]; 2], [start, end]: [f64; 2]) -> Self {
        if first >= start && last <= end {
            Self::Inside
        } else if to < start - 2.0 * CULL_MARGIN || from > end + 2.0 * CULL_MARGIN {
            Self::Away
        } else {
            Self::Across
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SceneSeen {
    rows: usize,
    pub element: u32,
    pub cmd_first: u32,
    pub cmd_end: u32,
    pub grad_first: u32,
    pub grad_end: u32,
    pub stop_first: u32,
    pub stop_end: u32,
    pub dash_first: u32,
    pub dash_end: u32,
    pub path_first: u32,
    pub path_end: u32,
    pub verb_first: u32,
    pub verb_end: u32,
    pub point_first: u32,
    pub point_end: u32,
    pub mask_first: u32,
    pub mask_end: u32,
    glass_first: u32,
    glass_end: u32,
    pub loop_first: u32,
    pub loop_end: u32,
    pub turn_first: u32,
    pub turn_end: u32,
    pub swap_first: u32,
    pub swap_end: u32,
    pub nap_first: [u32; 2],
    pub nap_end: [u32; 2],
    pub ink: Ink,
    pub content: [f64; 2],
    pub view: [f64; 4],
    pub place: [Place; 2],
}

impl SceneSeen {
    fn empty(&self) -> bool {
        self.cmd_first == self.cmd_end && self.glass_first == self.glass_end && self.loop_first == self.loop_end
            && self.turn_first == self.turn_end && self.swap_first == self.swap_end
            && self.nap_first == self.nap_end
    }
}

#[inline]
pub(super) fn listing(tree: &Tree, element: u32) -> (bool, bool) {
    let parent = |e| {
        let mut id = tree.n(e).parent;
        while id != NIL && matches!(tree.n(id).kind, Kind::Conditional | Kind::Bind | Kind::Group) {
            id = tree.n(id).parent;
        }
        id
    };
    let owner = parent(element);
    if owner == NIL { return (false, false); }
    if tree.n(owner).kind == Kind::ForEach { return (true, false); }
    let above = parent(owner);
    (false, above != NIL && tree.n(above).kind == Kind::ForEach)
}

#[derive(Clone)]
pub(super) struct ClippedRows {
    shape: [u64; 3],
    above: std::ops::Range<usize>,
    below: std::ops::Range<usize>,
}

impl ClippedRows {
    fn len(&self) -> usize { self.above.len() + self.below.len() }

    fn fits(&self, page: &PageLayout, rows: &[u32], top: f64, bottom: f64) -> bool {
        let before = |i: usize| f64::from(page.reaches[rows[i] as usize].sides[3]) < top;
        let after = |i: usize| f64::from(page.reaches[rows[i] as usize].sides[1]) > bottom;
        let (first, end) = (self.above.end, self.below.start);
        (first == 0 || before(first - 1)) && (first == rows.len() || !before(first))
            && (end == rows.len() || after(end)) && (end == first || !after(end - 1))
    }
}

#[derive(Default)]
pub(super) struct WrittenScene {
    pub commands: Vec<Command>,
    pub gradients: Vec<SceneGradient>,
    pub stops: Vec<(f64, Rgba)>,
    pub dashes: Vec<f64>,
    pub paths: Vec<PathSource>,
    pub traces: Traces,
    pub masks: Vec<MaskOperand>,
    pub glass: Vec<(TableRange, crate::display::GlassStyle)>,
    pub loops: Vec<(usize, Loop, [f64; 2])>,
    pub turn_origins: Vec<(usize, [f64; 2])>,
    pub swaps: Vec<Swap>,
    pub seen: Vec<SceneSeen>,
    windows: crate::hashing::Map<u32, ClippedRows>,
    pub rolling: Option<(u32, f64)>,
    coverage: Option<(std::ops::Range<usize>, crate::model::Frame)>,
}

#[derive(Clone, Copy)]
pub(super) struct Mark {
    rows: usize,
    pub breaks: usize,
    pub wake: Option<f64>,
    pub cmd_first: u32,
    pub grad_first: u32,
    pub stop_first: u32,
    pub dash_first: u32,
    pub path_first: u32,
    pub verb_first: u32,
    pub point_first: u32,
    pub mask_first: u32,
    pub filters: u32,
    pub matrices: u32,
    pub glass_groups: u32,
    pub glass: u32,
    pub tabs: u32,
    pub raised_switches: u32,
    pub pixels: u32,
    pub patterns: u32,
    pub arts: u32,
    pub letters: u32,
    pub shaders: u32,
    pub specks: u32,
    pub missing: u32,
    pub hscrolls: u32,
    pub turn_origins: u32,
    pub loops: u32,
    pub fins: u32,
    pub arcs: u32,
    pub sweeps: u32,
    pub entering_media: u32,
    pub unseen: u32,
    pub moving_masks: u32,
    pub sprite_notes: u32,
    pub timer_events: u32,
    pub waves_shown: u32,
    pub scrubbers: u32,
    pub icons: u32,
    pub swaps: u32,
    pub restless: usize,
    pub naps: [u32; 2],
    pub guarded: bool,
    pub focused_field_seen: bool,
}

fn is_pure_step(step: &Step) -> bool {
    match step {
        Step::Shadow { .. }
        | Step::Fill { .. }
        | Step::Shade { .. }
        | Step::Border { .. }
        | Step::Path { .. }
        | Step::Content(_)
        | Step::Control { .. } => true,
        Step::Group { effect, .. } => matches!(
            effect,
            Effect::Clip(_)
                | Effect::Opacity(_)
                | Effect::Transform(_)
                | Effect::Blur(_)
                | Effect::Shadow { .. }
                | Effect::Mask { .. }
        ),
        _ => false,
    }
}

#[inline(always)]
fn shift_frame(frame: &mut Frame, dx: f64, dy: f64) {
    frame.x += dx;
    frame.y += dy;
}

#[inline(always)]
fn shift_op(op: &mut Op, dx: f64, dy: f64) {
    let (Op::Fill { frame, .. }
    | Op::Corners { frame, .. }
    | Op::Stroke { frame, .. }
    | Op::Text { frame, .. }
    | Op::Picture { frame, .. }
    | Op::Vector { frame, .. }) = op;
    frame.x += dx;
    frame.y += dy;
}

#[inline(always)]
fn mark_len(length: usize) -> u32 {
    debug_assert!(length <= u32::MAX as usize);
    length as u32
}

impl Scene {
    pub(super) fn snapshot_mark(&self, movers: &Movers) -> Mark {
        let (verb_first, point_first) = self.traces.lens();
        Mark {
            rows: self.retained_rows,
            breaks: self.breaks,
            wake: self.combined_wake(),
            cmd_first: self.commands.len() as u32,
            grad_first: self.gradients.len() as u32,
            stop_first: self.stops.len() as u32,
            dash_first: self.dashes.len() as u32,
            path_first: self.paths.len() as u32,
            verb_first,
            point_first,
            mask_first: self.masks.len() as u32,
            filters: mark_len(self.filters.len()),
            matrices: mark_len(self.matrices.len()),
            glass_groups: mark_len(self.glass_groups.len()),
            glass: mark_len(self.glass.len()),
            tabs: mark_len(self.tabs.len()),
            raised_switches: mark_len(self.raised_switches.len()),
            pixels: mark_len(self.pixels.len()),
            patterns: mark_len(self.patterns.len()),
            arts: mark_len(self.arts.len()),
            letters: mark_len(self.letters.len()),
            shaders: mark_len(self.shaders.len()),
            specks: mark_len(self.specks.len()),
            missing: mark_len(self.missing.len()),
            hscrolls: mark_len(self.hscrolls.len()),
            turn_origins: mark_len(self.turn_origins.len()),
            loops: mark_len(self.loops.len()),
            fins: mark_len(self.fins.len()),
            arcs: mark_len(self.arcs.len()),
            sweeps: mark_len(self.sweeps.len()),
            entering_media: mark_len(self.entering_media.len()),
            unseen: mark_len(self.exits.unseen.len()),
            moving_masks: mark_len(self.moving_masks.len()),
            sprite_notes: mark_len(self.sprite_notes.len()),
            timer_events: mark_len(self.timer_events.len()),
            waves_shown: mark_len(self.waves_shown.len()),
            scrubbers: mark_len(self.scrubbers.len()),
            icons: mark_len(self.icons.len()),
            swaps: mark_len(self.swaps.table.len()),
            restless: movers.restless,
            naps: movers.naps.count(),
            guarded: self.guarded,
            focused_field_seen: self.focused_field_seen,
        }
    }

    fn is_pure_from(&mut self, first: usize) -> bool {
        let end = self.commands.len();
        let known = if self.pure.start >= first && self.pure.end <= end { self.pure.clone() } else { first..first };
        let is_pure = self.commands[first..known.start].iter().chain(&self.commands[known.end..]).all(|c| is_pure_step(&c.step));
        debug_assert_eq!(is_pure, self.commands[first..].iter().all(|c| is_pure_step(&c.step)));
        self.pure = match (is_pure, self.pure.end == first && self.pure.start < first) {
            (false, _) => 0..0,
            (true, true) => self.pure.start..end,
            (true, false) => first..end,
        };
        is_pure
    }

    pub(super) fn finish_mark(
        &mut self,
        movers: &Movers,
        element: u32,
        mark: &Mark,
        ink: Ink,
        content: [f64; 2],
        view: [f64; 4],
        place: [Place; 2],
        row: bool,
    ) -> Option<u32> {
        if row {
            self.retained_rows = mark.rows + usize::from(self.last_spinner <= mark.breaks && self.commands.len() > mark.cmd_first as usize);
        }
        if self.overflow || self.breaks != mark.breaks || movers.restless != mark.restless {
            return None;
        }
        let clean = self.combined_wake() == mark.wake
            && mark_len(self.fins.len()) == mark.fins
            && mark_len(self.arcs.len()) == mark.arcs
            && mark_len(self.sweeps.len()) == mark.sweeps
            && mark_len(self.filters.len()) == mark.filters
            && mark_len(self.matrices.len()) == mark.matrices
            && mark_len(self.glass_groups.len()) == mark.glass_groups
            && self.glass.get(mark.glass as usize..).is_some_and(|added| added.iter().all(|(range, glass)| {
                glass.baked && !glass.lens && range.start >= mark.cmd_first && range.start + range.count <= self.commands.len() as u32
            }))
            && mark_len(self.tabs.len()) == mark.tabs
            && mark_len(self.raised_switches.len()) == mark.raised_switches
            && mark_len(self.pixels.len()) == mark.pixels
            && mark_len(self.patterns.len()) == mark.patterns
            && mark_len(self.arts.len()) == mark.arts
            && mark_len(self.letters.len()) == mark.letters
            && mark_len(self.shaders.len()) == mark.shaders
            && mark_len(self.specks.len()) == mark.specks
            && mark_len(self.missing.len()) == mark.missing
            && mark_len(self.hscrolls.len()) == mark.hscrolls
            && mark_len(self.entering_media.len()) == mark.entering_media
            && mark_len(self.exits.unseen.len()) == mark.unseen
            && mark_len(self.moving_masks.len()) == mark.moving_masks
            && mark_len(self.sprite_notes.len()) == mark.sprite_notes
            && mark_len(self.timer_events.len()) == mark.timer_events
            && mark_len(self.waves_shown.len()) == mark.waves_shown
            && mark_len(self.scrubbers.len()) == mark.scrubbers
            && mark_len(self.icons.len()) == mark.icons
            && self.swaps.table[mark.swaps as usize..].iter().all(|swap| swap.motion.is_none() && !swap.live)
            && self.guarded == mark.guarded
            && self.focused_field_seen == mark.focused_field_seen
            && self.is_pure_from(mark.cmd_first as usize);
        if !clean {
            self.breaks += 1;
            return None;
        }
        if row && self.commands.len() == mark.cmd_first as usize
            && self.loops.len() == mark.loops as usize && self.turn_origins.len() == mark.turn_origins as usize
            && self.swaps.table.len() == mark.swaps as usize && mark.naps == movers.naps.count()
        {
            self.retained_rows = mark.rows + 1;
        }
        let (verb_end, point_end) = self.traces.lens();
        let index = self.seen.len() as u32;
        self.seen.push(SceneSeen {
            rows: self.retained_rows - mark.rows,
            element,
            cmd_first: mark.cmd_first,
            cmd_end: self.commands.len() as u32,
            grad_first: mark.grad_first,
            grad_end: self.gradients.len() as u32,
            stop_first: mark.stop_first,
            stop_end: self.stops.len() as u32,
            dash_first: mark.dash_first,
            dash_end: self.dashes.len() as u32,
            path_first: mark.path_first,
            path_end: self.paths.len() as u32,
            verb_first: mark.verb_first,
            verb_end,
            point_first: mark.point_first,
            point_end,
            glass_first: mark.glass,
            glass_end: self.glass.len() as u32,
            mask_first: mark.mask_first,
            mask_end: self.masks.len() as u32,
            loop_first: mark.loops,
            loop_end: self.loops.len() as u32,
            turn_first: mark.turn_origins,
            turn_end: self.turn_origins.len() as u32,
            swap_first: mark.swaps,
            swap_end: self.swaps.table.len() as u32,
            nap_first: mark.naps,
            nap_end: movers.naps.count(),
            ink,
            content,
            view,
            place,
        });
        Some(index)
    }

    /// Takes back the commands from `at` on, with every record that reaches into them.
    pub(super) fn cut_commands(&mut self, at: u32) {
        self.commands.truncate(at as usize);
        while self.pin_groups.pop_if(|group| group.0 >= at as usize).is_some() {}
        while self.raised_switches.pop_if(|switch| switch.command + 1 >= at).is_some() {}
        self.pure = 0..0;
        if self.seen.last().is_some_and(|seen| seen.cmd_end > at) {
            let from = self.seen.partition_point(|seen| seen.cmd_end <= at);
            if self.seen[from..].iter().all(SceneSeen::empty) {
                for seen in &mut self.seen[from..] {
                    (seen.cmd_first, seen.cmd_end) = (at, at);
                }
            } else {
                self.seen.truncate(from);
            }
        }
        while self.exits.unseen.pop_if(|start| *start >= at as usize).is_some() {}
        while self.loops.pop_if(|known| known.0 >= at as usize).is_some() {}
        while self.fins.pop_if(|fins| fins.first + super::super::spinner::Fins::COUNT > at).is_some() {}
        while self.arcs.pop_if(|known| known.0 >= at as usize).is_some() {}
        while self.sweeps.pop_if(|known| known.1 > at as usize).is_some() {}
        while self.picture_turns.pop_if(|known| known.0 >= at as usize).is_some() {}
        while self.kept_ranges.pop_if(|kept| kept.first + kept.count > at).is_some() {}
    }

    pub(super) fn turn_over(&mut self, keeps: bool) {
        if keeps {
            std::mem::swap(&mut self.commands, &mut self.last.commands);
            std::mem::swap(&mut self.gradients, &mut self.last.gradients);
            std::mem::swap(&mut self.stops, &mut self.last.stops);
            std::mem::swap(&mut self.dashes, &mut self.last.dashes);
            std::mem::swap(&mut self.paths, &mut self.last.paths);
            std::mem::swap(&mut self.traces, &mut self.last.traces);
            std::mem::swap(&mut self.masks, &mut self.last.masks);
            std::mem::swap(&mut self.glass, &mut self.last.glass);
            std::mem::swap(&mut self.loops, &mut self.last.loops);
            std::mem::swap(&mut self.turn_origins, &mut self.last.turn_origins);
            std::mem::swap(&mut self.swaps.table, &mut self.last.swaps);
            std::mem::swap(&mut self.seen, &mut self.last.seen);
            std::mem::swap(&mut self.windows, &mut self.last.windows);
            self.last.rolling = self.rolling;
            self.last.coverage = self.coverage.take();
        } else {
            self.last.seen.clear();
        }
        self.windows.clear();
        self.clear();
    }

    pub(super) fn masked_window(&mut self, page: &PageLayout, e: u32, top: f64, bottom: f64) -> std::ops::Range<usize> {
        let rows = page.layout.tree.children(e);
        let shape = page.shape();
        let cuts = if self.keeps && let Some(cuts) = self.last.windows.get(&e)
            && cuts.shape == shape && cuts.below.end == rows.len()
            && cuts.fits(page, rows, top, bottom)
        {
            self.replayed_rows = self.replayed_rows.saturating_add(cuts.len());
            cuts.clone()
        } else {
            let window = page.in_view(e, [0., top, 0., bottom]);
            ClippedRows { shape, above: 0..window.start, below: window.end..rows.len() }
        };
        let visible = cuts.above.end..cuts.below.start;
        self.retained_rows += cuts.len();
        self.windows.insert(e, cuts);
        visible
    }

    pub(crate) fn repeat_rows(&mut self) {
        self.replayed_rows = self.replayed_rows.saturating_add(self.retained_rows);
        self.retained_rows += std::mem::take(&mut self.settling_rows);
    }

    pub fn has_rows(&self) -> bool {
        !self.seen.is_empty()
    }

    pub fn kept_commands(&self) -> usize {
        self.kept
    }

    pub fn turn(&self) -> u64 {
        self.turn
    }

    pub fn is_rolling(&self) -> bool { self.rolling.is_some() }

    pub fn scroll_coverage(&self, body: &std::ops::Range<usize>) -> Option<crate::model::Frame> {
        let (rows, coverage) = self.coverage.as_ref()?;
        (!rows.is_empty() && body.start <= rows.start && rows.end <= body.end
            && self.exits.samples.is_empty() && self.exits.slides.is_empty()).then_some(*coverage)
    }

    fn single_rows(&self) -> impl Iterator<Item = &SceneSeen> {
        self.seen.iter().filter(|row| row.rows == 1 && row.cmd_first < row.cmd_end)
    }

    pub fn recordable_rows(&self) -> impl Iterator<Item = std::ops::Range<u32>> + '_ {
        self.single_rows().map(|row| row.cmd_first..row.cmd_end)
    }

    pub fn row_candidates(&self, minimum: usize) -> impl Iterator<Item = (std::ops::Range<u32>, bool)> + '_ {
        self.single_rows().filter_map(move |row| {
            let range = row.cmd_first..row.cmd_end;
            let spans = range.len() >= minimum && self.commands[row.cmd_first as usize..row.cmd_end as usize].iter().any(|command| {
                let Step::Fill { shell, color } = command.step else { return false };
                color[3] == 1. && shell.frame.x == row.content[0] + row.view[0] && shell.frame.width == row.view[2] - row.view[0]
            });
            (spans || row.mask_first < row.mask_end).then_some((range, spans))
        })
    }

    pub fn kept_since(&self, turn: u64) -> &[KeptRange] {
        if turn.checked_add(1) == Some(self.turn) { &self.kept_ranges } else { &[] }
    }
}

#[inline(always)]
fn is_pure_shift(t: Affine) -> bool {
    t.a == 1.0 && t.b == 0.0 && t.c == 0.0 && t.d == 1.0
}

fn turn_blocks_move(page: &PageLayout, command: &Command) -> bool {
    let element = command.element;
    let distorted_step = match command.step {
        Step::Group { effect: Effect::Transform(t), .. } => !is_pure_shift(t),
        Step::Group { effect: Effect::Blur(_), .. } => false,
        _ => true,
    };
    let distorted_pose = page
        .poses
        .get(&element)
        .is_some_and(|pose| pose.is_distorted(page.layout.tree.n(element).has(bit::RTL)));
    distorted_step || distorted_pose || page.movers.moves_now(element)
}

pub(super) fn keep_scene_subtree(
    page: &mut PageLayout,
    e: u32,
    scope: &Scope<'_>,
    density: f64,
    content: [f64; 2],
    view: [f64; 4],
    place: [Place; 2],
    into: &mut Scene,
) -> Option<u32> {
    let seen = into.last.seen.get(page.reaches[e as usize].scene_seen as usize)?;
    if seen.element != e || seen.ink != scope.ink || (place[0] == Place::Clipped) != (seen.place[0] == Place::Clipped) {
        return None;
    }
    let dx = content[0] - seen.content[0];
    let dy = content[1] - seen.content[1];
    let fits = |axis: usize| place[axis] != Place::Across && place[axis] == seen.place[axis];
    let fits_x = fits(0) || view[0] == seen.view[0] && view[2] == seen.view[2];
    let fits_y = fits(1) || view[1] == seen.view[1] && view[3] == seen.view[3];
    if !fits_x || !fits_y { return None; }
    let seen = *seen;
    if seen.empty() {
        if seen.rows == 0 { return None; }
        let index = into.seen.len() as u32;
        let at = into.commands.len() as u32;
        into.seen.push(SceneSeen { cmd_first: at, cmd_end: at, content, view, place, ..seen });
        into.retained_rows += seen.rows;
        into.replayed_rows = into.replayed_rows.saturating_add(seen.rows);
        return Some(index);
    }
    if seen.cmd_first == seen.cmd_end && !page.movers.naps.goes_on() { return None; }
    let loops = seen.loop_first as usize..seen.loop_end as usize;
    let turns = &into.last.turn_origins[seen.turn_first as usize..seen.turn_end as usize];
    let moves = dx != 0.0 || dy != 0.0;
    if moves && !turns.is_empty()
        && (!is_pure_shift(scope.transform())
            || [dx, dy].iter().any(|by| (by * density).fract() != 0.0)
            || turns.iter().any(|&(at, _)| turn_blocks_move(page, &into.last.commands[at])))
        || !loops.is_empty()
            && into.last.loops[loops.clone()].iter().any(|(_, known, _)| page.movers.shows_exits || known.is_over(page.movers.time))
    {
        return None;
    }
    let cmd_count = (seen.cmd_end - seen.cmd_first) as usize;
    if into.commands.len() + cmd_count >= MAX_LAYERS {
        return None;
    }
    let cmd_base = into.commands.len() as u32;
    let grad_base = into.gradients.len() as u32;
    let stop_base = into.stops.len() as u32;
    let dash_base = into.dashes.len() as u32;
    let path_base = into.paths.len() as u32;
    let (verb_base, point_base) = into.traces.lens();
    let mask_base = into.masks.len() as u32;
    let last = &into.last;
    let glass_base = into.glass.len() as u32;
    if seen.glass_first < seen.glass_end {
        into.glass.extend(last.glass.get(seen.glass_first as usize..seen.glass_end as usize)?.iter().map(|&(mut range, glass)| {
            range.start = range.start - seen.cmd_first + cmd_base;
            (range, glass)
        }));
    }
    if seen.stop_first < seen.stop_end {
        into.stops.extend_from_slice(&last.stops[seen.stop_first as usize..seen.stop_end as usize]);
    }
    if seen.grad_first < seen.grad_end {
        into.gradients.extend(last.gradients[seen.grad_first as usize..seen.grad_end as usize].iter().map(|g| {
            let mut g = *g;
            g.stops.start = g.stops.start - seen.stop_first + stop_base;
            g
        }));
    }
    if seen.dash_first < seen.dash_end {
        into.dashes.extend_from_slice(&last.dashes[seen.dash_first as usize..seen.dash_end as usize]);
    }
    if seen.verb_first < seen.verb_end || seen.point_first < seen.point_end {
        into.traces.copy_from(
            &last.traces,
            seen.verb_first as usize..seen.verb_end as usize,
            seen.point_first as usize..seen.point_end as usize,
        );
    }
    if seen.path_first < seen.path_end {
        into.paths.extend(last.paths[seen.path_first as usize..seen.path_end as usize].iter().map(|p| match p {
            PathSource::Text(text) => PathSource::Text(text.clone()),
            &PathSource::Drawn { mut verbs, mut points, whole } => {
                verbs.start = verbs.start - seen.verb_first + verb_base;
                points.start = points.start - seen.point_first + point_base;
                PathSource::Drawn { verbs, points, whole }
            }
        }));
    }
    if seen.mask_first < seen.mask_end {
        into.masks.extend(last.masks[seen.mask_first as usize..seen.mask_end as usize].iter().cloned());
    }
    if into.commands.capacity() - into.commands.len() < cmd_count && into.commands.capacity() >= 256 {
        into.commands.reserve_exact(cmd_count.max(into.commands.capacity() / 4));
    }
    into.commands.extend_from_slice(&last.commands[seen.cmd_first as usize..seen.cmd_end as usize]);
    let reindex = cmd_base != seen.cmd_first
        || grad_base != seen.grad_first
        || dash_base != seen.dash_first
        || path_base != seen.path_first
        || mask_base != seen.mask_first;
    let renumbered = into.renumbered;
    if moves || reindex || renumbered {
        for command in &mut into.commands[cmd_base as usize..] {
            if renumbered {
                command.instance = page.instance_of(command.element);
            }
            match &mut command.step {
                Step::Shadow { shell, .. } | Step::Fill { shell, .. } => {
                    if moves {
                        shift_frame(&mut shell.frame, dx, dy);
                    }
                }
                Step::Shade { shell, gradient } => {
                    if moves {
                        shift_frame(&mut shell.frame, dx, dy);
                    }
                    *gradient = *gradient - seen.grad_first + grad_base;
                }
                Step::Border { shell, stroke } => {
                    if moves {
                        shift_frame(&mut shell.frame, dx, dy);
                    }
                    if stroke.dash.count > 0 {
                        stroke.dash.start = stroke.dash.start - seen.dash_first + dash_base;
                    }
                }
                Step::Path { path, frame, stroke, .. } => {
                    if moves {
                        shift_frame(frame, dx, dy);
                    }
                    *path = *path - seen.path_first + path_base;
                    if let Some(stroke) = stroke && stroke.dash.count > 0 {
                        stroke.dash.start = stroke.dash.start - seen.dash_first + dash_base;
                    }
                }
                Step::Content(op) => {
                    if moves {
                        shift_op(op, dx, dy);
                    }
                }
                Step::Control { frame, .. } => {
                    if moves {
                        shift_frame(frame, dx, dy);
                    }
                }
                Step::Group { effect, end } => {
                    *end = *end - seen.cmd_first + cmd_base;
                    match effect {
                        Effect::Clip(shell) => {
                            if moves {
                                shift_frame(&mut shell.frame, dx, dy);
                            }
                        }
                        Effect::Transform(turned) if moves && !is_pure_shift(*turned) => {
                            *turned = Affine::moved(-dx, -dy).then(*turned).then(Affine::moved(dx, dy));
                        }
                        Effect::Mask { bounds, stencil, operand, .. } => {
                            if moves {
                                shift_frame(bounds, dx, dy);
                            }
                            if *stencil != u32::MAX {
                                *stencil = *stencil - seen.cmd_first + cmd_base;
                            }
                            *operand = *operand - seen.mask_first + mask_base;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    let (loop_base, turn_base, swap_base) = (into.loops.len(), into.turn_origins.len(), into.swaps.table.len());
    let at = |command: usize| command - seen.cmd_first as usize + cmd_base as usize;
    if let Some((range, area)) = &into.last.coverage
        && !range.is_empty() && seen.cmd_first as usize <= range.start && range.end <= seen.cmd_end as usize
        && into.coverage.is_none() && page.scrollers.shows()
    {
        let mut clip = *area;
        shift_frame(&mut clip, dx, dy);
        into.coverage = Some((at(range.start)..at(range.end), clip));
        into.rolling = into.last.rolling.map(|(list, offset)| (list, offset - dy));
    }
    for (command, known, pivot) in &into.last.loops[loops] {
        let pivot = match into.last.commands[*command].step {
            Step::Group { effect: Effect::Transform(_), .. } => [pivot[0] + dx, pivot[1] + dy],
            _ => *pivot,
        };
        into.loops.push((at(*command), known.clone(), pivot));
    }
    into.turn_origins.extend(turns.iter().map(|&(command, [x, y])| (at(command), [x + dx, y + dy])));
    let nap_base = page.movers.naps.count();
    page.sleep_on(seen.nap_first, seen.nap_end);
    for swap in &into.last.swaps[seen.swap_first as usize..seen.swap_end as usize] {
        let mut swap = *swap;
        swap.range.start = at(swap.range.start as usize) as u32;
        shift_frame(&mut swap.shell.frame, dx, dy);
        if let Some((frame, _)) = &mut swap.snapshot {
            shift_frame(frame, dx, dy);
        }
        into.swaps.keep(page, swap, [dx, dy]);
    }
    let (verb_end, point_end) = into.traces.lens();
    into.kept += cmd_count;
    if cmd_count != 0 {
        into.kept_ranges.push(KeptRange { first: cmd_base, before: seen.cmd_first, count: cmd_count as u32 });
    }
    let index = into.seen.len() as u32;
    into.retained_rows += seen.rows;
    into.replayed_rows = into.replayed_rows.saturating_add(seen.rows);
    into.seen.push(SceneSeen {
        rows: seen.rows,
        element: e,
        cmd_first: cmd_base,
        cmd_end: into.commands.len() as u32,
        grad_first: grad_base,
        grad_end: into.gradients.len() as u32,
        stop_first: stop_base,
        stop_end: into.stops.len() as u32,
        dash_first: dash_base,
        dash_end: into.dashes.len() as u32,
        path_first: path_base,
        path_end: into.paths.len() as u32,
        verb_first: verb_base,
        verb_end,
        point_first: point_base,
        point_end,
        glass_first: glass_base,
        glass_end: into.glass.len() as u32,
        mask_first: mask_base,
        mask_end: into.masks.len() as u32,
        loop_first: loop_base as u32,
        loop_end: into.loops.len() as u32,
        turn_first: turn_base as u32,
        turn_end: into.turn_origins.len() as u32,
        swap_first: swap_base as u32,
        swap_end: into.swaps.table.len() as u32,
        nap_first: nap_base,
        nap_end: page.movers.naps.count(),
        ink: scope.ink,
        content,
        view,
        place,
    });
    Some(index)
}
