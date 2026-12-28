use super::{Affine, Batch, Error, TextClip, host, packed, placement, stage};
use host::drawing::{
    LoomDrawingArea, LoomMatrix, LoomShade, LoomStroke, loom_drawing_begin, loom_drawing_clip,
    loom_drawing_close_group, loom_drawing_end, loom_drawing_fill, loom_drawing_group_read,
    loom_drawing_group_write, loom_drawing_open_group, loom_drawing_paint, loom_drawing_place,
    loom_drawing_shade, loom_drawing_stroke,
};
use loom_render::{
    Frame,
    drawing::Join,
    list::MAX_GROUP_DEPTH,
    runtime::Rgba,
    stroke::{Stroke, StrokeOutlines, Trim},
    vector::{
        VectorDrawing, VectorEffectBudget, VectorGradient, VectorLimits, VectorNode, VectorPaint,
        VectorPicture, VectorStroke, VectorTransform, affine, coordinate_count, effect_pixels, fit,
        path_bounds,
    },
};
use std::hash::{Hash, Hasher};

const IDENTITY_TRACE: host::LoomPathPlace = host::LoomPathPlace {
    a: 1.,
    b: 0.,
    c: 0.,
    d: 1.,
    tx: 0.,
    ty: 0.,
};

pub(super) fn push(frame: Frame, exact: Option<Affine>) -> Option<TextClip> {
    let t = exact.unwrap_or(Affine::IDENTITY);
    if !t.straight() {
        return None;
    }
    let [x, y, width, height] = placement(t.bounds(frame));
    host::loom_clip_push(x, y, width, height);
    Some(TextClip)
}

fn matrix(t: Affine) -> LoomMatrix {
    LoomMatrix {
        a: t.a as f32,
        b: t.b as f32,
        c: t.c as f32,
        d: t.d as f32,
        tx: t.tx as f32,
        ty: t.ty as f32,
    }
}

fn linear(t: Affine) -> VectorTransform {
    VectorTransform {
        a: t.a,
        b: t.b,
        c: t.c,
        d: t.d,
        tx: 0.,
        ty: 0.,
    }
}

fn is_uniform(t: Affine) -> bool {
    let sx = t.a.hypot(t.b);
    let sy = t.c.hypot(t.d);
    sx > 0. && (sx - sy).abs() <= sx * 1e-4 && (t.a * t.c + t.b * t.d).abs() <= sx * sy * 1e-4
}

fn has_non_uniform_stroke(source: &VectorPicture<'_>, root: Affine) -> bool {
    let mut stack: Vec<(usize, Affine)> = Vec::new();
    for (i, n) in source.nodes.iter().enumerate() {
        while stack.last().is_some_and(|&(end, _)| end <= i) {
            stack.pop();
        }
        let parent = stack.last().map_or(root, |&(_, t)| t);
        let t = affine(source, n.transform).then(parent);
        if n.is_group {
            stack.push((n.end as usize, t));
        } else if n.is_stroked() && !is_uniform(t) {
            return true;
        }
    }
    false
}

fn union_frame(a: Option<Frame>, b: Option<Frame>) -> Option<Frame> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Some(Frame {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    })
}

fn expand_frame(frame: Frame, by: f64) -> Frame {
    Frame {
        x: frame.x - by,
        y: frame.y - by,
        width: frame.width + 2. * by,
        height: frame.height + 2. * by,
    }
}

fn stroke_reach(n: &VectorNode, t: Affine, stroke: Option<VectorStroke<'_>>, unit: f64) -> f64 {
    if !n.is_stroked() {
        return 0.;
    }
    let mitered = stroke.and_then(|s| s.join).map_or(n.join == 0, |j| j == Join::Miter);
    let width = stroke
        .and_then(|s| s.width)
        .map_or(f64::from(n.stroke_width) * t.magnitude(), |w| w * unit);
    let limit = if mitered { f64::from(n.miter) } else { 1. }.max(std::f64::consts::SQRT_2);
    width / 2. * limit
}

