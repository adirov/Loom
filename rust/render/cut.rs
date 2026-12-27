use super::{Batch, Error, Quad, Stage, exit_groups::Whole, placement, rect};
use loom_render::{clip::RoundedRect, geometry::Edges};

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

impl Batch<'_> {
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
        let (start, clip) = (stage.frame.items.len(), stage.clips.last().copied());
        self.cut(stage, cut, opacity, self.depth)?;
        let items = start..stage.frame.items.len();
        if self.keeps_wholes
            && !items.is_empty()
            && quad.gradient.is_none()
            && self.clips[..self.depth].iter().any(|clip| clip.reaches(cut.view.rect))
        {
            self.wholes.push(Whole { items, quad, opacity, depth: self.depth, clip });
        }
        Ok(())
    }

    fn cut(
        &mut self,
        stage: &mut Stage,
        cut: Cut,
        opacity: f64,
        depth: usize,
    ) -> Result<(), Error> {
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
