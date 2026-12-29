use crate::{
    Frame, TableRange,
    geometry::Affine,
    list::{ColorStop, Command, DisplayList, Error, Layer, MAX_COMMANDS, Path, PathStyle, Trust, frame_ok},
    runtime::{Rgba, packed},
};
pub use crate::path::coordinate_count;
pub use loom_runtime::display::VectorStroke;
pub use loom_runtime::document::{
    Picture as VectorPicture, VectorClip, VectorLimits, VectorNode, VectorPaint,
};
pub use loom_vectors::{
    effect_pixels,
    geometry::Transform as VectorTransform,
    vector::Gradient as VectorGradient,
    vector_effect::{VectorEffect, VectorEffectBudget, VectorShadow},
};

#[derive(Default)]
pub struct VectorDrawing<'a> {
    verbs: std::borrow::Cow<'a, [u8]>,
    coordinates: Vec<f32>,
    dashes: Vec<f32>,
    patterns: Vec<f64>,
    phase: f64,
    offsets: std::collections::BTreeMap<usize, f64>,
    layers: Vec<crate::list::Layer>,
    stops: Vec<ColorStop>,
    paths: Vec<Path>,
    commands: Vec<Command>,
}

pub fn fit(source: &VectorPicture<'_>, frame: Frame) -> Affine {
    let [x, y, w, h] = source.view_box.map(f64::from);
    let (mut sx, mut sy) = (frame.width / w, frame.height / h);
    let (mut dx, mut dy) = (0., 0.);
    if source.align != 0 {
        let k = if source.is_slice {
            sx.max(sy)
        } else {
            sx.min(sy)
        };
        sx = k;
        sy = k;
        dx = (frame.width - w * k) * f64::from((source.align - 1) % 3) / 2.;
        dy = (frame.height - h * k) * f64::from((source.align - 1) / 3) / 2.;
    }
    Affine {
        a: sx,
        d: sy,
        tx: dx - x * sx,
        ty: dy - y * sy,
        ..Affine::IDENTITY
    }
    .then(Affine {
        tx: frame.x,
        ty: frame.y,
        ..Affine::IDENTITY
    })
}

pub fn affine(source: &VectorPicture<'_>, index: i32) -> Affine {
    let t = source.transform(index);
    Affine {
        a: t.a,
        b: t.b,
        c: t.c,
        d: t.d,
        tx: t.tx,
        ty: t.ty,
    }
}

fn unit(transform: Affine) -> f64 {
    let scale = transform.magnitude();
    if scale > 0. { 1. / scale } else { 1. }
}

mod area;
pub use area::{effect_transform, node_verbs_points, painted_area, union_frame};
mod brush;
pub(crate) use brush::{Shade, Shades};
mod clip;
mod overlap;

#[derive(Default)]
struct Groups {
    clip: Option<usize>,
    opacity: Option<usize>,
    stencil: std::ops::Range<u32>,
}

impl Groups {
    fn close(self, commands: &mut Vec<Command>, layers: &mut [Layer]) -> Result<(), Error> {
        for index in [self.opacity, self.clip].into_iter().flatten() {
            let count = commands.len() - index - 1;
            let Command::Group { layer, children } = &mut commands[index] else {
                return Err(Error::Group);
            };
            *children = count as u32;
            if let Layer::Mask { content, .. } = &mut layers[*layer as usize] {
                *content = *children;
                *children += self.stencil.len() as u32;
                commands.extend(self.stencil.clone().map(Command::Path));
            }
        }
        Ok(())
    }
}