fn node_verbs_points<'a>(
    source: &'a VectorPicture<'_>,
    points: &'a [f32],
    node: &VectorNode,
) -> Result<(&'a [u8], &'a [f32]), Error> {
    let start = node.verb_start as usize;
    let count = node.verb_count as usize;
    let verbs = source.verbs.get(start..start + count).ok_or(Error::Index)?;
    let pstart = node.point_start as usize;
    let pcount = coordinate_count(verbs)?;
    let pts = points.get(pstart..pstart + pcount).ok_or(Error::Index)?;
    Ok((verbs, pts))
}

fn painted_area(
    source: &VectorPicture<'_>,
    points: &[f32],
    index: usize,
    t: Affine,
    stroke: Option<VectorStroke<'_>>,
    unit: f64,
    depth: usize,
) -> Result<Option<Frame>, Error> {
    if depth > MAX_GROUP_DEPTH {
        return Err(Error::Limit);
    }
    let n = source.nodes.get(index).ok_or(Error::Index)?;
    if !n.is_group {
        let (verbs, pts) = node_verbs_points(source, points, n)?;
        let Some(bounds) = path_bounds(verbs, pts, t, false)? else {
            return Ok(None);
        };
        let edge = stroke_reach(n, t, stroke, unit);
        return Ok(Some(expand_frame(bounds, edge)));
    }
    let mut area = None;
    let mut child = index + 1;
    let end = (n.end as usize).min(source.nodes.len());
    while child < end {
        let next = source.nodes[child];
        let local = affine(source, next.transform).then(t);
        area = union_frame(
            area,
            painted_area(source, points, child, local, stroke, unit, depth + 1)?,
        );
        child = (child + 1).max(next.end as usize);
    }
    let Some(area) = area else {
        return Ok(None);
    };
    if n.effect >= 0 {
        let effect = source.effects.get(n.effect as usize).ok_or(Error::Index)?;
        let reach = f64::from(effect.reach(&linear(t)));
        return Ok(Some(expand_frame(area, reach)));
    }
    Ok(Some(area))
}

fn effect_reach(source: &VectorPicture<'_>, index: usize, t: Affine, depth: usize) -> Result<f64, Error> {
    if depth > MAX_GROUP_DEPTH {
        return Err(Error::Limit);
    }
    let n = source.nodes.get(index).ok_or(Error::Index)?;
    if !n.is_group {
        return Ok(0.);
    }
    let mut inner = 0.0_f64;
    let mut child = index + 1;
    let end = (n.end as usize).min(source.nodes.len());
    while child < end {
        let next = source.nodes[child];
        let local = affine(source, next.transform).then(t);
        inner = inner.max(effect_reach(source, child, local, depth + 1)?);
        child = (child + 1).max(next.end as usize);
    }
    let own = if n.effect >= 0 {
        f64::from(source.effects.get(n.effect as usize).ok_or(Error::Index)?.reach(&linear(t)))
    } else {
        0.
    };
    Ok(inner + own)
}

fn clamp_margin(wanted: f64, width: u32, height: u32) -> u32 {
    let w = f64::from(width);
    let h = f64::from(height);
    let longer = w.max(h);
    let half = (w + h) / 2.;
    let room = VectorEffectBudget::LARGEST_GROUP as f64 - w * h;
    if wanted <= 0. || room <= 0. || !wanted.is_finite() {
        return 0;
    }
    let fitting = ((half * half + room).sqrt() - half) / 2.;
    wanted
        .ceil()
        .min(longer.max(64.))
        .min(fitting)
        .min((4096. - longer) / 2.)
        .max(0.) as u32
}

