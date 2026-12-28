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
        let mut count = 0usize;
        let mut panels = std::array::from_fn::<_, 16, _>(|_| Panel {
            frame: Frame::default(),
            radius: 0.,
            path: None,
        });
        let mut boxes = [glass::LensBox { frame: [0; 4], radius: 0 }; 16];
        let mut paths = [None; 16];
        let mut members = [(0usize, 0usize, Affine::IDENTITY); 16];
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
            if count >= panels.len() {
                return;
            }
            boxes[count] = glass::LensBox {
                frame: [panel.frame.x, panel.frame.y, panel.frame.width, panel.frame.height]
                    .map(f64::to_bits),
                radius: panel.radius.to_bits(),
            };
            paths[count] = panel.path;
            panels[count] = panel;
            members[count] = (cursor, last, t);
            count += 1;
            common.get_or_insert(style);
            cursor = last;
        }
        let Some(style) = common.filter(|_| count >= 2) else { return };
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
        let scale = stage(|s| f64::from(s.scale));
        let active = window::loom_host_active();
        let head = glass::LensHead {
            flags: glass::lens_flags(style.dark, style.clear, false, active),
            tint: tint.map(|c| c.map(f64::to_bits)),
            viewport: [viewport.width.to_bits(), viewport.height.to_bits()],
            scale: scale.to_bits(),
            zoom: 1_f64.to_bits(),
            alpha: canvas.alpha.to_bits(),
            spacing: Some(spacing.to_bits()),
        };
        let Some(resolved) = glass::resolve_lens(head, &boxes[..count], &paths[..count], || {
            group_program(
                style,
                tint,
                &panels[..count],
                spacing,
                viewport,
                scale,
                active,
                canvas.alpha,
            )
        }) else {
            return;
        };
        super::host::glass(resolved);
        if batch.hosted_depth == 0 && !self.scene.exits.sources.is_empty() {
            for &(start, end, t) in &members[..count] {
                if let Some((lens, _)) = self.single_lens(t, canvas.alpha, t.a, start..end, style) {
                    batch.joined.push((start, std::rc::Rc::new(lens)));
                }
            }
        }
        self.joined.clear();
        self.joined.extend(members[..count].iter().map(|&(start, _, _)| start));
    }
}
