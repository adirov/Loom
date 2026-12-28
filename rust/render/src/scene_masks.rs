use crate::{
    Frame, TableRange,
    geometry::Affine,
    list::{Command, Error, Layer, MAX_COMMANDS, MAX_GROUP_DEPTH, Path, PathStyle},
};
use loom_runtime::display::{Effect, MaskOperand, Outline, Scene, Step};

#[derive(Default)]
pub(super) struct ScenePaths {
    pub paths: Vec<Path>,
    pub verbs: Vec<u8>,
    pub coordinates: Vec<f32>,
}

impl ScenePaths {
    fn stencil(&mut self, mask: &MaskOperand, bounds: Frame) -> Result<Command, Error> {
        let MaskOperand::Path {
            data,
            outline,
            stroke,
            trim,
            cap,
            join,
            even_odd,
        } = mask
        else {
            return Err(Error::Effect);
        };
        if !outline.is_empty() {
            return Err(Error::Effect);
        }
        self.path_with_trim(
            Outline::Text(data),
            bounds,
            false,
            if *stroke > 0. || trim.is_some() {
                PathStyle::Stroke {
                    width: *stroke as f32,
                    cap: *cap as u32,
                    join: *join as u32,
                    miter: 10.,
                    dash: TableRange::default(),
                }
            } else {
                PathStyle::Fill {
                    even_odd: *even_odd,
                }
            },
            u32::MAX,
            *trim,
        )
    }

    pub fn baked_rim(
        &mut self,
        panel: crate::list::BoxShape,
        stops: TableRange,
    ) -> Result<Command, Error> {
        let verb_start = self.verbs.len();
        let coord_start = self.coordinates.len();
        crate::glass::rounded_contour(panel, 0.5, |verb, coords| {
            self.verbs.push(verb);
            self.coordinates.extend(coords.iter().map(|&v| v as f32));
        });
        if self.verbs.len() > 1 << 20 || self.coordinates.len() > 6 << 20 {
            return Err(Error::Limit);
        }
        let index = self.paths.len() as u32;
        self.paths.push(Path {
            verbs: TableRange {
                start: verb_start as u32,
                count: (self.verbs.len() - verb_start) as u32,
            },
            coordinates: TableRange {
                start: coord_start as u32,
                count: (self.coordinates.len() - coord_start) as u32,
            },
            transform: Affine::IDENTITY,
            style: PathStyle::Stroke {
                width: 1.,
                miter: 4.,
                cap: 0,
                join: 0,
                dash: TableRange::default(),
            },
            color: 0,
            gradient: Some(crate::list::Gradient { angle: 180., stops }),
        });
        Ok(Command::Path(index))
    }

    pub fn path(
        &mut self,
        data: Outline<'_>,
        frame: Frame,
        fits: bool,
        style: PathStyle,
        color: u32,
    ) -> Result<Command, Error> {
        self.path_with_trim(data, frame, fits, style, color, None)
    }