fn effect_margin(
    source: &VectorPicture<'_>,
    points: &[f32],
    width: u32,
    height: u32,
    inside: Affine,
) -> Result<u32, Error> {
    if source.effects.is_empty() {
        return Ok(0);
    }
    let frame_w = f64::from(width);
    let frame_h = f64::from(height);
    let mut margin = 0.0_f64;
    fn visit(
        source: &VectorPicture<'_>,
        points: &[f32],
        index: usize,
        at: Affine,
        frame_w: f64,
        frame_h: f64,
        margin: &mut f64,
        depth: usize,
    ) -> Result<(), Error> {
        if depth > MAX_GROUP_DEPTH {
            return Err(Error::Limit);
        }
        let n = source.nodes.get(index).ok_or(Error::Index)?;
        if !n.is_group {
            return Ok(());
        }
        if n.effect >= 0 {
            if let Some(area) = painted_area(source, points, index, at, None, 1., depth)? {
                let across = (-area.x).max(area.x + area.width - frame_w);
                let down = (-area.y).max(area.y + area.height - frame_h);
                let reach = effect_reach(source, index, at, depth)?;
                *margin = margin.max(reach.min(across.max(down)));
            }
            return Ok(());
        }
        let mut child = index + 1;
        let end = (n.end as usize).min(source.nodes.len());
        while child < end {
            let next = source.nodes[child];
            visit(
                source,
                points,
                child,
                affine(source, next.transform).then(at),
                frame_w,
                frame_h,
                margin,
                depth + 1,
            )?;
            child = (child + 1).max(next.end as usize);
        }
        Ok(())
    }
    let mut child = 0;
    while child < source.nodes.len() {
        let next = source.nodes[child];
        visit(
            source,
            points,
            child,
            affine(source, next.transform).then(inside),
            frame_w,
            frame_h,
            &mut margin,
            0,
        )?;
        child = (child + 1).max(next.end as usize);
    }
    Ok(clamp_margin(margin, width, height))
}

struct PictureDrawer<'a, 'b> {
    batch: &'a mut Batch<'b>,
    source: &'a VectorPicture<'a>,
    points: &'a [f32],
    current: Rgba,
    stroke: VectorStroke<'a>,
    unit: f64,
    width: u32,
    height: u32,
    effects: VectorEffectBudget,
    traced: Stroke,
}

impl<'a, 'b> PictureDrawer<'a, 'b> {
    fn trace_node(&self, n: &VectorNode, t: Affine) -> Result<(), Error> {
        let (verbs, pts) = node_verbs_points(self.source, self.points, n)?;
        loom_drawing_place(matrix(t));
        host::loom_path_begin();
        host::loom_path_trace(verbs.into(), pts.into(), IDENTITY_TRACE);
        Ok(())
    }

    fn object_bounds(&mut self, index: usize, t: Affine, depth: usize) -> Result<Option<Frame>, Error> {
        if depth > MAX_GROUP_DEPTH {
            return Err(Error::Limit);
        }
        let n = self.source.nodes.get(index).ok_or(Error::Index)?;
        if !n.is_group {
            let (verbs, pts) = node_verbs_points(self.source, self.points, n)?;
            self.batch.spend(1 + verbs.len())?;
            return path_bounds(verbs, pts, t, false);
        }
        self.batch.spend(1)?;
        let mut child = index + 1;
        let end = (n.end as usize).min(self.source.nodes.len());
        let mut bounds = None;
        while child < end {
            let next = self.source.nodes[child];
            let local = affine(self.source, next.transform).then(t);
            bounds = union_frame(bounds, self.object_bounds(child, local, depth + 1)?);
            child = (child + 1).max(next.end as usize);
        }
        Ok(bounds)
    }

    fn placed_clip(&mut self, index: usize, at: Affine) -> Result<Option<Affine>, Error> {
        let clip_index = self.source.nodes[index].clip as usize;
        let clip = *self.source.clips.get(clip_index).ok_or(Error::Index)?;
        if clip.start == clip.end {
            return Ok(None);
        }
        let mut place = affine(self.source, clip.transform);
        if !clip.is_user_space {
            let Some(bounds) = self.object_bounds(index, Affine::IDENTITY, 0)? else {
                return Ok(None);
            };
            if bounds.width <= 0. || bounds.height <= 0. {
                return Ok(None);
            }
            place = place.then(Affine {
                a: bounds.width,
                d: bounds.height,
                tx: bounds.x,
                ty: bounds.y,
                ..Affine::IDENTITY
            });
        }
        Ok(Some(place.then(at)))
    }

