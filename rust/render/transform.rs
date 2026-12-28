use super::super::{self as host, Step};
use super::{Batch, Command, Error, Layer, PathStyle, Quad, faded, stage};
use loom_render::geometry::Affine;

pub(super) fn contour(q: Quad, inset: f64, transform: Affine) {
    let point = |x, y| {
        let (x, y) = transform.apply(x, y);
        [host::finite(x as f32), host::finite(y as f32)]
    };
    host::loom_path_begin();
    stage(|s| {
        loom_render::glass::rounded_contour(q.shape, inset, |verb, points| {
            let step = match verb {
                0 => {
                    let [x, y] = point(points[0], points[1]);
                    Step::Move(x, y)
                }
                1 => {
                    let [x, y] = point(points[0], points[1]);
                    Step::Line(x, y)
                }
                3 => {
                    let [ax, ay] = point(points[0], points[1]);
                    let [bx, by] = point(points[2], points[3]);
                    let [x, y] = point(points[4], points[5]);
                    Step::Cubic([ax, ay, bx, by, x, y])
                }
                _ => Step::Close,
            };
            s.steps.push(step);
        });
    });
}

impl Batch<'_> {
    pub(super) fn gradient_picture(
        &mut self,
        i: u32,
        transform: Affine,
        opacity: f64,
    ) -> Result<(), Error> {
        let p = self.list.gradients[i as usize];
        let scale = stage(|s| f64::from(s.scale));
        let Some(placed) =
            p.clipped_placement(transform, opacity, &self.clips[..self.depth], scale)
        else {
            return Ok(());
        };
        if placed.transformed && p.radius.is_some() {
            let unclipped = transform.bounds(p.shape.frame);
            if unclipped.width * unclipped.height * scale * scale > 65_536.
                && p.contained_ellipse()
            {
                return self.rings(p, transform, opacity);
            }
        }
        self.brush(p.gradient, if p.radius.is_some() { 1. } else { opacity })?;
        if !host::conic::placed(placed) {
            if p.radius.is_some() {
                return self.rings(p, transform, opacity);
            }
            if let Some(stop) = p
                .gradient
                .stops
                .slice(self.list.stops)
                .and_then(|s| s.last())
            {
                let q = Quad {
                    shape: p.shape,
                    color: stop.color,
                    ..Default::default()
                };
                if transform.straight() {
                    let mut quad = q;
                    quad.shape.frame = transform.bounds(q.shape.frame);
                    quad.shape.radii = q
                        .shape
                        .radii
                        .map(|r| (f64::from(r) * transform.magnitude()) as f32);
                    stage(|s| self.quad(s, quad, opacity))?;
                } else {
                    contour(q, 0., transform);
                    host::loom_path_fill(faded(q.color, opacity), false);
                }
            }
        }
        Ok(())
    }

    pub(super) fn exact_quad(
        &mut self,
        mut q: Quad,
        transform: Affine,
        opacity: f64,
    ) -> Result<(), Error> {
        let scale = transform.magnitude();
        if transform.straight() && !q.shape.needs_contour() {
            q.shape.frame = transform.bounds(q.shape.frame);
            q.shape.radii = q.shape.radii.map(|value| (f64::from(value) * scale) as f32);
            q.border = (f64::from(q.border) * scale) as f32;
            stage(|s| self.quad(s, q, opacity))?;
            return Ok(());
        }
        if q.color & 255 != 0 || q.gradient.is_some() {
            contour(q, 0., transform);
            if let Some(gradient) = q.gradient {
                self.brush(gradient, opacity)?;
            }
            host::loom_path_fill(faded(q.color, opacity), false);
        }
        if q.border > 0. {
            contour(q, f64::from(q.border) / 2., transform);
            host::loom_path_stroke(
                faded(q.border_color, opacity),
                (f64::from(q.border) * scale) as f32,
                0,
                0,
            );
        }
        Ok(())
    }

    pub(super) fn exact(
        &mut self,
        transform: Affine,
        children: &[Command],
        opacity: f64,
    ) -> Result<(), Error> {
        let mut commands = children;
        let scale = transform.magnitude();
        let straight = transform.straight();
        while let Some((&command, rest)) = commands.split_first() {
            self.spend(1)?;
            commands = rest;
            match command {
                Command::Layers(range) => super::runtime_batch::layers(
                    self,
                    self.runtime.ok_or(Error::Resource)?,
                    range,
                    opacity,
                    Some(transform),
                )?,
                Command::Group { layer, children } => {
                    let (inside, after) = rest.split_at(children as usize);
                    let layer = match self.list.layers[layer as usize] {
                        Layer::Composite(bounds) => Layer::Composite(transform.bounds(bounds)),
                        Layer::Cut { bounds, mode } => Layer::Cut {
                            bounds: transform.bounds(bounds),
                            mode,
                        },
                        Layer::Mask { bounds, content } => Layer::Mask {
                            bounds: transform.bounds(bounds),
                            content,
                        },
                        Layer::Clip(f) if straight => Layer::Clip(transform.bounds(f)),
                        Layer::RoundedClip(mut s) if straight => {
                            s.frame = transform.bounds(s.frame);
                            s.radii = s.radii.map(|r| (f64::from(r) * scale) as f32);
                            Layer::RoundedClip(s)
                        }
                        Layer::Clip(_) | Layer::RoundedClip(_) => return Err(Error::Effect),
                        Layer::Transform(t) => Layer::Transform(t.then(transform)),
                        Layer::Blur(sigma) => Layer::Blur((f64::from(sigma) * scale) as f32),
                        Layer::ContentShadow {
                            offset,
                            sigma,
                            color,
                        } => {
                            let [dx, dy] = offset.map(f64::from);
                            Layer::ContentShadow {
                                offset: [
                                    (dx * transform.a + dy * transform.c) as f32,
                                    (dx * transform.b + dy * transform.d) as f32,
                                ],
                                sigma: (f64::from(sigma) * scale) as f32,
                                color,
                            }
                        }
                        layer => layer,
                    };
                    self.group(layer, inside, opacity, Some(transform))?;
                    commands = after;
                }
                Command::Shadow(i) => {
                    self.exact_shadow(self.list.shadows[i as usize], transform, opacity)?
                }
                Command::Text(i) => {
                    self.text(self.list.text[i as usize].transformed(transform)?, opacity)?;
                }
                Command::Glass(i)
                    if !self.effects || self.list.glass[i as usize].program.count == 0 =>
                {
                    let g = self.list.glass[i as usize];
                    if let Some(shadow) = g.shadow() {
                        self.exact_shadow(shadow, transform, opacity)?;
                    }
                    self.exact_quad(g.panel, transform, opacity)?;
                }
                Command::Quad(i) => {
                    self.exact_quad(self.list.quads[i as usize], transform, opacity)?;
                }
                Command::Path(i) => {
                    let mut path = self.list.paths[i as usize];
                    path.transform = path.transform.then(transform);
                    if let PathStyle::Stroke { width, .. } = &mut path.style {
                        *width = (f64::from(*width) * scale) as f32;
                    }
                    self.path(path, opacity, scale as f32)?;
                }
                Command::GradientPicture(i) => self.gradient_picture(i, transform, opacity)?,
                Command::Picture(i) => {
                    self.picture(
                        self.sampled(i, transform.magnitude()).transformed(transform),
                        opacity,
                    )?;
                }
                _ => return Err(Error::Effect),
            }
        }
        Ok(())
    }
    fn exact_shadow(
        &mut self,
        mut s: super::Shadow,
        transform: Affine,
        opacity: f64,
    ) -> Result<(), Error> {
        let scale = transform.magnitude();
        let straight = transform.straight();
        s.blur = (f64::from(s.blur) * scale) as f32;
        if straight {
            s.shape.frame = transform.bounds(s.shape.frame);
            s.shape.radii = s.shape.radii.map(|r| (f64::from(r) * scale) as f32);
            s.offset = s.offset.map(|v| (f64::from(v) * scale) as f32);
            s.spread = (f64::from(s.spread) * scale) as f32;
            self.shadow(s, opacity);
        } else if !s.inset && s.spread == 0. {
            s.shape.frame.x += f64::from(s.offset[0]);
            s.shape.frame.y += f64::from(s.offset[1]);
            host::soft::loom_blur_begin();
            self.exact_quad(
                Quad {
                    shape: s.shape,
                    color: s.color,
                    ..Default::default()
                },
                transform,
                opacity,
            )?;
            host::soft::loom_blur_end(s.blur);
        } else {
            return Err(Error::Effect);
        }
        Ok(())
    }
}
