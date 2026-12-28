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
    pub dashes: Vec<f32>,
}

impl ScenePaths {
    pub(super) fn push_path(
        &mut self,
        verbs: &[u8],
        points: &[f32],
        dashes: &[f32],
        transform: Affine,
        mut style: PathStyle,
        color: u32,
    ) -> Result<Command, Error> {
        if self.verbs.len() + verbs.len() > 1 << 20
            || self.coordinates.len() + points.len() > 6 << 20
            || self.dashes.len() + dashes.len() > 1 << 20
        {
            return Err(Error::Limit);
        }
        let verb_range = TableRange {
            start: self.verbs.len() as u32,
            count: verbs.len() as u32,
        };
        let coordinates = TableRange {
            start: self.coordinates.len() as u32,
            count: points.len() as u32,
        };
        if let PathStyle::Stroke { dash, .. } = &mut style {
            *dash = TableRange {
                start: self.dashes.len() as u32,
                count: dashes.len() as u32,
            };
            self.dashes.extend_from_slice(dashes);
        }
        self.verbs.extend_from_slice(verbs);
        self.coordinates.extend_from_slice(points);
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

    pub(super) fn fit_transform(
        verbs: &[u8],
        points: &[f32],
        frame: Frame,
        fits: bool,
    ) -> Result<Affine, Error> {
        let mut transform = Affine {
            tx: frame.x,
            ty: frame.y,
            ..Affine::IDENTITY
        };
        if fits
            && let Some(b) = crate::extent::path_bounds(verbs, points, Affine::IDENTITY, true)?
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
        Ok(transform)
    }

    fn stencil(
        &mut self,
        mask: &MaskOperand,
        bounds: Frame,
        layers: &mut Vec<Layer>,
    ) -> Result<Vec<Command>, Error> {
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
        if outline.is_empty() {
            return Ok(vec![self.path_with_trim(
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
            )?]);
        }
        let widths = if !*even_odd {
            outline.clone()
        } else {
            let mut sorted = outline.clone();
            sorted.sort_by(|a, b| b.total_cmp(a));
            let mut rings = Vec::with_capacity(sorted.len());
            for width in sorted {
                if rings.last() == Some(&width) {
                    rings.pop();
                } else {
                    rings.push(width);
                }
            }
            rings
        };
        let Some(&first) = widths.first() else {
            return Ok(Vec::new());
        };
        let style = |width: f64| PathStyle::Stroke {
            width: width as f32,
            cap: *cap as u32,
            join: *join as u32,
            miter: 10.,
            dash: TableRange::default(),
        };
        let first_cmd = self.path_with_trim(
            Outline::Text(data),
            bounds,
            false,
            style(first),
            u32::MAX,
            *trim,
        )?;
        let Command::Path(base_index) = first_cmd else {
            return Err(Error::Index);
        };
        let base = *self.paths.get(base_index as usize).ok_or(Error::Index)?;
        let mut out = Vec::with_capacity(widths.len() * if *even_odd { 2 } else { 1 });
        out.push(first_cmd);
        for (index, &width) in widths.iter().enumerate().skip(1) {
            let path_index = self.paths.len() as u32;
            self.paths.push(Path {
                style: style(width),
                ..base
            });
            let cmd = Command::Path(path_index);
            if *even_odd && index % 2 == 1 {
                let layer_index = layers.len() as u32;
                layers.push(Layer::Cut {
                    bounds,
                    mode: crate::list::Cutout::DestinationOut,
                });
                out.push(Command::Group {
                    layer: layer_index,
                    children: 1,
                });
            }
            out.push(cmd);
        }
        Ok(out)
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
        let transform = Self::fit_transform(&parsed.verbs, &points, frame, fits)?;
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
        self.push_path(&verbs, &points, &[], transform, style, color)
    }

    pub fn apply(
        &mut self,
        scene: &Scene,
        commands: &mut Vec<Command>,
        layers: &mut Vec<Layer>,
        preceding: &[(usize, Command)],
        following: &[(usize, Command)],
        extra_stencils: &[(usize, Vec<Command>)],
    ) -> Result<(), Error> {
        struct Group {
            end: usize,
            header: usize,
            split: Option<usize>,
            stencil: Vec<Command>,
        }
        let has_preceding = !preceding.is_empty();
        let mut preceding = preceding.iter().peekable();
        let mut following = following.iter().peekable();
        let mut extra_stencils = extra_stencils.iter().peekable();
        let mut stack = Vec::<Group>::new();
        let mut offsets = Vec::with_capacity(commands.len());
        let input = std::mem::take(commands);
        for at in 0..=input.len() {
            while stack.last().is_some_and(|group| group.end == at) {
                let group = stack.pop().ok_or(Error::Group)?;
                let after_body = commands.len();
                commands.extend(group.stencil);
                let count = commands.len() - group.header - 1;
                let Command::Group { layer, children } = &mut commands[group.header] else {
                    return Err(Error::Group);
                };
                *children = count as u32;
                if let Layer::Mask { content, .. } | Layer::Strips { content } = &mut layers[*layer as usize] {
                    let split = match group.split {
                        Some(i) if i != at => *offsets.get(i).ok_or(Error::Group)?,
                        _ => after_body,
                    };
                    *content = split.checked_sub(group.header + 1).ok_or(Error::Group)? as u32;
                }
            }
            let Some(&command) = input.get(at) else { break };
            if has_preceding {
                while let Some(&(_, before)) = preceding.next_if(|(index, _)| *index == at) {
                    commands.push(before);
                }
            }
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
                    stencil: Vec::new(),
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
                            group.stencil = self.stencil(
                                scene.masks.get(operand as usize).ok_or(Error::Index)?,
                                bounds,
                                layers,
                            )?;
                        }
                        MaskKind::Content => group.split = Some(stencil as usize),
                        _ => (),
                    }
                }
                if let Some((_, stencil)) = extra_stencils.next_if(|(index, _)| *index == at) {
                    group.stencil = stencil.clone();
                }
                stack.push(group);
            }
            commands.push(command);
            while let Some(&(_, next)) = following.next_if(|(index, _)| *index == at) {
                commands.push(next);
            }
        }
        if commands.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        Ok(())
    }
}