    fn gradient_placement(&self, g: &VectorGradient, n: &VectorNode) -> Result<Option<Affine>, Error> {
        if g.stops.is_empty() {
            return Ok(None);
        }
        let mut place = affine(self.source, g.transform);
        if !g.is_user_space {
            let (verbs, pts) = node_verbs_points(self.source, self.points, n)?;
            let Some(bounds) = path_bounds(verbs, pts, Affine::IDENTITY, true)? else {
                return Ok(None);
            };
            if bounds.width <= 0. || bounds.height <= 0. {
                return Ok(None);
            }
            place = place.then(Affine {
                a: bounds.width,
                d: bounds.height,
                tx: bounds.x,
                ty: bounds.y,
                ..Affine::IDENTITY
            });
        }
        Ok(Some(place))
    }

    fn paint(&self, paint: VectorPaint, n: &VectorNode, opacity: f64) -> Result<Option<u32>, Error> {
        match paint {
            VectorPaint::None => Ok(None),
            VectorPaint::Current => Ok(Some(packed(self.current, opacity))),
            VectorPaint::Color(c) => {
                let ink = c.to_be_bytes().map(|v| f64::from(v) / 255.);
                Ok(Some(packed(ink, opacity)))
            }
            VectorPaint::Gradient(index) => {
                let g = self.source.gradients.get(index as usize).ok_or(Error::Index)?;
                let Some(place) = self.gradient_placement(g, n)? else {
                    return Ok(None);
                };
                host::loom_gradient(0.);
                for &(at, color) in &g.stops {
                    host::loom_gradient_stop(at, color);
                }
                let k = g.coordinates;
                let shade = if g.is_radial {
                    LoomShade {
                        matrix: matrix(place),
                        from_x: k[3],
                        from_y: k[4],
                        from_radius: k[5],
                        to_x: k[0],
                        to_y: k[1],
                        to_radius: k[2],
                        spread: u32::from(g.spread),
                        radial: true,
                    }
                } else {
                    LoomShade {
                        matrix: matrix(place),
                        from_x: k[0],
                        from_y: k[1],
                        from_radius: 0.,
                        to_x: k[2],
                        to_y: k[3],
                        to_radius: 0.,
                        spread: u32::from(g.spread),
                        radial: false,
                    }
                };
                loom_drawing_shade(shade);
                Ok(Some(packed([0., 0., 0., 1.], opacity)))
            }
        }
    }

    fn trace_stroke_path(&mut self, n: &VectorNode, t: Affine, local_unit: f64) -> Result<bool, Error> {
        let (verbs, pts) = node_verbs_points(self.source, self.points, n)?;
        let trim = self.stroke.trim.unwrap_or([0., 1.]);
        let has_trim = trim[0] > 0. || trim[1] < 1.;
        if has_trim && trim[0].clamp(0., 1.) >= trim[1].clamp(0., 1.) {
            return Ok(false);
        }
        loom_drawing_place(matrix(t));
        host::loom_path_begin();
        if !self.stroke.dash.is_empty() {
            let pattern: Vec<f64> = self
                .stroke
                .dash
                .iter()
                .take(32)
                .map(|&v| v * local_unit)
                .collect();
            let params = Trim {
                start: trim[0],
                end: trim[1],
                dash: &pattern,
                phase: self.stroke.phase * local_unit,
                scale: 1.,
            };
            StrokeOutlines::with_cached(|outlines| outlines.trace(verbs, pts, params, &mut self.traced))?;
            self.batch.spend(1 + self.traced.verbs.len())?;
            host::loom_path_trace(self.traced.verbs.as_slice().into(), self.traced.points.as_slice().into(), IDENTITY_TRACE);
            if !self.traced.dashes.is_empty() {
                for &length in &pattern {
                    host::loom_path_dash(length as f32);
                }
            }
            return Ok(true);
        }
        if n.dash_count > 0 && (self.stroke.phase != 0. || has_trim) {
            let pattern: Vec<f64> = self
                .source
                .dashes
                .range(n.dash_start as usize, n.dash_count as usize)
                .ok_or(Error::Index)?
                .map(f64::from)
                .collect();
            let params = Trim {
                start: trim[0],
                end: trim[1],
                dash: &pattern,
                phase: self.stroke.phase * local_unit,
                scale: 1.,
            };
            StrokeOutlines::with_cached(|outlines| outlines.trace(verbs, pts, params, &mut self.traced))?;
            self.batch.spend(1 + self.traced.verbs.len())?;
            host::loom_path_trace(self.traced.verbs.as_slice().into(), self.traced.points.as_slice().into(), IDENTITY_TRACE);
            if !self.traced.dashes.is_empty() {
                for &length in &pattern {
                    host::loom_path_dash(length as f32);
                }
            }
            return Ok(true);
        }
        if has_trim {
            let params = Trim {
                start: trim[0],
                end: trim[1],
                dash: &[],
                phase: 0.,
                scale: 1.,
            };
            StrokeOutlines::with_cached(|outlines| outlines.trace(verbs, pts, params, &mut self.traced))?;
            self.batch.spend(1 + self.traced.verbs.len())?;
            host::loom_path_trace(self.traced.verbs.as_slice().into(), self.traced.points.as_slice().into(), IDENTITY_TRACE);
        } else {
            host::loom_path_trace(verbs.into(), pts.into(), IDENTITY_TRACE);
        }
        if n.dash_count > 0 {
            let dashes = self
                .source
                .dashes
                .range(n.dash_start as usize, n.dash_count as usize)
                .ok_or(Error::Index)?;
            for length in dashes {
                host::loom_path_dash(length);
            }
        }
        Ok(true)
    }

