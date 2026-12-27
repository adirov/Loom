use super::{Affine, Batch, Canvas, Effect, Frame, GlassStyle, Painter, Step, placed, stage};
use crate::desktop::{glass, window};
use loom_render::scene_lens::{Panel, group_program};

impl Painter<'_> {
    pub(super) fn group_glass(&mut self, batch: &mut Batch<'_>, canvas: Canvas, at: usize) {
        if self.scene.glass_groups.is_empty() || self.joined.last().is_some_and(|last| *last >= at)
        {
            return;
        }
        let Ok(index) = self
            .scene
            .glass_groups
            .binary_search_by_key(&(at as u32), |(range, _)| range.start)
        else {
            return;
        };
        let (range, spacing) = self.scene.glass_groups[index];
        let Some(limit) = at
            .checked_add(range.count as usize)
            .filter(|last| *last <= self.scene.commands.len())
        else {
            return;
        };
        if spacing <= 0.
            || !batch.effects
            || !self.scene.allows_lenses()
            || canvas.flat
            || !glass::loom_glass_supported()
            || std::env::var_os("LOOM_GLASS").is_some_and(|v| v == "flat")
        {
            return;
        }
        let Some((size, _)) = self.frame.display.surface() else {
            return;
        };
        let mut panels = Vec::new();
        let mut members = Vec::new();
        let mut transforms: Vec<(usize, Affine)> = Vec::new();
        let mut common: Option<GlassStyle> = None;
        let mut cursor = at;
        while cursor < limit {
            while transforms.last().is_some_and(|(last, _)| *last <= cursor) {
                transforms.pop();
            }
            let t = transforms.last().map_or(canvas.t, |v| v.1);
            let Some(command) = self.scene.commands.get(cursor) else {
                return;
            };
            if let Step::Group {
                effect: Effect::Transform(transform),
                end,
            } = command.step
            {
                if end as usize <= cursor || end as usize > limit {
                    return;
                }
                transforms.push((end as usize, placed(transform).then(t)));
                cursor += 1;
                continue;
            }
            let Ok(i) = self
                .scene
                .glass
                .binary_search_by_key(&(cursor as u32), |(range, _)| range.start)
            else {
                if matches!(command.step, Step::Group { .. }) {
                    return;
                }
                cursor += 1;
                continue;
            };
            let (range, style) = self.scene.glass[i];
            if !style.lens
                || style.baked
                || style.clip
                || !t.straight()
                || t.a != t.d
                || t.a <= 0.
                || range.count == 0
                || common.is_some_and(|s| {
                    s.clear != style.clear || s.dark != style.dark || s.tint != style.tint
                })
            {
                return;
            }
            let Some(last) = cursor
                .checked_add(range.count as usize)
                .filter(|v| *v <= limit)
            else {
                return;
            };
            let Some(slice) = self.scene.commands.get(cursor..last) else {
                return;
            };
            let Some(panel) = slice
                .iter()
                .enumerate()
                .find_map(|(offset, c)| match c.step {
                    Step::Fill { shell, .. } => Some(Panel {
                        frame: t.bounds(shell.frame),
                        radius: shell.radii[0] * t.magnitude(),
                        path: None,
                    }),
                    Step::Path { frame, path, .. } => Some(Panel {
                        frame: t.bounds(self.anchors.frame(cursor + offset, frame)),
                        radius: 0.,
                        path: Some(self.scene.paths.get(path as usize)?.text()?.as_ref()),
                    }),
                    _ => None,
                })
            else {
                return;
            };
            panels.push(panel);
            members.push((cursor..last, t));
            common.get_or_insert(style);
            cursor = last;
        }
        let Some(style) = common else { return };
        let tint = if style.clear {
            style.tint
        } else {
            self.scene.glass_tint(style)
        };
        let viewport = Frame {
            width: size.width,
            height: size.height,
            ..Default::default()
        };
        let Some(bytes) = group_program(
            style,
            tint,
            &panels,
            spacing,
            viewport,
            stage(|s| f64::from(s.scale)),
            window::loom_host_active(),
            canvas.alpha,
        ) else {
            return;
        };
        if glass::loom_glass(bytes.as_slice().into()) {
            if batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty() {
                for (range, t) in &members {
                    if let Some((lens, _)) = self.single_lens(*t, canvas.alpha, t.a, range.clone(), style) {
                        batch.joined.push((range.start, std::rc::Rc::new(lens)));
                    }
                }
            }
            self.joined = members.into_iter().map(|(range, _)| range.start).collect();
        }
    }
}
