use super::super::{self as host, MAX_ITEMS};
use super::{
    Batch, BoxShape, CornerCurve, Error, Fill, Frame, Item, LoomSpeck, Quad, Shape, Stage,
    corners, exit_groups::{Ramp, Whole, look, places}, faded, placement, rect, stage, transform,
};
use gpui::{Bounds, Pixels, px, rgba};
use loom_render::{
    clip::RoundedRect,
    geometry::{Affine, Edges},
};

#[cfg(test)]
thread_local! {
    static CUT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn take_cut_calls() -> usize {
    CUT_CALLS.with(|c| c.replace(0))
}

fn flush_dots(stage: &mut Stage, clip: Bounds<Pixels>, dots: &mut Vec<LoomSpeck>) {
    if dots.is_empty() {
        return;
    }
    if stage.frame.items.len() >= MAX_ITEMS {
        dots.clear();
        stage.replay.cull(Some(&clip));
        return;
    }
    let mut next = stage.take_specks();
    std::mem::swap(dots, &mut next);
    stage.frame.specks += next.len();
    stage.frame.items.push(Item {
        clip,
        curve: CornerCurve::Circular,
        shape: Shape::Specks(next),
    });
}

fn emit_plain(
    stage: &mut Stage,
    visible: Bounds<Pixels>,
    dots: &mut Vec<LoomSpeck>,
    culled: &mut bool,
    blend: Option<super::super::Blend>,
    frame: Frame,
    color: u32,
) {
    let [x, y, w, h] = placement(frame);
    let bounds = rect(x, y, w, h);
    if !bounds.intersects(&visible) {
        *culled = true;
        return;
    }
    if let Some(blend) = blend {
        if stage.frame.items.len() < MAX_ITEMS {
            stage.filled_quad(
                bounds,
                corners(0., 0., 0., 0.),
                Fill::Solid(rgba(color).into()),
                gpui::Edges::all(px(0.)),
                rgba(0).into(),
                visible,
                CornerCurve::Circular,
                Some(blend),
            );
        } else {
            *culled = true;
        }
    } else {
        dots.push(LoomSpeck { x, y, w, h, color });
    }
}

pub(super) struct PlainQuads<'a, 'b, 'c> {
    target: PlainTarget<'a, 'b, 'c>,
}

enum PlainTarget<'a, 'b, 'c> {
    Turned {
        batch: &'a mut Batch<'b>,
        transform: Affine,
        opacity: f64,
    },
    Straight {
        batch: &'a mut Batch<'b>,
        stage: &'c mut Stage,
        transform: Affine,
        is_identity: bool,
        opacity: f64,
        scale: f64,
        unit_scale: bool,
        no_blend: bool,
        visible: Bounds<Pixels>,
        outer: Edges,
        safe: Edges,
        vis_safe: Edges,
        dots: Vec<LoomSpeck>,
        culled: bool,
    },
}