    fn draw_shape(&mut self, n: &VectorNode, t: Affine, opacity: f64) -> Result<(), Error> {
        if let Some(ink) = self.paint(n.fill, n, opacity * f64::from(n.fill_opacity))? {
            self.trace_node(n, t)?;
            loom_drawing_fill(ink, n.is_even_odd);
        }
        if n.is_stroked() && self.stroke.width != Some(0.) {
            let t_mag = t.magnitude();
            let local_unit = if t_mag > 0. { self.unit / t_mag } else { 1. };
            if self.trace_stroke_path(n, t, local_unit)?
                && let Some(ink) = self.paint(n.stroke, n, opacity * f64::from(n.stroke_opacity))?
            {
                let width = self.stroke.width.map_or(n.stroke_width, |w| (w * local_unit) as f32);
                let offset = if self.stroke.dash.is_empty() && self.stroke.phase == 0. {
                    n.dash_offset
                } else {
                    0.
                };
                let cap = self.stroke.cap.map_or(u32::from(n.cap), |c| c as u32);
                let join = self.stroke.join.map_or(u32::from(n.join), |j| j as u32);
                loom_drawing_stroke(ink, LoomStroke { width, miter: n.miter, offset, cap, join });
            }
        }
        Ok(())
    }

    fn draw_effect(&mut self, index: usize, t: Affine, depth: usize) -> Result<(), Error> {
        let n = self.source.nodes[index];
        let effect = self.source.effects.get(n.effect as usize).ok_or(Error::Index)?;
        let Some(area) = painted_area(self.source, self.points, index, t, Some(self.stroke), self.unit, depth)? else {
            return Ok(());
        };
        let min_x = (area.x - 1.).floor().max(0.);
        let min_y = (area.y - 1.).floor().max(0.);
        let max_x = (area.x + area.width + 1.).ceil().min(f64::from(self.width));
        let max_y = (area.y + area.height + 1.).ceil().min(f64::from(self.height));
        let w = (max_x - min_x) as i64;
        let h = (max_y - min_y) as i64;
        if w <= 0 || h <= 0 {
            return Ok(());
        }
        let picture_pixels = i64::from(self.width) * i64::from(self.height);
        if !self.effects.spend(effect, w, h, picture_pixels) {
            return self.draw_nodes(index + 1, n.end as usize, t, depth + 1);
        }
        loom_drawing_open_group(1., false);
        let result = self.draw_nodes(index + 1, n.end as usize, t, depth + 1);
        if result.is_ok() {
            let rect = LoomDrawingArea {
                x: min_x as u32,
                y: min_y as u32,
                width: w as u32,
                height: h as u32,
            };
            let len = (w as usize) * (h as usize) * 4;
            let mut src = vec![0u8; len];
            if loom_drawing_group_read(rect, src.as_mut_slice().into()) {
                let mut out = vec![0u8; len];
                if effect_pixels::apply(&src, &mut out, [w as usize, h as usize], effect, &linear(t)) {
                    let _ = loom_drawing_group_write(rect, out.as_mut_slice().into());
                }
            }
        }
        loom_drawing_close_group();
        result
    }