impl<'a> VectorDrawing<'a> {
    pub fn from_op(
        pictures: &'a [VectorPicture<'_>],
        op: crate::runtime::Op,
        trust: Trust,
    ) -> Result<Self, Error> {
        Self::stroked(pictures, op, trust, VectorStroke::default())
    }

    pub fn stroked(
        pictures: &'a [VectorPicture<'_>],
        op: crate::runtime::Op,
        trust: Trust,
        stroke: VectorStroke<'_>,
    ) -> Result<Self, Error> {
        let crate::runtime::Op::Vector {
            frame,
            picture,
            color,
            tint,
        } = op
        else {
            return Err(Error::Resource);
        };
        let picture = pictures.get(picture as usize).ok_or(Error::Index)?;
        let mut drawing = Self::plan(picture, frame, color, tint, trust, stroke, None)?;
        drawing.trim_strokes(stroke.trim.unwrap_or([0., 1.]))?;
        Ok(drawing)
    }

    pub fn new(
        source: &'a VectorPicture<'_>,
        frame: Frame,
        current: Rgba,
        tint: Option<Rgba>,
        trust: Trust,
    ) -> Result<Self, Error> {
        Self::plan(
            source,
            frame,
            current,
            tint,
            trust,
            VectorStroke::default(),
            None,
        )
    }

    pub(crate) fn plan(
        source: &'a VectorPicture<'_>,
        frame: Frame,
        current: Rgba,
        tint: Option<Rgba>,
        trust: Trust,
        own: VectorStroke<'_>,
        mut shades: Option<&mut Shades<'a>>,
    ) -> Result<Self, Error> {
        source
            .validate(match trust {
                Trust::Untrusted => &VectorLimits::UNTRUSTED,
                Trust::User | Trust::App => &VectorLimits::APP,
            })
            .map_err(|_| Error::Geometry)?;
        if !frame_ok(frame) {
            return Err(Error::Geometry);
        }
        if frame.width <= 0. || frame.height <= 0. || tint.is_some_and(|t| packed(t, 1.) & 255 == 0)
        {
            return Ok(Self::default());
        }
        let mut result = Self {
            verbs: std::borrow::Cow::Borrowed(&source.verbs),
            coordinates: source.points.iter().collect(),
            paths: Vec::with_capacity(source.nodes.len()),
            commands: Vec::with_capacity(source.nodes.len()),
            phase: own.phase,
            ..Default::default()
        };
        let mut clips = clip::Clips::new(source, &result.coordinates);
        let mut areas = overlap::Areas::default();
        let mut stack = vec![(source.nodes.len(), fit(source, frame), 1., Groups::default())];
        let mut i = 0;
        loop {
            while stack.last().is_some_and(|&(end, ..)| end == i) {
                if let Some((_, _, _, groups)) = stack.pop() {
                    groups.close(&mut result.commands, &mut result.layers)?;
                }
            }
            if i == source.nodes.len() {
                break;
            }
            let &(_, parent, mut opacity, _) = stack.last().ok_or(Error::Group)?;
            let mut node = source.nodes[i];
            let mut next = i + 1;
            let mut transform = affine(source, node.transform).then(parent);
            let mut groups = Groups::default();
            if node.clip >= 0 {
                match clips.plan(i, transform, tint.is_some())? {
                    clip::Plan::Empty => {
                        i = node.end as usize;
                        continue;
                    }
                    clip::Plan::Rect(bounds) => {
                        groups.clip = Some(result.commands.len());
                        result.commands.push(Command::Group {
                            layer: result.layers.len() as u32,
                            children: 0,
                        });
                        result.layers.push(crate::list::Layer::Clip(bounds));
                    }
                    clip::Plan::Mask { placement, outlines, bounds } => {
                        shades.as_deref_mut().ok_or(Error::Effect)?.reserve_mask(bounds)?;
                        if result.paths.len() + outlines.len() > MAX_COMMANDS {
                            return Err(Error::Limit);
                        }
                        let start = result.paths.len() as u32;
                        for index in outlines {
                            let outline = source.clip_nodes[index];
                            let verbs = TableRange {
                                start: outline.verb_start as u32,
                                count: outline.verb_count as u32,
                            };
                            let count = coordinate_count(verbs.slice(&result.verbs).ok_or(Error::Index)?)?;
                            result.paths.push(Path {
                                verbs,
                                coordinates: TableRange {
                                    start: outline.point_start as u32,
                                    count: count as u32,
                                },
                                transform: affine(source, outline.transform).then(placement),
                                style: PathStyle::Fill { even_odd: outline.is_even_odd },
                                color: u32::MAX,
                                gradient: None,
                            });
                        }
                        groups.stencil = start..result.paths.len() as u32;
                        groups.clip = Some(result.commands.len());
                        result.commands.push(Command::Group {
                            layer: result.layers.len() as u32,
                            children: 0,
                        });
                        result.layers.push(Layer::Mask { bounds, content: 0 });
                    }
                    clip::Plan::Cut {
                        outline,
                        placement,
                        fill,
                        opacity: fade,
                    } => {
                        next = node.end as usize;
                        i = fill;
                        node = source.nodes[i];
                        opacity *= fade;
                        let shape = source.clip_nodes[outline];
                        node.verb_start = shape.verb_start;
                        node.verb_count = shape.verb_count;
                        node.point_start = shape.point_start;
                        node.is_even_odd = shape.is_even_odd;
                        transform = placement;
                    }
                }
            }
            let filtered = node.effect >= 0
                && shades.as_deref_mut().ok_or(Error::Effect)?.effect(
                    result.layers.len() as u32,
                    source,
                    &result.coordinates,
                    i,
                    transform,
                    own,
                )?;
            let isolate = filtered || node.opacity < 1.
                && areas.overlaps(source, &result.coordinates, i, transform, own)?;
            if isolate {
                groups.opacity = Some(result.commands.len());
                result.commands.push(Command::Group {
                    layer: result.layers.len() as u32,
                    children: 0,
                });
                result
                    .layers
                    .push(crate::list::Layer::Opacity(node.opacity));
            }
            let alpha = if isolate {
                opacity
            } else {
                opacity * f64::from(node.opacity)
            };
            if !transform.is_finite() || !alpha.is_finite() {
                return Err(Error::Geometry);
            }
            i = next;
            if node.is_group {
                stack.push((node.end as usize, transform, alpha, groups));
                continue;
            }
            let verbs = TableRange {
                start: node.verb_start as u32,
                count: node.verb_count as u32,
            };
            let count = coordinate_count(verbs.slice(&result.verbs).ok_or(Error::Index)?)?;
            let coordinates = TableRange {
                start: node.point_start as u32,
                count: count as u32,
            };
            let mut brush = brush::Brush {
                source,
                transform,
                verbs: verbs.slice(&result.verbs).ok_or(Error::Index)?,
                points: coordinates.slice(&result.coordinates).ok_or(Error::Index)?,
                current,
                tint,
                stops: &mut result.stops,
            };
            let mut path = result.paths.len();
            let mut emit = |style, (color, gradient)| {
                result
                    .commands
                    .push(Command::Path(result.paths.len() as u32));
                result.paths.push(Path {
                    verbs,
                    coordinates,
                    transform,
                    style,
                    color,
                    gradient,
                });
            };
            if let Some(fill) = brush.resolve(
                node.fill,
                f64::from(node.fill_opacity) * alpha,
                path,
                shades.as_deref_mut(),
            )? {
                path += 1;
                emit(
                    PathStyle::Fill {
                        even_odd: node.is_even_odd,
                    },
                    fill,
                );
            }
            if node.is_stroked()
                && let Some(stroke) = brush.resolve(
                    node.stroke,
                    f64::from(node.stroke_opacity) * alpha,
                    path,
                    shades.as_deref_mut(),
                )?
            {
                let scale = if shades.is_some() { 1. } else { transform.magnitude() };
                let override_unit = if shades.is_some() { unit(transform) } else { 1. };
                let start = result.dashes.len();
                if own.dash.is_empty() {
                    if own.phase == 0. && node.dash_count > 0 && node.dash_offset != 0. {
                        result.offsets.insert(path, f64::from(node.dash_offset));
                    }
                    let lengths = source
                        .dashes
                        .range(node.dash_start as usize, node.dash_count as usize)
                        .ok_or(Error::Index)?
                        .map(f64::from);
                    result.patterns.extend(lengths);
                    result
                        .dashes
                        .extend(result.patterns[start..].iter().map(|v| (v * scale) as f32));
                } else {
                    let lengths = &own.dash[..own.dash.len().min(32)];
                    result
                        .patterns
                        .extend(lengths.iter().map(|v| v * unit(transform)));
                    result.dashes.extend(lengths.iter().map(|&v| (v * override_unit) as f32));
                }
                emit(
                    PathStyle::Stroke {
                        width: own.width.map_or(f64::from(node.stroke_width) * scale, |w| w * override_unit) as f32,
                        miter: node.miter,
                        cap: own.cap.map_or(node.cap.into(), |cap| cap as u32),
                        join: own.join.map_or(node.join.into(), |join| join as u32),
                        dash: TableRange {
                            start: start as u32,
                            count: (result.dashes.len() - start) as u32,
                        },
                    },
                    stroke,
                );
            }
            groups.close(&mut result.commands, &mut result.layers)?;
        }
        result.list().validate()?;
        Ok(result)
    }

    pub fn trim_strokes(&mut self, [start, end]: [f64; 2]) -> Result<(), Error> {
        use crate::stroke::{Stroke, StrokeOutlines, Trim};
        if !start.is_finite() || !end.is_finite() {
            return Err(Error::Geometry);
        }
        if start <= 0. && end >= 1. && self.phase == 0. && self.offsets.is_empty() {
            return Ok(());
        }
        let mut traced = Stroke::default();
        let mut work = 0usize;
        StrokeOutlines::with_cached(|outlines| -> Result<(), Error> {
            for (index, path) in self.paths.iter_mut().enumerate() {
                let PathStyle::Stroke { dash, .. } = &mut path.style else {
                    continue;
                };
                if start.clamp(0., 1.) >= end.clamp(0., 1.) {
                    path.verbs = TableRange::default();
                    path.coordinates = TableRange::default();
                    continue;
                }
                let phase = self.offsets.get(&index).copied().unwrap_or_else(|| self.phase * unit(path.transform));
                if start <= 0. && end >= 1. && phase == 0. {
                    continue;
                }
                let trim = Trim {
                    start,
                    end,
                    dash: dash.slice(&self.patterns).ok_or(Error::Index)?,
                    phase,
                    scale: 1.,
                };
                outlines.trace(
                    path.verbs.slice(&self.verbs).ok_or(Error::Index)?,
                    path.coordinates.slice(&self.coordinates).ok_or(Error::Index)?,
                    trim,
                    &mut traced,
                )?;
                if traced.dashes.is_empty() {
                    *dash = TableRange::default();
                }
                work = work.checked_add(traced.verbs.len()).ok_or(Error::Limit)?;
                if work > 1 << 20 {
                    return Err(Error::Limit);
                }
                path.verbs = TableRange {
                    start: self.verbs.len().try_into().map_err(|_| Error::Limit)?,
                    count: traced.verbs.len().try_into().map_err(|_| Error::Limit)?,
                };
                path.coordinates = TableRange {
                    start: self.coordinates.len().try_into().map_err(|_| Error::Limit)?,
                    count: traced.points.len().try_into().map_err(|_| Error::Limit)?,
                };
                self.verbs.to_mut().extend_from_slice(&traced.verbs);
                self.coordinates.extend_from_slice(&traced.points);
            }
            Ok(())
        })?;
        self.list().validate()
    }

    pub fn list(&self) -> DisplayList<'_> {
        DisplayList {
            verbs: &self.verbs,
            coordinates: &self.coordinates,
            dashes: &self.dashes,
            stops: &self.stops,
            layers: &self.layers,
            paths: &self.paths,
            commands: &self.commands,
            ..Default::default()
        }
    }
}
pub use crate::extent::path_bounds;
