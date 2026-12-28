use super::super::{self as host, Step};
use super::{Batch, Command, Error, Glass, Layer, PathStyle, Quad, faded, stage};
use loom_render::geometry::Affine;

pub(super) fn contour(q: Quad, inset: f64, transform: Affine) {
    host::loom_path_begin();
    append_contour(q.shape, inset, transform);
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
        // A border wider than the box has no inner outline to follow.
        let frame = q.shape.frame;
        if q.border > 0. && f64::from(q.border) <= frame.width.min(frame.height) {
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
                        Layer::Clip(f) => {
                            let shape = loom_render::list::BoxShape {
                                frame: f,
                                ..Default::default()
                            };
                            self.masked_contour(shape, transform, |batch| {
                                batch.exact(transform, inside, opacity)
                            })?;
                            commands = after;
                            continue;
                        }
                        Layer::RoundedClip(shape) => {
                            self.masked_contour(shape, transform, |batch| {
                                batch.exact(transform, inside, opacity)
                            })?;
                            commands = after;
                            continue;
                        }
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
                    self.exact_glass(self.list.glass[i as usize], transform, opacity)?;
                }
                Command::Backdrop(i) => {
                    self.exact_glass(self.list.backdrops[i as usize].plate, transform, opacity)?;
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

    fn exact_glass(&mut self, glass: Glass, transform: Affine, opacity: f64) -> Result<(), Error> {
        if let Some(shadow) = glass.shadow() {
            self.exact_shadow(shadow, transform, opacity)?;
        }
        self.exact_quad(glass.panel, transform, opacity)
    }

    fn masked_contour(
        &mut self,
        shape: loom_render::list::BoxShape,
        transform: Affine,
        body: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if shape.frame.width <= 0. || shape.frame.height <= 0. {
            return Ok(());
        }
        let scale = stage(|s| f64::from(s.scale));
        let bounds = transform.bounds(shape.frame);
        let area = loom_render::geometry::Edges::frame(bounds).device(scale, false);
        if !area.positive() {
            return Ok(());
        }
        let x = ((area.left - 1.) / scale) as f32;
        let y = ((area.top - 1.) / scale) as f32;
        let width = ((area.right - area.left + 2.) / scale) as f32;
        let height = ((area.bottom - area.top + 2.) / scale) as f32;
        if !host::loom_group_begin(x, y, width, height, false) {
            let visible = stage(|s| {
                s.clips
                    .last()
                    .is_some_and(|clip| clip.intersects(&super::rect(x, y, width, height)))
            });
            return if visible { Err(Error::Effect) } else { Ok(()) };
        }
        body(self)?;
        host::loom_group_next();
        let saved = self.clips;
        let depth = self.depth;
        self.depth = 0;
        contour(
            Quad {
                shape,
                color: u32::MAX,
                ..Default::default()
            },
            0.,
            transform,
        );
        host::loom_path_fill(u32::MAX, false);
        self.clips = saved;
        self.depth = depth;
        if !host::loom_group_end(0, 1.) {
            return Err(Error::Effect);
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
        let local_blur = f64::from(s.blur);
        s.blur = (local_blur * scale) as f32;
        if straight {
            s.shape.frame = transform.bounds(s.shape.frame);
            s.shape.radii = s.shape.radii.map(|r| (f64::from(r) * scale) as f32);
            s.offset = s.offset.map(|v| (f64::from(v) * scale) as f32);
            s.spread = (f64::from(s.spread) * scale) as f32;
            self.shadow(s, opacity);
            return Ok(());
        }
        if !s.inset {
            let spread = f64::from(s.spread);
            s.shape.frame.x += f64::from(s.offset[0]) - spread;
            s.shape.frame.y += f64::from(s.offset[1]) - spread;
            s.shape.frame.width += 2. * spread;
            s.shape.frame.height += 2. * spread;
            if s.shape.frame.width <= 0. || s.shape.frame.height <= 0. {
                return Ok(());
            }
            if s.spread != 0. {
                s.shape.radii = s.shape.radii.map(|r| spread_corner_radius(r, s.spread));
            }
            let quad = Quad {
                shape: s.shape,
                color: s.color,
                ..Default::default()
            };
            if s.blur > 0. {
                host::soft::loom_blur_begin();
                self.exact_quad(quad, transform, opacity)?;
                host::soft::loom_blur_end(s.blur);
            } else {
                self.exact_quad(quad, transform, opacity)?;
            }
            return Ok(());
        }
        let color = faded(s.color, opacity);
        if color & 255 == 0 {
            return Ok(());
        }
        let spread = f64::from(s.spread);
        let mut hole = s.shape;
        hole.frame.x += f64::from(s.offset[0]) + spread;
        hole.frame.y += f64::from(s.offset[1]) + spread;
        hole.frame.width -= 2. * spread;
        hole.frame.height -= 2. * spread;
        hole.radii = hole.radii.map(|r| spread_corner_radius(r, -s.spread));
        self.masked_contour(s.shape, transform, |batch| {
            if hole.frame.width <= 0. || hole.frame.height <= 0. {
                return batch.exact_quad(
                    Quad {
                        shape: s.shape,
                        color: s.color,
                        ..Default::default()
                    },
                    transform,
                    opacity,
                );
            }
            let reach = f64::from(s.offset[0])
                .abs()
                .max(f64::from(s.offset[1]).abs());
            let pad = (3. * local_blur + reach + spread.abs() + 4.).max(4.);
            let outer = loom_render::list::BoxShape {
                frame: loom_render::Frame {
                    x: s.shape.frame.x - pad,
                    y: s.shape.frame.y - pad,
                    width: s.shape.frame.width + 2. * pad,
                    height: s.shape.frame.height + 2. * pad,
                },
                ..Default::default()
            };
            if s.blur > 0. {
                host::soft::loom_blur_begin();
            }
            host::loom_path_begin();
            append_contour(outer, 0., transform);
            append_contour(hole, 0., transform);
            host::loom_path_fill(color, true);
            if s.blur > 0. {
                host::soft::loom_blur_end(s.blur);
            }
            Ok(())
        })
    }
}

fn spread_corner_radius(radius: f32, spread: f32) -> f32 {
    let growth = if radius < spread {
        1. + (radius / spread - 1.).powi(3)
    } else {
        1.
    };
    (radius + spread * growth).max(0.)
}

fn append_contour(shape: loom_render::list::BoxShape, inset: f64, transform: Affine) {
    let point = |x, y| {
        let (x, y) = transform.apply(x, y);
        [host::finite(x as f32), host::finite(y as f32)]
    };
    stage(|s| {
        loom_render::glass::rounded_contour(shape, inset, |verb, points| {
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