    fn draw_nodes(&mut self, from: usize, to: usize, t: Affine, depth: usize) -> Result<(), Error> {
        if depth > MAX_GROUP_DEPTH {
            return Err(Error::Limit);
        }
        let mut i = from;
        let limit = to.min(self.source.nodes.len());
        while i < limit {
            let n = self.source.nodes[i];
            let index = i;
            let next = if n.is_group { (i + 1).max(n.end as usize) } else { i + 1 };
            i = next;
            let at = affine(self.source, n.transform).then(t);
            let clipped = n.clip >= 0;
            if clipped {
                let Some(place) = self.placed_clip(index, at)? else {
                    continue;
                };
                let clip = self.source.clips[n.clip as usize];
                let shapes = &self.source.clip_nodes[clip.start as usize..clip.end as usize];
                for shape in shapes {
                    self.batch.spend(1 + shape.verb_count as usize)?;
                    self.trace_node(shape, affine(self.source, shape.transform).then(place))?;
                    loom_drawing_clip(shape.is_even_odd);
                }
            }
            let fades = n.opacity < 1. && (n.is_group || (n.fill != VectorPaint::None && n.is_stroked()));
            if fades || clipped {
                loom_drawing_open_group(if fades { n.opacity } else { 1. }, clipped);
            }
            let result = if n.effect >= 0 {
                self.draw_effect(index, at, depth + 1)
            } else if n.is_group {
                self.draw_nodes(index + 1, next, at, depth + 1)
            } else {
                self.draw_shape(&n, at, if fades { 1. } else { f64::from(n.opacity) })
            };
            if fades || clipped {
                loom_drawing_close_group();
            }
            result?;
        }
        Ok(())
    }
}

