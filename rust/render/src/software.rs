use crate::{
    Frame,
    clip::RoundedRect,
    geometry::{Affine, Edges},
    list::{Backdrop, BoxShape, Command, DisplayList, Error, Layer, Quad, Surface},
    picture_layer::{CornerClip, PictureLayer},
    runtime::{Display, RuntimeFrame, packed},
};
use loom_pixels::{Area, Outline, Place, Round, polygon_coverage, round_coverage};

mod blend;
mod blur;
mod glass;
mod gradients;
mod layers;
mod lens;
mod path;
mod pictures;
mod pixels;
mod shadow;
mod text;
mod vector;
pub use vector::{vector_pixels, vector_pixels_stroked};
pub use pictures::{Bitmap, PictureSource};
pub use loom_pixels::EdgeWidth;
pub use text::{Glyph, GlyphMask, GlyphPicture, GlyphSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintError {
    Invalid(Error),
    Unsupported(&'static str),
}

impl From<Error> for PaintError {
    fn from(error: Error) -> Self {
        Self::Invalid(error)
    }
}

pub fn paint(
    surface: Surface,
    list: DisplayList<'_>,
    content: &Display,
) -> Result<PictureLayer, PaintError> {
    let runtime = RuntimeFrame {
        display: content,
        resources: &(),
    };
    render(surface, list, runtime, None, None, None, None)
}

pub fn paint_with_text(
    surface: Surface,
    list: DisplayList<'_>,
    runtime: RuntimeFrame<'_>,
    glyphs: &dyn GlyphSource,
) -> Result<PictureLayer, PaintError> {
    render(surface, list, runtime, Some(glyphs), None, None, None)
}

pub fn paint_with_pictures(
    surface: Surface,
    list: DisplayList<'_>,
    runtime: RuntimeFrame<'_>,
    glyphs: Option<&dyn GlyphSource>,
    pictures: &dyn PictureSource,
) -> Result<PictureLayer, PaintError> {
    render(surface, list, runtime, glyphs, Some(pictures), None, None)
}

pub fn paint_on_background(
    surface: Surface,
    list: DisplayList<'_>,
    runtime: RuntimeFrame<'_>,
    glyphs: &dyn GlyphSource,
    pictures: &dyn PictureSource,
    background: Option<[f32; 4]>,
) -> Result<PictureLayer, PaintError> {
    render(
        surface,
        list,
        runtime,
        Some(glyphs),
        Some(pictures),
        background,
        None,
    )
}

fn render(
    surface: Surface,
    list: DisplayList<'_>,
    runtime: RuntimeFrame<'_>,
    glyphs: Option<&dyn GlyphSource>,
    pictures: Option<&dyn PictureSource>,
    background: Option<[f32; 4]>,
    shades: Option<&crate::vector::Shades<'_>>,
) -> Result<PictureLayer, PaintError> {
    surface.validate()?;
    runtime.compose(list).validate()?;
    let frame = Frame {
        width: f64::from((surface.width * surface.scale).ceil()),
        height: f64::from((surface.height * surface.scale).ceil()),
        ..Default::default()
    };
    let mut image = PictureLayer::covering(frame)?;
    if let Some([r, g, b, a]) = background {
        image.fill_round(
            CornerClip {
                frame,
                radius: 0.,
                corners: [false; 4],
                smooth: false,
            },
            None,
            Affine::IDENTITY,
            [b * a, g * a, r * a, a],
        )?;
    }
    let painter = Painter {
        list,
        runtime,
        glyphs,
        pictures,
        shades,
        scale: surface.scale.into(),
        page_scale: surface.scale.into(),
        fade: 1.,
        effects: surface.effects,
        rounded_clip: false,
        transformed: false,
        placed: false,
        moved: Affine::IDENTITY,
        projected: false,
        depth: 0,
        flat_frost: false,
        behind: None,
    };
    painter.draw(&mut image, list.commands, Edges::frame(frame))?;
    Ok(image)
}

#[derive(Clone, Copy)]
struct Behind<'a> {
    layer: &'a PictureLayer,
    place: Affine,
    parent: Option<&'a Behind<'a>>,
}

#[derive(Clone, Copy)]
struct Painter<'a> {
    list: DisplayList<'a>,
    runtime: RuntimeFrame<'a>,
    glyphs: Option<&'a dyn GlyphSource>,
    pictures: Option<&'a dyn PictureSource>,
    shades: Option<&'a crate::vector::Shades<'a>>,
    scale: f64,
    page_scale: f64,
    fade: f32,
    effects: bool,
    rounded_clip: bool,
    transformed: bool,
    placed: bool,
    moved: Affine,
    projected: bool,
    depth: usize,
    flat_frost: bool,
    behind: Option<&'a Behind<'a>>,
}

