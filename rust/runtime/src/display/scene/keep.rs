use super::{Command, Effect, Scene, SceneGradient, Scope, Step};
use crate::display::KeptRange;
use crate::display::list::{MAX_LAYERS, Op};
use crate::display::mask::MaskOperand;
use crate::display::outline::{PathSource, Traces};
use crate::display::theme::{Ink, Rgba};
use crate::layout::page::PageLayout;
use crate::model::Frame;

#[derive(Clone, Copy)]
pub(super) struct SceneSeen {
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
    pub ink: Ink,
    pub origin: [f64; 2],
    pub view: [f64; 4],
    pub inside: [bool; 2],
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
    pub seen: Vec<SceneSeen>,
}

#[derive(Clone, Copy)]
pub(super) struct Mark {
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
    pub filters: usize,
    pub matrices: usize,
    pub glass_groups: usize,
    pub glass: usize,
    pub tabs: usize,
    pub pixels: usize,
    pub patterns: usize,
    pub arts: usize,
    pub letters: usize,
    pub shaders: usize,
    pub specks: usize,
    pub missing: usize,
    pub hscrolls: usize,
    pub turn_origins: usize,
    pub loops: usize,
    pub entering_media: usize,
    pub unseen: usize,
    pub moving_masks: usize,
    pub sprite_notes: usize,
    pub timer_events: usize,
    pub waves_shown: usize,
    pub scrubbers: usize,
    pub icons: usize,
    pub swaps: usize,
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

impl Scene {
    pub(super) fn snapshot_mark(&self) -> Mark {
        let (verb_first, point_first) = self.traces.lens();
        Mark {
            breaks: self.breaks,
            wake: self.wake,
            cmd_first: self.commands.len() as u32,
            grad_first: self.gradients.len() as u32,
            stop_first: self.stops.len() as u32,
            dash_first: self.dashes.len() as u32,
            path_first: self.paths.len() as u32,
            verb_first,
            point_first,
            mask_first: self.masks.len() as u32,
            filters: self.filters.len(),
            matrices: self.matrices.len(),
            glass_groups: self.glass_groups.len(),
            glass: self.glass.len(),
            tabs: self.tabs.len(),
            pixels: self.pixels.len(),
            patterns: self.patterns.len(),
            arts: self.arts.len(),
            letters: self.letters.len(),
            shaders: self.shaders.len(),
            specks: self.specks.len(),
            missing: self.missing.len(),
            hscrolls: self.hscrolls.len(),
            turn_origins: self.turn_origins.len(),
            loops: self.loops.len(),
            entering_media: self.entering_media.len(),
            unseen: self.exits.unseen.len(),
            moving_masks: self.moving_masks.len(),
            sprite_notes: self.sprite_notes.len(),
            timer_events: self.timer_events.len(),
            waves_shown: self.waves_shown.len(),
            scrubbers: self.scrubbers.len(),
            icons: self.icons.len(),
            swaps: self.swaps.table.len(),
            guarded: self.guarded,
            focused_field_seen: self.focused_field_seen,
        }
    }

    pub(super) fn finish_mark(
        &mut self,
        element: u32,
        mark: Mark,
        ink: Ink,
        origin: [f64; 2],
        view: [f64; 4],
        inside: [bool; 2],
    ) -> Option<u32> {
        if self.overflow || self.breaks != mark.breaks {
            return None;
        }
        let clean = self.wake == mark.wake
            && self.filters.len() == mark.filters
            && self.matrices.len() == mark.matrices
            && self.glass_groups.len() == mark.glass_groups
            && self.glass.len() == mark.glass
            && self.tabs.len() == mark.tabs
            && self.pixels.len() == mark.pixels
            && self.patterns.len() == mark.patterns
            && self.arts.len() == mark.arts
            && self.letters.len() == mark.letters
            && self.shaders.len() == mark.shaders
            && self.specks.len() == mark.specks
            && self.missing.len() == mark.missing
            && self.hscrolls.len() == mark.hscrolls
            && self.turn_origins.len() == mark.turn_origins
            && self.loops.len() == mark.loops
            && self.entering_media.len() == mark.entering_media
            && self.exits.unseen.len() == mark.unseen
            && self.moving_masks.len() == mark.moving_masks
            && self.sprite_notes.len() == mark.sprite_notes
            && self.timer_events.len() == mark.timer_events
            && self.waves_shown.len() == mark.waves_shown
            && self.scrubbers.len() == mark.scrubbers
            && self.icons.len() == mark.icons
            && self.swaps.table.len() == mark.swaps
            && self.guarded == mark.guarded
            && self.focused_field_seen == mark.focused_field_seen
            && self.commands[mark.cmd_first as usize..].iter().all(|c| is_pure_step(&c.step));
        if !clean {
            self.breaks += 1;
            return None;
        }
        let (verb_end, point_end) = self.traces.lens();
        let index = self.seen.len() as u32;
        self.seen.push(SceneSeen {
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
            mask_first: mark.mask_first,
            mask_end: self.masks.len() as u32,
            ink,
            origin,
            view,
            inside,
        });
        Some(index)
    }

    /// Takes back the commands from `at` on, with every record that reaches into them.
    pub(super) fn cut_commands(&mut self, at: u32) {
        self.commands.truncate(at as usize);
        while self.seen.pop_if(|seen| seen.cmd_end > at).is_some() {}
        while self.exits.unseen.pop_if(|start| *start >= at as usize).is_some() {}
        while self.loops.pop_if(|known| known.0 >= at as usize).is_some() {}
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
            std::mem::swap(&mut self.seen, &mut self.last.seen);
        } else {
            self.last.seen.clear();
        }
        self.clear();
    }

    pub fn kept_commands(&self) -> usize {
        self.kept
    }

    pub fn turn(&self) -> u64 {
        self.turn
    }

    pub fn kept_since(&self, turn: u64) -> &[KeptRange] {
        if turn.checked_add(1) == Some(self.turn) { &self.kept_ranges } else { &[] }
    }
}

pub(super) fn keep_scene_subtree(
    page: &PageLayout,
    e: u32,
    scope: &Scope<'_>,
    view: [f64; 4],
    inside: [bool; 2],
    into: &mut Scene,
) -> Option<u32> {
    let seen = *into.last.seen.get(page.reaches[e as usize].scene_seen as usize)?;
    if seen.element != e || seen.ink != scope.ink {
        return None;
    }
    let dx = scope.origin[0] - seen.origin[0];
    let dy = scope.origin[1] - seen.origin[1];
    let fits_x = inside[0] && seen.inside[0] || dx == 0.0 && view[0] == seen.view[0] && view[2] == seen.view[2];
    let fits_y = inside[1] && seen.inside[1] || dy == 0.0 && view[1] == seen.view[1] && view[3] == seen.view[3];
    if !fits_x || !fits_y {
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
    let moves = dx != 0.0 || dy != 0.0;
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
    let (verb_end, point_end) = into.traces.lens();
    into.kept += cmd_count;
    into.kept_ranges.push(KeptRange { first: cmd_base, before: seen.cmd_first, count: cmd_count as u32 });
    let index = into.seen.len() as u32;
    into.seen.push(SceneSeen {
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
        mask_first: mask_base,
        mask_end: into.masks.len() as u32,
        ink: scope.ink,
        origin: scope.origin,
        view,
        inside,
    });
    Some(index)
}