impl PlainQuads<'_, '_, '_> {
    pub(super) fn remaining(&self) -> usize {
        match &self.target {
            PlainTarget::Turned { batch, .. } | PlainTarget::Straight { batch, .. } => {
                batch.remaining
            }
        }
    }

    pub(super) fn spend(&mut self, count: usize) -> Result<(), Error> {
        match &mut self.target {
            PlainTarget::Turned { batch, .. } | PlainTarget::Straight { batch, .. } => {
                batch.spend(count)
            }
        }
    }

    #[inline]
    pub(super) fn push(&mut self, frame: Frame, color: u32) -> Result<(), Error> {
        match &mut self.target {
            PlainTarget::Turned { transform, opacity, .. } => {
                let color = faded(color, *opacity);
                if color & 255 == 0 {
                    return Ok(());
                }
                let quad = Quad {
                    shape: BoxShape { frame, ..Default::default() },
                    color,
                    ..Default::default()
                };
                transform::contour(quad, 0., *transform);
                host::loom_path_fill(color, false);
                Ok(())
            }
            PlainTarget::Straight {
                batch,
                stage,
                transform,
                is_identity,
                opacity,
                scale,
                unit_scale,
                no_blend,
                visible,
                outer,
                safe,
                vis_safe,
                dots,
                culled,
            } => {
                let color = faded(color, *opacity);
                if color & 255 == 0 {
                    return Ok(());
                }
                let area = if *is_identity {
                    frame
                } else {
                    transform.bounds(frame)
                };
                if batch.depth == 0 {
                    emit_plain(stage, *visible, dots, culled, batch.blend, area, color);
                    return Ok(());
                }
                let edges = Edges::frame(area).device(*scale, false);
                if *no_blend
                    && edges.left >= vis_safe.left
                    && edges.right <= vis_safe.right
                    && edges.top >= vis_safe.top
                    && edges.bottom <= vis_safe.bottom
                    && edges.right > edges.left
                    && edges.bottom > edges.top
                {
                    let (x, y, w, h) = if *unit_scale {
                        (
                            edges.left as f32,
                            edges.top as f32,
                            (edges.right - edges.left) as f32,
                            (edges.bottom - edges.top) as f32,
                        )
                    } else {
                        let x = edges.left / *scale;
                        let y = edges.top / *scale;
                        (
                            x as f32,
                            y as f32,
                            (edges.right / *scale - x) as f32,
                            (edges.bottom / *scale - y) as f32,
                        )
                    };
                    dots.push(LoomSpeck { x, y, w, h, color });
                    return Ok(());
                }
                if !edges.positive()
                    || edges.right <= outer.left
                    || edges.left >= outer.right
                    || edges.bottom <= outer.top
                    || edges.top >= outer.bottom
                {
                    return Ok(());
                }
                let inside_safe = edges.left >= safe.left
                    && edges.right <= safe.right
                    && edges.top >= safe.top
                    && edges.bottom <= safe.bottom;
                let reaches = !inside_safe
                    && batch.clips[..batch.depth].iter().any(|clip| {
                        let shared = edges.intersect(clip.rect);
                        shared.positive() && clip.reaches(shared)
                    });
                if !reaches {
                    emit_plain(
                        stage,
                        *visible,
                        dots,
                        culled,
                        batch.blend,
                        edges.points(*scale),
                        color,
                    );
                    return Ok(());
                }
                flush_dots(stage, *visible, dots);
                let quad = Quad {
                    shape: BoxShape { frame: area, ..Default::default() },
                    color,
                    ..Default::default()
                };
                let cut = Cut {
                    view: RoundedRect {
                        rect: edges,
                        radii: [0.; 4],
                        smooth: false,
                    },
                    mask: None,
                    border: 0.,
                    stops: [0., 1.],
                    quad,
                };
                let start = stage.frame.items.len();
                batch.cut(stage, cut, 1., batch.depth)?;
                batch.remember(stage, start, quad, 1.);
                Ok(())
            }
        }
    }

    fn finish(&mut self) {
        if let PlainTarget::Straight {
            stage,
            visible,
            dots,
            culled,
            ..
        } = &mut self.target
        {
            flush_dots(stage, *visible, dots);
            let taken = std::mem::take(dots);
            stage.return_specks(taken);
            if *culled {
                stage.replay.cull(Some(visible));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Cut {
    quad: Quad,
    view: RoundedRect,
    mask: Option<Edges>,
    border: f64,
    stops: [f64; 2],
}

impl Cut {
    fn inside(mut self, area: Edges) -> Self {
        self.mask = Some(self.mask.map_or(area, |m| m.intersect(area)));
        self
    }

    fn fit(mut self, area: RoundedRect) -> Self {
        if let Some(g) = self.quad.gradient {
            let [start, scale] = self.view.rect.rebase(area.rect, f64::from(g.angle));
            self.stops = [start + self.stops[0] * scale, self.stops[1] * scale];
        }
        self.view = area;
        self
    }
}

impl<'b> Batch<'b> {
    pub(super) fn plain_quads(
        &mut self,
        transform: Affine,
        opacity: f64,
        count_hint: usize,
        emit: impl FnOnce(&mut PlainQuads<'_, 'b, '_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if opacity <= 0. {
            return Ok(());
        }
        if !transform.straight() {
            let visible = stage(|s| s.visible_clip(None).is_some());
            if !visible {
                return Ok(());
            }
            let mut target = PlainQuads {
                target: PlainTarget::Turned {
                    batch: self,
                    transform,
                    opacity,
                },
            };
            return emit(&mut target);
        }
        stage(|stage| {
            let Some(visible) = stage.visible_clip(None) else {
                return Ok(());
            };
            let scale = f64::from(stage.scale);
            let mut outer = Edges {
                left: f64::NEG_INFINITY,
                top: f64::NEG_INFINITY,
                right: f64::INFINITY,
                bottom: f64::INFINITY,
            };
            let mut safe = outer;
            if self.depth > 0 {
                for clip in &self.clips[..self.depth] {
                    outer = outer.intersect(clip.rect);
                    let r = clip.radii.into_iter().fold(0., f64::max);
                    safe = safe.intersect(Edges {
                        left: clip.rect.left + r,
                        top: clip.rect.top + r,
                        right: clip.rect.right - r,
                        bottom: clip.rect.bottom - r,
                    });
                }
                if !outer.positive() {
                    stage.replay.cull(Some(&visible));
                    return Ok(());
                }
            }
            let vis_safe = safe.intersect(Edges {
                left: f64::from(f32::from(visible.origin.x)) * scale + 1.,
                top: f64::from(f32::from(visible.origin.y)) * scale + 1.,
                right: f64::from(f32::from(visible.origin.x + visible.size.width)) * scale - 1.,
                bottom: f64::from(f32::from(visible.origin.y + visible.size.height)) * scale - 1.,
            });
            let reserve = count_hint.min(MAX_ITEMS);
            let no_blend = self.blend.is_none();
            let dots = if no_blend {
                let mut pooled = stage.take_specks();
                if pooled.capacity() < reserve {
                    pooled.reserve(reserve - pooled.len());
                }
                pooled
            } else {
                stage.frame.items.reserve(reserve);
                Vec::new()
            };
            let mut target = PlainQuads {
                target: PlainTarget::Straight {
                    batch: self,
                    stage,
                    transform,
                    is_identity: transform == Affine::IDENTITY,
                    opacity,
                    scale,
                    unit_scale: scale == 1.0,
                    no_blend,
                    visible,
                    outer,
                    safe,
                    vis_safe,
                    dots,
                    culled: false,
                },
            };
            let res = emit(&mut target);
            target.finish();
            res
        })
    }

    pub(super) fn quad(
        &mut self,
        stage: &mut Stage,
        quad: Quad,
        opacity: f64,
    ) -> Result<(), Error> {
        if self.depth == 0 {
            self.emit(stage, quad, opacity, [0., 1.]);
            return Ok(());
        }
        let scale = f64::from(stage.scale);
        let cut = Cut {
            view: RoundedRect::pixels(quad.shape, scale),
            mask: None,
            border: if quad.border > 0. {
                (f64::from(quad.border) * scale - 0.5).ceil().max(1.)
            } else {
                0.
            },
            stops: [0., 1.],
            quad,
        };
        let start = stage.frame.items.len();
        self.cut(stage, cut, opacity, self.depth)?;
        self.remember(stage, start, quad, opacity);
        Ok(())
    }

    fn ramp(&self, quad: Quad, opacity: f64) -> Option<std::rc::Rc<Ramp>> {
        let gradient = quad.gradient?;
        let stops = gradient.stops.slice(self.list.stops).filter(|stops| stops.len() > 1)?;
        let stops = stops.iter().map(|stop| (stop.at, rgba(faded(stop.color, opacity)).into())).collect();
        Some(std::rc::Rc::new((gradient.angle, stops)))
    }

    fn remember(&mut self, stage: &Stage, start: usize, quad: Quad, opacity: f64) {
        if !self.keeps_wholes || self.blend.is_some() {
            return;
        }
        let (items, ramp) = (&stage.frame.items[start..], self.ramp(quad, opacity));
        let look = match quad.gradient {
            None => look(items),
            Some(_) => ramp.as_ref().and_then(|_| places(items)),
        };
        if let Some(look) = look {
            self.wholes.push(Whole {
                items: start..stage.frame.items.len(),
                quad,
                opacity,
                depth: self.depth,
                round: self.innermost(),
                clips: (stage.clips.len(), stage.clips.last().copied()),
                opened: self.opened.clone(),
                look,
                ramp,
                inner: None,
            });
        }
    }

    pub(super) fn innermost(&self) -> Option<RoundedRect> {
        self.clips[..self.depth].last().copied()
    }

    fn cut(
        &mut self,
        stage: &mut Stage,
        cut: Cut,
        opacity: f64,
        depth: usize,
    ) -> Result<(), Error> {
        #[cfg(test)]
        CUT_CALLS.with(|c| c.set(c.get() + 1));
        if cut.mask.is_some_and(|m| !m.positive()) {
            return Ok(());
        }
        if depth == 0 {
            let scale = f64::from(stage.scale);
            let mut quad = cut.quad;
            quad.shape = cut.view.points(scale);
            quad.border = (cut.border / scale) as f32;
            self.spend(1)?;
            if quad
                .gradient
                .is_some_and(|g| stage.frame.stops.len() + g.stops.count as usize > 1 << 20)
            {
                return Err(Error::Limit);
            }
            if let Some(area) = cut.mask {
                let [x, y, w, h] = placement(area.points(scale));
                let mask = rect(x, y, w, h);
                let clip = stage.clips.last().map_or(mask, |c| c.intersect(&mask));
                stage.clips.push(clip);
            }
            self.emit(stage, quad, opacity, cut.stops);
            if cut.mask.is_some() {
                stage.clips.pop();
            }
            return Ok(());
        }
        let clip = self.clips[depth - 1];
        let rest = depth - 1;
        let (shape, exact) = clip.quad(cut.view);
        if !shape.rect.positive() {
            return Ok(());
        }
        let view = cut.view.rect;
        if exact && (cut.border == 0. || shape.rect == view) {
            return self.cut(stage, cut.fit(shape), opacity, rest);
        }
        if clip
            .pieces(cut.view, |_, own| if own { Ok(()) } else { Err(()) })
            .is_ok()
        {
            return self.cut(stage, cut, opacity, rest);
        }
        let mut outer = cut.fit(clip);
        outer.border = 0.;
        let line = cut.border;
        let top = view.top + line;
        let bottom = view.bottom - line;
        clip.pieces(cut.view, |area, own| {
            if own {
                return self.cut(stage, cut.inside(area), opacity, rest);
            }
            let mut part = outer.inside(area);
            self.cut(stage, part, opacity, rest)?;
            if line > 0. {
                part.quad.color = part.quad.border_color;
                part.quad.gradient = None;
                for edge in [
                    Edges {
                        bottom: top,
                        ..view
                    },
                    Edges {
                        top: bottom,
                        ..view
                    },
                    Edges {
                        top,
                        bottom,
                        right: view.left + line,
                        ..view
                    },
                    Edges {
                        top,
                        bottom,
                        left: view.right - line,
                        ..view
                    },
                ] {
                    self.cut(stage, part.inside(edge), opacity, rest)?;
                }
            }
            Ok(())
        })
    }
}