pub(super) fn prepare<'a>(
    batch: &mut Batch<'_>,
    sources: &'a [VectorPicture<'_>],
    trust: loom_render::list::Trust,
    op: super::Op,
    stroke: VectorStroke,
    opacity: f64,
    exact: Option<Affine>,
) -> Result<Option<VectorDrawing<'a>>, Error> {
    let super::Op::Vector { frame, picture, color, tint } = op else {
        return Err(Error::Resource);
    };
    let build = || VectorDrawing::stroked(sources, op, trust, stroke);
    let source = sources.get(picture as usize).ok_or(Error::Index)?;
    let outer = exact.unwrap_or(Affine::IDENTITY);
    let area = outer.bounds(frame);
    if !outer.is_finite() || area.width <= 0. || area.height <= 0. {
        return build().map(Some);
    }
    let scale = stage(|s| f64::from(s.scale));
    let k = scale
        .min(4095. / area.width.max(area.height))
        .min(((1 << 23) as f64 / (area.width * area.height)).sqrt());
    let axis = |start: f64, length: f64| {
        let start = (start * k * 4.).round() / 4.;
        let size = (start - start.floor() + length * k - 0.01).ceil().max(1.) as u32;
        ((start.floor() / k) as f32, (size as f64 / k) as f32, size, start - start.floor())
    };
    let (x, w, base_width, dx) = axis(area.x, area.width);
    let (y, h, base_height, dy) = axis(area.y, area.height);
    let frame_place = Affine {
        a: k,
        d: k,
        tx: dx - area.x * k,
        ty: dy - area.y * k,
        ..Affine::IDENTITY
    };
    let placed = fit(source, frame).then(outer);
    let inside = placed.then(frame_place);
    let mut points_cache: Option<Vec<f32>> = None;
    let margin = if source.effects.is_empty() {
        0
    } else {
        source
            .validate(match trust {
                loom_render::list::Trust::Untrusted => &VectorLimits::UNTRUSTED,
                loom_render::list::Trust::User | loom_render::list::Trust::App => &VectorLimits::APP,
            })
            .map_err(|_| Error::Geometry)?;
        let pts: Vec<f32> = source.points.iter().collect();
        let m = effect_margin(source, &pts, base_width, base_height, inside)?;
        points_cache = Some(pts);
        m
    };
    let shift = Affine {
        tx: f64::from(margin),
        ty: f64::from(margin),
        ..Affine::IDENTITY
    };
    let at = inside.then(shift);
    let width = base_width + 2 * margin;
    let height = base_height + 2 * margin;
    let edge = if margin > 0 { f64::from(margin) / k } else { 0. } as f32;
    let tint_packed = tint.map(|v| packed(v, 1.));
    let mut key = std::hash::DefaultHasher::new();
    if let Some(revision) = batch.vector_revision {
        (revision, std::ptr::from_ref(source), picture, trust as u8).hash(&mut key);
    } else {
        source.encode().hash(&mut key);
    }
    [at.a, at.b, at.c, at.d, at.tx, at.ty].map(f64::to_bits).hash(&mut key);
    (width, height, packed(color, 1.), tint_packed, outer.straight()).hash(&mut key);
    if !outer.straight() {
        [outer.a, outer.b, outer.c, outer.d, outer.tx, outer.ty, frame.x, frame.y, frame.width, frame.height]
            .map(f64::to_bits)
            .hash(&mut key);
    }
    stroke.trim.map(|t| t.map(f64::to_bits)).hash(&mut key);
    stroke.width.map(f64::to_bits).hash(&mut key);
    stroke.cap.map(|c| c as u8).hash(&mut key);
    stroke.join.map(|j| j as u8).hash(&mut key);
    stroke.phase.to_bits().hash(&mut key);
    for &d in stroke.dash {
        d.to_bits().hash(&mut key);
    }
    let key = key.finish();
    let paint = || {
        loom_drawing_paint(
            key,
            x,
            y,
            w,
            h,
            x - edge,
            y - edge,
            w + 2. * edge,
            h + 2. * edge,
            0.,
            0.,
            0.,
            0.,
            opacity as f32,
        )
    };
    if paint() {
        batch.spend(source.nodes.len())?;
        return Ok(None);
    }
    let plan = build();
    let needs_picture = match &plan {
        Ok(v) => {
            v.list().layers.iter().any(|l| matches!(l, loom_render::list::Layer::Opacity(_)))
                || (!v.list().commands.is_empty()
                    && source.nodes.iter().any(|n| n.is_stroked())
                    && has_non_uniform_stroke(source, placed))
        }
        Err(Error::Effect) => true,
        _ => false,
    };
    if !needs_picture {
        return plan.map(Some);
    }
    batch.spend(source.nodes.len())?;
    if !loom_drawing_begin(width, height) {
        return plan.map(Some);
    }
    if !outer.straight() {
        loom_drawing_place(matrix(outer.then(frame_place).then(shift)));
        host::loom_path_begin();
        host::loom_path_move(frame.x as f32, frame.y as f32);
        host::loom_path_line((frame.x + frame.width) as f32, frame.y as f32);
        host::loom_path_line((frame.x + frame.width) as f32, (frame.y + frame.height) as f32);
        host::loom_path_line(frame.x as f32, (frame.y + frame.height) as f32);
        host::loom_path_close();
        loom_drawing_clip(false);
        loom_drawing_open_group(1., true);
    }
    let points = points_cache.unwrap_or_else(|| source.points.iter().collect());
    let mut drawer = PictureDrawer {
        batch,
        source,
        points: &points,
        current: color,
        stroke,
        unit: k,
        width,
        height,
        effects: VectorEffectBudget::new(VectorEffectBudget::WHOLE),
        traced: Stroke::default(),
    };
    let drawn = drawer.draw_nodes(0, source.nodes.len(), at, 0);
    if !outer.straight() {
        loom_drawing_close_group();
    }
    drawn?;
    if loom_drawing_end(key, tint_packed.unwrap_or(0)) && paint() {
        Ok(None)
    } else {
        plan.map(Some)
    }
}
