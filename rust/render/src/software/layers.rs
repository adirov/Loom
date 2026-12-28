//! The layers of a group that move or mix what its children drew.

use super::{Painter, PaintError, corners, integral};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    list::{Command, Cutout, Error, MAX_GROUP_DEPTH},
    picture_layer::PictureLayer,
    runtime::{DisplayLayer, Pose, RuntimeFrame, layer_pose},
};
use loom_pixels::{Area, Blur, Image, blur, floats, bytes, polygon_coverage};

impl<'a> Painter<'a> {
    /// The page a layer hosts: its layers are drawn upright into a layer of
    /// the size of the host's frame, which is laid on the picture at the
    /// frame's corner with the opacity of the host and cut by the frame and
    /// by `clip`. A corner between device pixels is refused, as the window
    /// draws the page there with edges of partial coverage.
    pub(super) fn hosted(
        &self,
        image: &mut PictureLayer,
        host: &DisplayLayer,
        page: RuntimeFrame<'a>,
        clip: Edges,
    ) -> Result<(), PaintError> {
        use PaintError::Unsupported;
        if self.depth >= MAX_GROUP_DEPTH {
            return Err(Error::Limit.into());
        }
        let pose = if self.transformed {
            Pose::default()
        } else {
            self.runtime
                .resources
                .layout()
                .map_or(Pose::default(), |layout| layer_pose(layout, host))
        };
        let transformed = pose != Pose::default();
        crate::runtime::Input::Runtime(page).validate()?;
        let place = Edges::frame(host.frame).device(self.scale, true);
        if !crate::list::frame_ok(place.points(1.)) {
            return Err(Error::Geometry.into());
        }
        let device = if transformed {
            let t = crate::runtime::transform(host.frame, pose)?;
            let device = Affine {
                tx: t.tx * self.scale,
                ty: t.ty * self.scale,
                ..t
            };
            if !device.is_finite() {
                return Err(Error::Geometry.into());
            }
            device
        } else {
            Affine::IDENTITY
        };
        let bounds = if transformed {
            Edges::frame(device.bounds(place.points(1.)))
        } else {
            place
        };
        let visible = clip.intersect(bounds);
        if !visible.positive()
            || host.opacity <= 0.
            || (page.display.drawing().is_none() && page.display.layers.is_empty())
        {
            return Ok(());
        }
        if !transformed && !self.transformed && !integral(place) {
            return Err(Unsupported("hosted content between pixels"));
        }
        let size = Frame {
            x: 0.,
            y: 0.,
            width: place.right - place.left,
            height: place.bottom - place.top,
        };
        if size.width <= 0. || size.height <= 0. {
            return Ok(());
        }
        let mut content = PictureLayer::covering(size)?;
        let whole = Edges {
            left: 0.,
            top: 0.,
            right: size.width,
            bottom: size.height,
        };
        if let Some(scene) = page.display.drawing() {
            let viewport = Frame {
                x: 0.,
                y: 0.,
                width: host.frame.width,
                height: host.frame.height,
            };
            let drawing = crate::scene_drawing::SceneDrawing::new(
                scene,
                viewport,
                page.resources,
                page.display,
            )?;
            Painter {
                list: drawing.list(),
                runtime: drawing.frame(page),
                glyphs: self.glyphs,
                pictures: self.pictures,
                shades: self.shades,
                scale: self.scale,
                effects: self.effects,
                rounded_clip: self.rounded_clip,
                transformed: self.transformed,
            projected: self.projected,
                depth: self.depth + 1,
                flat_frost: self.flat_frost,
                behind: self.behind,
            }
            .draw(&mut content, drawing.list().commands, whole)?;
        } else {
            let commands = [Command::Layers(crate::TableRange {
                start: 0,
                count: page.display.layers.len() as u32,
            })];
            Self {
                list: Default::default(),
                runtime: page,
                depth: self.depth + 1,
                ..*self
            }
            .draw(&mut content, &commands, whole)?;
        }
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let pixels = Image::new(content.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
        let mut shown = image.empty();
        let at = Affine {
            tx: place.left,
            ty: place.top,
            ..Affine::IDENTITY
        }
        .then(device);
        let source_frame = Frame {
            x: 0.,
            y: 0.,
            width: width as f64,
            height: height as f64,
        };
        shown.draw_pixels(pixels, source_frame, at, !transformed, None, None)?;
        let shown_area = shown.area();
        let shown_edges = Edges {
            left: shown_area.columns.start as f64,
            top: shown_area.rows.start as f64,
            right: shown_area.columns.end as f64,
            bottom: shown_area.rows.end as f64,
        };
        if clip.intersect(shown_edges) != shown_edges {
            let coverage = polygon_coverage(&[corners(clip.intersect(shown_edges))], false, shown.area());
            shown.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&shown, host.opacity as f32)?;
        Ok(())
    }

    /// `Layer::Transform`: the children are drawn upright into a layer of
    /// their own, and the layer is laid on the picture through the matrix,
    /// sampled bilinearly, with the edge of the layer smoothed. The matrix is
    /// in points, so its shift is scaled; what the matrix throws out of `clip`
    /// is cut. A matrix that cannot be inverted shows nothing.
    pub(super) fn turned(
        &self,
        image: &mut PictureLayer,
        t: Affine,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let device = Affine {
            tx: t.tx * self.scale,
            ty: t.ty * self.scale,
            ..t
        };
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let (content, whole) = self.isolated_under(image, device, children)?;
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let pixels = Image::new(content.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
        let mut turned = image.empty();
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        turned.draw_pixels(pixels, frame, device, false, None, None)?;
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[corners(clip.intersect(whole))], false, turned.area());
            turned.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&turned, 1.)?;
        Ok(())
    }