impl<'a> Painter<'a> {
    pub(super) fn listing<'b>(&self, list: DisplayList<'b>) -> Painter<'b>
    where
        'a: 'b,
    {
        Painter {
            list,
            runtime: self.runtime,
            glyphs: self.glyphs,
            pictures: self.pictures,
            shades: None,
            scale: self.scale,
            page_scale: self.page_scale,
            fade: self.fade,
            effects: self.effects,
            rounded_clip: self.rounded_clip,
            transformed: self.transformed,
            placed: self.placed,
            moved: Affine::IDENTITY,
            projected: self.projected,
            depth: self.depth,
            flat_frost: self.flat_frost,
            behind: self.behind,
        }
    }

    pub(super) fn under<'b>(&self, behind: &'b Behind<'b>) -> Painter<'b>
    where
        'a: 'b,
    {
        Painter {
            list: self.list,
            runtime: self.runtime,
            glyphs: self.glyphs,
            pictures: self.pictures,
            shades: self.shades,
            scale: self.scale,
            page_scale: self.page_scale,
            fade: self.fade,
            effects: self.effects,
            rounded_clip: self.rounded_clip,
            transformed: self.transformed,
            placed: self.placed,
            moved: self.moved,
            projected: self.projected,
            depth: self.depth,
            flat_frost: self.flat_frost,
            behind: Some(behind),
        }
    }

    fn draw(
        &self,
        image: &mut PictureLayer,
        mut commands: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        while let Some((&command, rest)) = commands.split_first() {
            commands = rest;
            if self.fade < 1. && !matches!(command, Command::Group { .. }) && !self.has_pieces(&[command])? {
                self.faded(image, command, clip)?;
                continue;
            }
            match command {
                Command::Quad(i) => {
                    let mut quad = self.list.quads[i as usize].transformed(self.moved);
                    if !self.transformed && self.list.whole.quads.get(i as usize) == Some(&true) {
                        quad = quad.on_pixels(self.scale);
                    }
                    self.quad(image, quad, clip)?;
                }
                Command::Group { layer, children } => {
                    let (group, tail) = rest.split_at(children as usize);
                    self.group(image, layer, group, clip)?;
                    commands = tail;
                }
                Command::Layers(range) => {
                    for i in range.start..range.start + range.count {
                        self.display_layer(image, i as usize, clip)?;
                    }
                }
                Command::Text(i) => {
                    self.line(image, self.list.text[i as usize].transformed(self.moved)?, clip)?;
                }
                Command::Picture(i) => {
                    self.picture(image, self.list.pictures[i as usize].transformed(self.moved), clip)?;
                }
                Command::Pixels(i) => self.pixels(image, &self.list.pixels[i as usize], clip)?,
                Command::ShaderFill(i) => {
                    self.shader_fill(image, self.list.shader_fills[i as usize], clip)?
                }
                Command::GradientPicture(i) => {
                    let mut picture = self.list.gradients[i as usize];
                    picture.shape = picture.shape.transformed(self.moved);
                    self.gradient_picture(image, picture, clip)?
                }
                Command::Path(i) => self.path(image, i as usize, clip)?,
                Command::Glass(i) => self.glass(image, self.list.glass[i as usize], clip)?,
                Command::Backdrop(i) => {
                    let Backdrop { shape, frost, plate } = self.list.backdrops[i as usize];
                    if !self.effects || !self.frost(image, shape, frost, clip)? {
                        self.glass(image, plate, clip)?;
                    }
                }
                Command::Shadow(i) => {
                    self.box_shadow(image, self.list.shadows[i as usize].transformed(self.moved), clip)?;
                }
            }
        }
        Ok(())
    }

    fn group(
        &self,
        image: &mut PictureLayer,
        layer: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let effect = self.shades.and_then(|shades| shades.effects.get(&layer));
        let whole = self.list.whole.layers.get(layer as usize) == Some(&true);
        let mut layer = self.list.layers[layer as usize];
        if self.moved != Affine::IDENTITY {
            layer = layer.transformed(self.moved);
        }
        let (bounds, mask, opacity) = match layer {
            Layer::Clip(frame) => {
                let part = clip.intersect(self.clip_edges(frame, whole));
                if integral(part) {
                    return self.draw(image, children, part);
                }
                (part, None, 1.)
            }
            Layer::RoundedClip(shape) => {
                let mask = self.shape(shape)?;
                (clip.intersect(mask.rect), Some(mask), 1.)
            }
            Layer::Opacity(1.) if effect.is_none() => return self.draw(image, children, clip),
            Layer::Opacity(alpha) if effect.is_none() && self.has_pieces(children)? => {
                return Self { fade: self.fade * alpha, ..*self }.draw(image, children, clip);
            }
            Layer::Opacity(alpha) => (effect.map_or(clip, |e| clip.intersect(e.bounds)), None, alpha),
            Layer::Composite(frame) => (
                clip.intersect(Edges::frame(frame).device(self.scale, false)),
                None,
                1.,
            ),
            Layer::Transform(t) | Layer::Place(t)
                if t == Affine::IDENTITY || matches!(layer, Layer::Place(_)) && self.moves_apart(children) =>
            {
                return Self { placed: true, moved: t, ..*self }.draw(image, children, clip);
            }
            Layer::Transform(t) | Layer::Place(t) => {
                if let Some((&Command::Group { layer, children: count }, inner)) = children.split_first()
                    && inner.len() == count as usize
                    && let Layer::Transform(first) | Layer::Place(first) = self.list.layers[layer as usize]
                    && first.then(t) == Affine::IDENTITY
                {
                    return Self { placed: true, moved: Affine::IDENTITY, ..*self }.draw(image, inner, clip);
                }
                return Self {
                    transformed: true,
                    placed: true,
                    moved: Affine::IDENTITY,
                    flat_frost: self.flat_frost || !t.straight() || t.inverse().is_none(),
                    ..*self
                }
                .turned(image, t, children, clip);
            }
            Layer::Project(projection) => {
                return Self {
                    transformed: true,
                    placed: true,
                    projected: true,
                    flat_frost: true,
                    ..*self
                }
                .projected(image, projection, children, clip);
            }
            Layer::Mask { content, bounds } => return self.masked(image, content, bounds, children, clip),
            Layer::Strips { content } => return self.strips(image, content, children, clip),
            Layer::Cut { bounds, mode } => return self.cut(image, bounds, mode, children, clip),
            Layer::CrossFade { before, progress } => {
                return self.crossed(image, before, progress, children, clip);
            }
            Layer::Blur(sigma) => return self.blurred(image, sigma, children, clip),
            Layer::ContentShadow { offset, sigma, color } => {
                return self.shaded(image, offset, sigma, color, children, clip);
            }
            Layer::Blend { mode, linear } => return self.blended(image, mode, linear, children, clip),
            Layer::AlphaFilter { bounds, filter } => {
                return self.alpha_filter(image, bounds, filter, children, clip);
            }
            Layer::Shader { bounds, shader } => {
                return self.shader_effect(image, bounds, shader, children, clip);
            }
            Layer::FillBlur { shape, passes } => {
                return self.fill_blur(image, shape, passes, children, clip);
            }
        };
        if children.is_empty() || !bounds.positive() || opacity == 0. {
            return self.draw(image, children, Edges::default());
        }
        let mut group = PictureLayer::covering(effect.map_or(bounds, |e| e.bounds).points(1.))?;
        let area = group.area();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let behind = Behind {
            layer: &*image,
            place: Affine::IDENTITY,
            parent: self.behind,
        };
        Painter {
            rounded_clip: self.rounded_clip || mask.is_some(),
            ..self.under(&behind)
        }
        .draw(&mut group, children, whole)?;
        if let Some(effect) = effect {
            let size = [
                (whole.right - whole.left) as usize,
                (whole.bottom - whole.top) as usize,
            ];
            let mut output = vec![0; group.bgra().len()];
            if !crate::vector::effect_pixels::apply(group.bgra(), &mut output, size, effect.filter, &effect.place)
                || !group.ink().canvas_mut().replace_bytes(&output)
            {
                return Err(Error::Effect.into());
            }
        }
        if bounds != whole {
            let coverage = polygon_coverage(&[corners(bounds)], false, group.area());
            group.ink().canvas_mut().keep(&coverage);
        }
        if let Some(mask) = mask {
            let [tl, tr, br, bl] = mask.radii;
            let radii = [tl, tr, bl, br];
            for (i, &radius) in radii.iter().enumerate() {
                if radius > 0. && !radii[..i].contains(&radius) {
                    let corners = radii.map(|r| r == radius);
                    group.keep_corners_with(
                        CornerClip {
                            frame: mask.rect.points(1.),
                            radius,
                            corners,
                            smooth: mask.smooth,
                        },
                        Affine::IDENTITY,
                        self.edge_width(),
                    )?;
                }
            }
        }
        image.composite(&group, opacity)?;
        Ok(())
    }

    fn clip_edges(&self, frame: Frame, whole: bool) -> Edges {
        let edges = Edges::frame(frame).device(self.scale, !self.rounded_clip);
        if whole && !self.transformed { edges.outward() } else { edges }
    }

    fn moves_apart(&self, children: &[Command]) -> bool {
        self.shades.is_none()
            && children.iter().all(|&command| match command {
                Command::Layers(range) => (range.start..range.start + range.count).all(|i| {
                    let layers = &self.runtime.display.layers;
                    layers.get(i as usize).is_some_and(|layer| !self.runtime.has_hosted_content(layer.instance))
                }),
                Command::Group { layer, .. } => !matches!(
                    self.list.layers[layer as usize],
                    Layer::Project(_)
                        | Layer::Strips { .. }
                        | Layer::AlphaFilter { .. }
                        | Layer::Shader { .. }
                        | Layer::FillBlur { .. }
                ),
                Command::Quad(_)
                | Command::Text(_)
                | Command::Picture(_)
                | Command::GradientPicture(_)
                | Command::Path(_)
                | Command::Shadow(_) => true,
                Command::Pixels(_)
                | Command::Glass(_)
                | Command::Backdrop(_)
                | Command::ShaderFill(_) => false,
            })
    }

    fn edge_width(&self) -> EdgeWidth {
        self.pictures.map_or(EdgeWidth::Fixed, PictureSource::edge_width)
    }

    fn shape(&self, shape: BoxShape) -> Result<RoundedRect, PaintError> {
        let shape = RoundedRect::pixels(shape, self.scale);
        if !crate::list::frame_ok(shape.rect.points(1.)) {
            return Err(Error::Geometry.into());
        }
        Ok(shape)
    }

    fn quad(&self, image: &mut PictureLayer, quad: Quad, clip: Edges) -> Result<(), PaintError> {
        if let Some(gradient) = quad.gradient {
            return self.gradient_quad(image, quad, gradient, clip);
        }
        if quad.shape.needs_contour() {
            return self.contoured(image, quad, clip);
        }
        if quad.shape.radii == [0.; 4] && !self.rounded_clip {
            let rect = Edges::frame(quad.shape.frame).device(self.scale, true);
            return self.straight(image, quad, rect, clip);
        }
        let shape = self.shape(quad.shape)?;
        let part = clip.intersect(shape.rect);
        if !part.positive() {
            return Ok(());
        }
        if shape.radii == [0.; 4] && quad.border == 0. {
            if quad.color & 255 != 0 {
                let area = Outline::Rect([part.left, part.top, part.right, part.bottom]);
                image.ink().fill(&area, bgra(quad.color));
            }
            return Ok(());
        }
        let frame = shape.rect.points(1.);
        let middle = [frame.x + frame.width / 2., frame.y + frame.height / 2.];
        let edge = self.edge_width();
        let width = (f64::from(quad.border) * self.scale - 0.5).ceil().max(1.);
        let paint = |image: &mut PictureLayer, part: Edges, radius: f64| {
            if !part.positive() {
                return;
            }
            let area = Area {
                columns: part.left as i64..part.right as i64,
                rows: part.top as i64..part.bottom as i64,
            };
            let outer = Round {
                middle,
                size: [frame.width, frame.height],
                radius,
                corners: [true; 4],
                unit: 1.,
                continuous: shape.smooth,
            };
            let inverse = Place {
                a: 1.,
                b: 0.,
                c: 0.,
                d: 1.,
                tx: 0.,
                ty: 0.,
            };
            let inner = Round {
                size: outer.size.map(|v| (v - 2. * width).max(0.)),
                radius: (radius - width).max(0.),
                ..outer
            };
            let line = bgra(quad.border_color);
            let is_bordered = quad.border > 0. && line[3] > 0.;
            let canvas = image.ink().canvas_mut();
            if quad.color & 255 != 0 {
                let coverage = if is_bordered {
                    edge.coverage_below(&area, &inverse, &outer, &inner, line[3])
                } else {
                    edge.coverage(&area, &inverse, &outer, None)
                };
                canvas.fill(bgra(quad.color), &coverage);
            }
            if is_bordered {
                canvas.fill(line, &edge.coverage(&area, &inverse, &outer, Some(&inner)));
            }
        };
        let [tl, tr, br, bl] = shape.radii;
        if shape.radii == [tl; 4] {
            paint(image, part, tl);
        } else {
            let [x, y] = middle.map(f64::floor);
            for (left, right, top, bottom, radius) in [
                (part.left, x, part.top, y, tl),
                (x, part.right, part.top, y, tr),
                (part.left, x, y, part.bottom, bl),
                (x, part.right, y, part.bottom, br),
            ] {
                paint(
                    image,
                    part.intersect(Edges {
                        left,
                        top,
                        right,
                        bottom,
                    }),
                    radius,
                );
            }
        }
        Ok(())
    }

    fn straight(
        &self,
        image: &mut PictureLayer,
        quad: Quad,
        rect: Edges,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if !crate::list::frame_ok(rect.points(1.)) {
            return Err(Error::Geometry.into());
        }
        let part = rect.intersect(clip);
        if !part.positive() {
            return Ok(());
        }
        if quad.color & 255 != 0 {
            let area = Outline::Rect([part.left, part.top, part.right, part.bottom]);
            image.ink().fill(&area, bgra(quad.color));
        }
        if quad.border > 0. && quad.border_color & 255 != 0 {
            let width = f64::from(quad.border) * self.scale;
            let inner = Edges {
                left: rect.left + width,
                top: rect.top + width,
                right: rect.right - width,
                bottom: rect.bottom - width,
            }
            .intersect(part);
            let area = Area {
                columns: part.left.floor() as i64..part.right.ceil() as i64,
                rows: part.top.floor() as i64..part.bottom.ceil() as i64,
            };
            let paths = [
                corners(part),
                if inner.positive() {
                    corners(inner)
                } else {
                    Vec::new()
                },
            ];
            let mut coverage = polygon_coverage(&paths, true, &area);
            for run in &mut coverage.runs {
                run.value = (run.value * 255.).round() / 255.;
            }
            image
                .ink()
                .canvas_mut()
                .fill(bgra(quad.border_color), &coverage);
        }
        Ok(())
    }
}

fn integral(rect: Edges) -> bool {
    [rect.left, rect.top, rect.right, rect.bottom]
        .iter()
        .all(|v| v.fract() == 0.)
}

fn corners(rect: Edges) -> Vec<[f64; 2]> {
    vec![
        [rect.left, rect.top],
        [rect.right, rect.top],
        [rect.right, rect.bottom],
        [rect.left, rect.bottom],
    ]
}

fn bgra(color: u32) -> [f32; 4] {
    let [r, g, b, a] = color.to_be_bytes().map(|value| f32::from(value) / 255.);
    [b * a, g * a, r * a, a]
}

#[test]
fn software_background_is_premultiplied_bgra() {
    let surface = Surface {
        width: 1.,
        height: 1.,
        scale: 1.,
        effects: true,
    };
    let display = Display::default();
    let runtime = RuntimeFrame {
        display: &display,
        resources: &(),
    };
    let image = render(
        surface,
        DisplayList::default(),
        runtime,
        None,
        None,
        Some([1., 0.5, 0.25, 0.5]),
        None,
    )
    .unwrap();
    assert_eq!(image.bgra(), &[32, 64, 128, 128]);
}