    fn path_with_trim(
        &mut self,
        data: Outline<'_>,
        frame: Frame,
        fits: bool,
        style: PathStyle,
        color: u32,
        trim: Option<[f64; 2]>,
    ) -> Result<Command, Error> {
        let parsed = super::scene_strokes::path_prefix(data).ok_or(Error::Limit)?;
        let points: Vec<f32> = parsed
            .points
            .into_iter()
            .flatten()
            .map(|v| v as f32)
            .collect();
        let (verbs, points) = if let Some([start, end]) = trim {
            use crate::stroke::{Stroke, StrokeOutlines, Trim};
            let mut part = Stroke::default();
            StrokeOutlines::with_cached(|outlines| {
                outlines.trace(
                    &parsed.verbs,
                    &points,
                    Trim {
                        start,
                        end,
                        ..Default::default()
                    },
                    &mut part,
                )
            })?;
            (part.verbs, part.points)
        } else {
            (parsed.verbs, points)
        };
        if self.verbs.len() + verbs.len() > 1 << 20
            || self.coordinates.len() + points.len() > 6 << 20
        {
            return Err(Error::Limit);
        }
        let mut transform = Affine {
            tx: frame.x,
            ty: frame.y,
            ..Affine::IDENTITY
        };
        if fits
            && let Some(b) =
                crate::extent::path_bounds(&verbs, &points, Affine::IDENTITY, true)?
        {
            use loom_vectors::geometry::{Rect, Transform};
            let fit = Transform::fit(
                Rect {
                    x: b.x,
                    y: b.y,
                    width: b.width,
                    height: b.height,
                },
                frame.width,
                frame.height,
            );
            transform.a = fit.a;
            transform.d = fit.d;
            transform.tx += fit.tx;
            transform.ty += fit.ty;
        }
        let verb_range = TableRange {
            start: self.verbs.len() as u32,
            count: verbs.len() as u32,
        };
        let coordinates = TableRange {
            start: self.coordinates.len() as u32,
            count: points.len() as u32,
        };
        self.verbs.extend(verbs);
        self.coordinates.extend(points);
        let index = self.paths.len() as u32;
        self.paths.push(Path {
            verbs: verb_range,
            coordinates,
            transform,
            style,
            color,
            gradient: None,
        });
        Ok(Command::Path(index))
    }

    pub fn apply(
        &mut self,
        scene: &Scene,
        commands: &mut Vec<Command>,
        layers: &mut [Layer],
        following: &[(usize, Command)],
    ) -> Result<(), Error> {
        struct Group {
            end: usize,
            header: usize,
            split: Option<usize>,
            stencil: Option<Command>,
        }
        let mut following = following.iter().peekable();
        let mut stack = Vec::<Group>::new();
        let mut offsets = Vec::with_capacity(commands.len());
        let input = std::mem::take(commands);
        for at in 0..=input.len() {
            while stack.last().is_some_and(|group| group.end == at) {
                let group = stack.pop().ok_or(Error::Group)?;
                let after_body = commands.len();
                if let Some(stencil) = group.stencil {
                    commands.push(stencil);
                }
                let count = commands.len() - group.header - 1;
                let Command::Group { layer, children } = &mut commands[group.header] else {
                    return Err(Error::Group);
                };
                *children = count as u32;
                if let Layer::Mask { content, .. } = &mut layers[*layer as usize] {
                    let split = match group.split {
                        Some(i) if i != at => *offsets.get(i).ok_or(Error::Group)?,
                        _ => after_body,
                    };
                    *content = split.checked_sub(group.header + 1).ok_or(Error::Group)? as u32;
                }
            }
            let Some(&command) = input.get(at) else { break };
            offsets.push(commands.len());
            if let Step::Group { effect, end } = scene.commands[at].step {
                let end = end as usize;
                if stack.len() >= MAX_GROUP_DEPTH
                    || end <= at
                    || end > stack.last().map_or(input.len(), |g| g.end)
                {
                    return Err(Error::Group);
                }
                let mut group = Group {
                    end,
                    header: commands.len(),
                    split: None,
                    stencil: None,
                };
                if let Effect::Mask {
                    operand,
                    bounds,
                    kind,
                    stencil,
                } = effect
                {
                    use loom_runtime::display::MaskKind;
                    match kind {
                        MaskKind::Path => {
                            group.stencil = Some(self.stencil(
                                scene.masks.get(operand as usize).ok_or(Error::Index)?,
                                bounds,
                            )?)
                        }
                        MaskKind::Content => group.split = Some(stencil as usize),
                        _ => (),
                    }
                }
                stack.push(group);
            }
            commands.push(command);
            if let Some(&(_, next)) = following.next_if(|(index, _)| *index == at) {
                commands.push(next);
            }
        }
        if commands.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        Ok(())
    }
}