    /// The children drawn upright into a blank layer of the picture's size,
    /// with the edges of the whole layer.
    pub(super) fn isolated(&self, image: &PictureLayer, children: &[Command]) -> Result<(PictureLayer, Edges), PaintError> {
        self.isolated_under(image, Affine::IDENTITY, children)
    }

    pub(super) fn isolated_under(
        &self,
        image: &PictureLayer,
        place: Affine,
        children: &[Command],
    ) -> Result<(PictureLayer, Edges), PaintError> {
        let mut content = image.empty();
        let area = content.area().clone();
        let whole = Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let behind = super::Behind {
            layer: image,
            place,
            parent: self.behind,
        };
        self.under(&behind).draw(&mut content, children, whole)?;
        Ok((content, whole))
    }

    /// `Layer::Blur`: what the children drew is blurred as a whole by a
    /// Gaussian of `sigma` points and then cut by the clip. Nothing beyond the
    /// picture is blurred in, and the edges of the picture are clear.
    pub(super) fn blurred(
        &self,
        image: &mut PictureLayer,
        sigma: f32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if sigma <= 0. || children.is_empty() || !clip.positive() {
            return self.draw(image, children, if sigma <= 0. { clip } else { Edges::default() });
        }
        let (content, whole) = self.isolated(image, children)?;
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let mut pixels = floats(content.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
        let look = Blur {
            radius: sigma,
            radius_y: sigma,
            within: None,
            extends_edges: false,
            linear_light: false,
            size: [width as f64 / self.scale, height as f64 / self.scale],
            scale: self.scale,
        };
        if !blur(&mut pixels, width, height, &look) {
            return Err(Error::Geometry.into());
        }
        let blurred = bytes(&pixels);
        let source = Image::new(&blurred, width, height, width * 4).ok_or(Error::Geometry)?;
        let mut shown = image.empty();
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        shown.draw_pixels(source, frame, Affine::IDENTITY, true, None, None)?;
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[corners(clip.intersect(whole))], false, shown.area());
            shown.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&shown, 1.)?;
        Ok(())
    }

    /// Lays a layer drawn for the whole picture on it, cut by the clip.
    fn lay(&self, image: &mut PictureLayer, mut shown: PictureLayer, whole: Edges, clip: Edges) -> Result<(), PaintError> {
        if clip.intersect(whole) != whole {
            let coverage = polygon_coverage(&[corners(clip.intersect(whole))], false, shown.area());
            shown.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&shown, 1.)?;
        Ok(())
    }

    /// `Layer::Mask`: the children before `content` are the body, the ones
    /// from it on draw the stencil; the body keeps the alpha of the stencil.
    pub(super) fn masked(
        &self,
        image: &mut PictureLayer,
        content: u32,
        bounds: Frame,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let (body, stencil) = children.split_at((content as usize).min(children.len()));
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let (mut shown, whole) = if self.shades.is_some() {
            let covered = clip.intersect(Edges::frame(bounds).device(self.scale, true));
            if !covered.positive() {
                return Ok(());
            }
            let whole = Edges {
                left: covered.left.floor(),
                top: covered.top.floor(),
                right: covered.right.ceil(),
                bottom: covered.bottom.ceil(),
            };
            let mut shown = PictureLayer::covering(whole.points(1.))?;
            self.draw(&mut shown, body, whole)?;
            (shown, whole)
        } else {
            self.isolated(image, body)?
        };
        let (mask, _) = self.isolated(if self.shades.is_some() { &shown } else { image }, stencil)?;
        shown.keep_alpha(&mask)?;
        self.lay(image, shown, whole, clip)
    }

    /// `Layer::CrossFade`: the children before `before` are the old picture,
    /// the rest the new one, mixed by `progress`. At the ends only one is drawn.
    pub(super) fn crossed(
        &self,
        image: &mut PictureLayer,
        before: u32,
        progress: f32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let (old, new) = children.split_at((before as usize).min(children.len()));
        if progress == 0. {
            return self.draw(image, old, clip);
        }
        if progress == 1. {
            return self.draw(image, new, clip);
        }
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let (previous, whole) = self.isolated(image, old)?;
        let (mut shown, _) = self.isolated(image, new)?;
        shown.cross(&previous, progress)?;
        self.lay(image, shown, whole, clip)
    }

    /// `Layer::ContentShadow`: under what the children drew lies its own
    /// shape, in `color`, moved by `offset` points and blurred by a Gaussian of
    /// `sigma` points.
    pub(super) fn shaded(
        &self,
        image: &mut PictureLayer,
        offset: [f32; 2],
        sigma: f32,
        color: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let (content, whole) = self.isolated(image, children)?;
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let [r, g, b, a] = color.to_be_bytes().map(|v| f32::from(v) / 255.);
        let mut pixels = floats(content.bgra(), width, height, width * 4).ok_or(Error::Geometry)?;
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = pixel[3] * a;
            *pixel = [b * alpha, g * alpha, r * alpha, alpha];
        }
        if sigma > 0. {
            let look = Blur {
                radius: sigma,
                radius_y: sigma,
                within: None,
                extends_edges: false,
                linear_light: false,
                size: [width as f64 / self.scale, height as f64 / self.scale],
                scale: self.scale,
            };
            if !blur(&mut pixels, width, height, &look) {
                return Err(Error::Geometry.into());
            }
        }
        let shade = bytes(&pixels);
        let source = Image::new(&shade, width, height, width * 4).ok_or(Error::Geometry)?;
        let moved = Affine {
            tx: f64::from(offset[0]) * self.scale,
            ty: f64::from(offset[1]) * self.scale,
            ..Affine::IDENTITY
        };
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        let mut shown = image.empty();
        shown.draw_pixels(source, frame, moved, false, None, None)?;
        shown.composite(&content, 1.)?;
        self.lay(image, shown, whole, clip)
    }

    /// `Layer::Cut`: inside `bounds` (a pixel wider on each side) the children
    /// are drawn on a clear layer and combined with what is already there.
    /// `DestinationOut` takes the shape of the children out of the picture,
    /// `SourceOut` leaves only what the children draw where the picture was
    /// clear, and `Copy` takes the shape out and draws the children in its
    /// place. Outside of the bounds, or of `clip`, nothing changes.
    pub(super) fn cut(
        &self,
        image: &mut PictureLayer,
        bounds: Frame,
        mode: Cutout,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let region = Edges::frame(bounds).device(self.scale, false);
        let region = Edges {
            left: region.left - 1.,
            top: region.top - 1.,
            right: region.right + 1.,
            bottom: region.bottom + 1.,
        };
        let whole = {
            let area = image.area();
            Edges {
                left: area.columns.start as f64,
                top: area.rows.start as f64,
                right: area.columns.end as f64,
                bottom: area.rows.end as f64,
            }
        };
        let part = region.intersect(clip).intersect(whole);
        if children.is_empty() || !part.positive() {
            return self.draw(image, children, Edges::default());
        }
        let (layer, _) = self.isolated(image, children)?;
        let area = image.area().clone();
        let width = (area.columns.end - area.columns.start) as usize;
        let height = (area.rows.end - area.rows.start) as usize;
        let mut out = image.bgra().to_vec();
        let drawn = layer.bgra();
        let scaled = |value: u8, by: u8| ((u32::from(value) * u32::from(255 - by) + 127) / 255) as u8;
        for y in part.top as i64..part.bottom as i64 {
            for x in part.left as i64..part.right as i64 {
                let at = ((y - area.rows.start) as usize * width + (x - area.columns.start) as usize) * 4;
                let (under, over) = (&image.bgra()[at..at + 4], &drawn[at..at + 4]);
                for channel in 0..4 {
                    out[at + channel] = match mode {
                        Cutout::SourceOut => scaled(over[channel], under[3]),
                        Cutout::DestinationOut | Cutout::Copy => scaled(under[channel], over[3]),
                    };
                }
            }
        }
        let pixels = Image::new(&out, width, height, width * 4).ok_or(Error::Geometry)?;
        let mut made = image.empty();
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        made.draw_pixels(pixels, frame, Affine::IDENTITY, true, None, None)?;
        let replaced = Area {
            columns: part.left as i64..part.right as i64,
            rows: part.top as i64..part.bottom as i64,
        };
        image.ink().canvas_mut().replace(&replaced, made.ink().canvas());
        if matches!(mode, Cutout::Copy) {
            self.draw(image, children, part)?;
        }
        Ok(())
    }

    pub(super) fn alpha_filter(
        &self,
        image: &mut PictureLayer,
        bounds: Frame,
        filter: crate::silhouette::Silhouette,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        if self.transformed || bounds.width <= 0. || bounds.height <= 0. {
            return self.draw(image, children, clip);
        }
        let reach = (f64::from(filter.radius.abs()) + 3. * f64::from(filter.blur)) * self.scale;
        let region = Edges::frame(bounds).device(self.scale, false);
        let region = Edges {
            left: (region.left - reach).floor(),
            top: (region.top - reach).floor(),
            right: (region.right + reach).ceil(),
            bottom: (region.bottom + reach).ceil(),
        };
        let (content, whole) = self.isolated(image, children)?;
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let filtered = crate::silhouette::draw(
            content.bgra().as_chunks::<4>().0,
            width,
            [self.scale as f32; 2],
            filter,
            true,
        );
        let source = Image::new(&filtered, width, height, width * 4).ok_or(Error::Geometry)?;
        let mut shown = image.empty();
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        shown.draw_pixels(source, frame, Affine::IDENTITY, true, None, None)?;
        self.lay(image, shown, whole, clip.intersect(region))
    }

    pub(super) fn shader_effect(
        &self,
        image: &mut PictureLayer,
        bounds: Frame,
        shader: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        if self.transformed || bounds.width <= 0. || bounds.height <= 0. {
            return self.draw(image, children, clip);
        }
        let effect = self.list.shaders[shader as usize];
        let starts = effect
            .starts
            .slice(self.list.shader_floats)
            .ok_or(Error::Index)?;
        let passes = effect
            .passes
            .slice(self.list.shader_floats)
            .ok_or(Error::Index)?;
        let reach = f64::from(effect.reach) * self.scale;
        let region = Edges::frame(bounds).device(self.scale, false);
        let region = Edges {
            left: (region.left - reach).floor(),
            top: (region.top - reach).floor(),
            right: (region.right + reach).ceil(),
            bottom: (region.bottom + reach).ceil(),
        };
        let (content, whole) = self.isolated(image, children)?;
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        let rgba: Vec<[u8; 4]> = content
            .bgra()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[b, g, r, a]| [r, g, b, a])
            .collect();
        let origin = [
            (bounds.x * self.scale - whole.left) as f32,
            (bounds.y * self.scale - whole.top) as f32,
        ];
        let content = crate::shade::Content {
            pixels: &rgba,
            columns: width,
            rows: height,
            origin,
            density: [self.scale as f32; 2],
        };
        let size = [bounds.width as f32, bounds.height as f32];
        let mut shaded = match effect.kind {
            crate::list::ShaderKind::Builtin(kind) => {
                let shade = crate::shade::BuiltinShade {
                    kind,
                    time: effect.time,
                    size,
                    arguments: effect.arguments,
                    starts,
                    columns: effect.columns as usize,
                    passes,
                };
                let Some(shaded) = shade.draw(&content) else {
                    return Err(Error::Geometry.into());
                };
                shaded
            }
            crate::list::ShaderKind::Program { words, .. } => {
                let words = words
                    .slice(self.list.shader_words)
                    .ok_or(Error::Index)?;
                let Some(program) = crate::shader_code::Program::new(words) else {
                    return self.draw(image, children, clip);
                };
                let Some(shaded) = crate::shader_code::draw_effect(
                    &program,
                    size,
                    effect.time,
                    effect.arguments,
                    &content,
                    [None, None],
                ) else {
                    return self.draw(image, children, clip);
                };
                let parsed = crate::passes::read(passes);
                if parsed.is_empty() {
                    shaded
                } else {
                    crate::passes::draw(
                        shaded.as_chunks().0,
                        width,
                        origin,
                        [self.scale as f32; 2],
                        size,
                        &parsed,
                    )
                }
            }
        };
        for pixel in shaded.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let source = Image::new(&shaded, width, height, width * 4).ok_or(Error::Geometry)?;
        let mut shown = image.empty();
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        shown.draw_pixels(source, frame, Affine::IDENTITY, true, None, None)?;
        self.lay(image, shown, whole, clip.intersect(region))
    }

    pub(super) fn fill_blur(
        &self,
        image: &mut PictureLayer,
        shape: crate::list::BoxShape,
        passes: crate::TableRange,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        if self.transformed || shape.frame.width <= 0. || shape.frame.height <= 0. {
            return self.draw(image, children, clip);
        }
        let values = passes
            .slice(self.list.shader_floats)
            .ok_or(Error::Index)?;
        let bounds = Edges::frame(shape.frame).device(self.scale, true);
        if !crate::list::frame_ok(bounds.points(1.)) || !bounds.positive() {
            return Ok(());
        }
        let whole = Edges {
            left: bounds.left.floor(),
            top: bounds.top.floor(),
            right: bounds.right.ceil(),
            bottom: bounds.bottom.ceil(),
        };
        let mut content = PictureLayer::covering(whole.points(1.))?;
        self.draw(&mut content, children, whole)?;
        let area = content.area().clone();
        let target = [
            (area.columns.end - area.columns.start) as u32,
            (area.rows.end - area.rows.start) as u32,
        ];
        let mut current: Vec<u8> = content
            .bgra()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[b, g, r, a]| [r, g, b, a])
            .collect();
        let mut current_size = target;
        let size = [shape.frame.width as f32, shape.frame.height as f32];
        let resize = |bytes: &[u8], from: [u32; 2], to: [u32; 2]| -> Result<Vec<u8>, PaintError> {
            let [sw, sh] = from.map(|v| v as usize);
            let [dw, dh] = to.map(|v| v as usize);
            let src = Image::new(bytes, sw, sh, sw * 4).ok_or(Error::Geometry)?;
            let mut layer = PictureLayer::covering(Frame {
                x: 0.,
                y: 0.,
                width: dw as f64,
                height: dh as f64,
            })?;
            let area = crate::software::Area {
                columns: 0..dw as i64,
                rows: 0..dh as i64,
            };
            layer
                .ink()
                .canvas_mut()
                .draw_bilinear(src, &area, [0., 0., dw as f32, dh as f32], 1.);
            Ok(layer.bgra().to_vec())
        };
        let stride = crate::passes::VALUES + 2;
        for chunk in values.chunks_exact(stride) {
            let mut pass = crate::passes::read(&chunk[..crate::passes::VALUES]);
            let [w, h] = pass[0].fill_size(size, current_size);
            let input = if current_size == [w, h] {
                current
            } else {
                resize(&current, current_size, [w, h])?
            };
            let density = [w as f32 / size[0], h as f32 / size[1]];
            let blurred = crate::passes::draw(
                input.as_chunks::<4>().0,
                w as usize,
                [0.; 2],
                density,
                size,
                &pass,
            );
            let axis =
                |i: usize| (target[i] as f32 * chunk[crate::passes::VALUES + i]).round().max(1.) as u32;
            let output = [w.min(axis(0)), h.min(axis(1))];
            current = if output == [w, h] {
                blurred
            } else {
                resize(&blurred, [w, h], output)?
            };
            current_size = output;
        }
        for pixel in current.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let [rw, rh] = current_size.map(|v| v as usize);
        let bitmap = Image::new(&current, rw, rh, rw * 4).ok_or(Error::Geometry)?;
        self.paint_bitmap(image, shape, shape.frame, 1., None, clip, bitmap)
    }

    pub(super) fn projected(
        &self,
        image: &mut PictureLayer,
        projection: crate::turns::Projection,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        const TAPS: [[f64; 2]; 4] = [
            [0.125, 0.375],
            [-0.125, -0.375],
            [0.375, -0.125],
            [-0.375, 0.125],
        ];
        if children.is_empty() || !clip.positive() {
            return self.draw(image, children, Edges::default());
        }
        let device = projection.scaled_device(self.scale);
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let Some(back) = device.back() else {
            return self.draw(image, children, Edges::default());
        };
        let (content, whole) = self.isolated(image, children)?;
        let visible = clip.intersect(whole);
        if !visible.positive() {
            return Ok(());
        }
        let area = content.area().clone();
        let (width, height) = (
            (area.columns.end - area.columns.start) as usize,
            (area.rows.end - area.rows.start) as usize,
        );
        if width == 0 || height == 0 {
            return Ok(());
        }
        let src = content.bgra().as_chunks::<4>().0;
        let mut out = vec![0u8; width * height * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let (x0, y0) = (area.columns.start as f64, area.rows.start as f64);
        let far = [width as f64 * 256., height as f64 * 256.];
        let c0 = (visible.left.floor() as i64 - area.columns.start).clamp(0, width as i64) as usize;
        let c1 = (visible.right.ceil() as i64 - area.columns.start).clamp(0, width as i64) as usize;
        let r0 = (visible.top.floor() as i64 - area.rows.start).clamp(0, height as i64) as usize;
        let r1 = (visible.bottom.ceil() as i64 - area.rows.start).clamp(0, height as i64) as usize;
        let spread = |texel: [u8; 4]| -> u64 {
            let wide = u64::from(u32::from_le_bytes(texel));
            let wide = (wide | wide << 16) & 0x0000_ffff_0000_ffff;
            (wide | wide << 8) & 0x00ff_00ff_00ff_00ff
        };
        for iy in r0..r1 {
            let py = y0 + iy as f64 + 0.5;
            let row = &mut dst[iy * width..][..width];
            for ix in c0..c1 {
                let px = x0 + ix as f64 + 0.5;
                let mut sum = 0x0080_0080_0080_0080u64;
                let mut hit = false;
                for [ox, oy] in TAPS {
                    let (x, y) = (px + ox, py + oy);
                    let w = x * back[0][2] + y * back[1][2] + back[2][2];
                    if !(w > 0. && w.is_finite()) {
                        continue;
                    }
                    let u = ((x * back[0][0] + y * back[1][0] + back[2][0]) / w - x0) * 256.;
                    let v = ((x * back[0][1] + y * back[1][1] + back[2][1]) / w - y0) * 256.;
                    if !(u >= 0. && u <= far[0] && v >= 0. && v <= far[1]) {
                        continue;
                    }
                    hit = true;
                    let (ui, vi) = ((u as u32).saturating_add(128), (v as u32).saturating_add(128));
                    let (right, below) = ((ui >> 8) as usize, (vi >> 8) as usize);
                    let above_row = &src[below.saturating_sub(1) * width..][..width];
                    let below_row = &src[below.min(height - 1) * width..][..width];
                    let (left, right) = (right.saturating_sub(1), right.min(width - 1));
                    let (fx, fy) = (ui & 255, vi & 255);
                    let both = (fx * fy + 128) >> 8;
                    let [fx, fy, both] = [fx, fy, both].map(u64::from);
                    let tap = spread(above_row[left]) * (256 + both - fx - fy)
                        + spread(above_row[right]) * (fx - both)
                        + spread(below_row[left]) * (fy - both)
                        + spread(below_row[right]) * both;
                    sum += (tap >> 2) & 0x3fff_3fff_3fff_3fff;
                }
                if hit {
                    let bytes = sum.to_le_bytes();
                    row[ix] = [bytes[1], bytes[3], bytes[5], bytes[7]];
                }
            }
        }
        let source = Image::new(&out, width, height, width * 4).ok_or(Error::Geometry)?;
        let mut shown = image.empty();
        let frame = Frame {
            x: whole.left,
            y: whole.top,
            width: whole.right - whole.left,
            height: whole.bottom - whole.top,
        };
        shown.draw_pixels(source, frame, Affine::IDENTITY, true, None, None)?;
        self.lay(image, shown, whole, clip)
    }
}
