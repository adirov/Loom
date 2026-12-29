//! The layers of a group that move or mix what its children drew.

use super::{PaintError, Painter, bgra, blur::Soft, corners, glass::edges, integral, packed};
use crate::{
    Frame,
    geometry::{Affine, Edges},
    list::{BoxShape, Command, Cutout, Error, MAX_GROUP_DEPTH, Picture, Quad},
    picture_layer::PictureLayer,
    runtime::{DisplayLayer, Op, Pose, RuntimeFrame, layer_pose, rectangle, transform},
    turns::{even, turned_scale, uniform},
};
use loom_pixels::{Area, Image, Run, Runs, polygon_coverage};

fn project_pixels(
    src: &[[u8; 4]], dst: &mut [[u8; 4]], [width, height]: [usize; 2],
    [x0, y0]: [f64; 2], back: [[f64; 3]; 3],
    (columns, rows): (std::ops::Range<usize>, std::ops::Range<usize>),
    workers: usize,
) {
    const TAPS: [[f64; 2]; 4] = [
        [0.125, 0.375],
        [-0.125, -0.375],
        [0.375, -0.125],
        [-0.375, 0.125],
    ];

    let far = [width as f64 * 256., height as f64 * 256.];
    let spread = |texel: [u8; 4]| -> u64 {
        let wide = u64::from(u32::from_le_bytes(texel));
        let wide = (wide | wide << 16) & 0x0000_ffff_0000_ffff;
        (wide | wide << 8) & 0x00ff_00ff_00ff_00ff
    };
    if rows.is_empty() || columns.is_empty() {
        return;
    }
    let count = rows.len().div_ceil(workers);
    let parts = dst[rows.start * width..rows.end * width].chunks_mut(count * width);
    loom_pixels::share(parts.enumerate(), workers, |(part, pixels)| {
        for (iy, row) in (rows.start + part * count..).zip(pixels.chunks_exact_mut(width)) {
            let py = y0 + iy as f64 + 0.5;
            for ix in columns.clone() {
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
    });
}

#[cfg(test)]
mod projection_row_tests {
    use super::*;
    use crate::turns::Projection;

    #[test]
    fn projected_pixels_are_identical_for_one_or_many_row_workers() {
        let (width,height) = (73usize,47usize);
        let src: Vec<[u8;4]> = (0..width*height).map(|i| {
            let alpha = (i*37) as u8;
            let part = |n| ((i*n) % (usize::from(alpha)+1)) as u8;
            [part(7),part(11),part(19),alpha]
        }).collect();
        for projection in [
            Projection([1.,0.,0.,0.,1.,0.,0.,0.,1.]),
            Projection([0.91,0.12,0.0007,-0.07,1.03,-0.0004,11.,-8.,1.]),
            Projection([-1.,0.,0.0009,0.,1.,0.001,55.,2.,1.]),
        ] {
            let back = projection.back().unwrap();
            for (columns,rows) in [(0..width,0..height),(3..51,5..37),(2..2,7..19)] {
                let mut serial = vec![[0;4]; width*height];
                let mut parallel = serial.clone();
                project_pixels(&src,&mut serial,[width,height],[-7.,4.],back,(columns.clone(),rows.clone()),1);
                project_pixels(&src,&mut parallel,[width,height],[-7.,4.],back,(columns,rows),4);
                assert_eq!(serial,parallel);
                let frame = Frame { x: -7., y: 4., width: width as f64, height: height as f64 };
                let bytes = serial.as_flattened();
                let mut old = PictureLayer::covering(frame).unwrap();
                old.draw_pixels(Image::new(bytes, width, height, width * 4).unwrap(), frame, Affine::IDENTITY, true, None, None).unwrap();
                assert_eq!(old.bgra(), bytes);
            }
        }
    }
}

fn axis_aligned(t: Affine) -> bool {
    t.b.abs() < 1e-9 && t.c.abs() < 1e-9 || t.a.abs() < 1e-9 && t.d.abs() < 1e-9
}

fn needs_raster(t: Affine, ops: &[Op], scale: f64, clip: Edges) -> bool {
    if even(t) {
        return ops.iter().any(|op| matches!(op, Op::Vector { .. }));
    }
    if !integral(clip) {
        return true;
    }
    ops.iter().any(|op| match op {
        Op::Fill {
            radius, ellipse, ..
        } => *radius != 0. || *ellipse,
        Op::Stroke { frame, radius, .. } => {
            *radius != 0.
                || !axis_aligned(t)
                || !uniform(t)
                || crate::clip::off_grid(t.bounds(*frame), scale)
        }
        _ => true,
    })
}

fn section(points: &[[f32; 2]; 4], axis: usize, at: f32) -> [f32; 2] {
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    for i in 0..4 {
        let (a, b) = (points[i], points[(i + 1) % 4]);
        if (a[axis] <= at) != (b[axis] <= at) {
            let t = (at - a[axis]) / (b[axis] - a[axis]);
            let other = 1 - axis;
            let edge = a[other] + (b[other] - a[other]) * t;
            low = low.min(edge);
            high = high.max(edge);
        }
    }
    [low, high]
}

fn edge_coverage([low, high]: [f32; 2], pixel: f32) -> (f32, f32) {
    let [a, b] = [low, high].map(|edge| (edge - pixel).clamp(0., 1.));
    let weight = 1. - 2. * (a - 0.5).abs().min((b - 0.5).abs());
    ((b - a).max(0.), weight)
}

fn op_bounds(ops: &[Op]) -> Edges {
    ops.iter()
        .map(|op| Edges::frame(op.frame()))
        .reduce(Edges::union)
        .unwrap_or_default()
}

fn cut_region(image: &mut PictureLayer, layer: &mut PictureLayer, area: &Area, mode: Cutout) {
    image.ink().canvas_mut().combine_pixels(area, layer.ink().canvas(), |under, over| {
        let scaled = |value: u8, by: u8| ((u32::from(value) * u32::from(255 - by) + 127) / 255) as u8;
        match mode {
            Cutout::SourceOut => over.map(|value| scaled(value, under[3])),
            Cutout::DestinationOut | Cutout::Copy => under.map(|value| scaled(value, over[3])),
        }
    });
}

impl<'a> Painter<'a> {
    pub(super) fn own_pose(&self, layer: &DisplayLayer) -> Pose {
        let runtime = self.runtime;
        if self.placed && runtime.display.surface().is_none() {
            return Pose::default();
        }
        runtime.resources.layout().map_or_else(Pose::default, |layout| layer_pose(layout, layer))
    }

    pub(super) fn display_layer(
        &self,
        image: &mut PictureLayer,
        index: usize,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let display = self.runtime.display;
        let layer = &display.layers[index];
        if layer.opacity <= 0. {
            return Ok(());
        }
        let ops = display.ops(index);
        let layout = self.runtime.resources.layout();
        let clip = clip.intersect(self.clip_edges(self.moved.bounds(layer.clip), layout.is_some()));
        let page = self.runtime.hosted(layer.instance);
        let bitmap = if page.is_none() {
            self.runtime.hosted_picture(layer.instance)
        } else {
            None
        };
        let hosted = page.is_some() || bitmap.is_some();
        if ops.is_empty() {
            if let Some(page) = page {
                return self.hosted(image, layer, page, clip);
            }
            if bitmap.is_none() {
                return Ok(());
            }
        }
        let pose = self.own_pose(layer);
        let placed = pose != Pose::default() || self.moved != Affine::IDENTITY;
        let place = if placed {
            Some(transform(layer.frame, pose)?.then(self.moved))
        } else {
            None
        };
        if place.is_some_and(|t| !even(t) && t.inverse().is_none()) {
            return Ok(());
        }
        let holds = bitmap.is_some() || ops.iter().any(|op| matches!(op, Op::Text { .. } | Op::Picture { .. }));
        let between = |t: Affine| {
            holds && even(t) && self.runtime.resources.layout().is_some_and(|layout| {
                crate::clip::fractional_layer(layout, layer.element, t.bounds(layer.frame), self.scale)
            })
        };
        let turn = place
            .filter(|&t| needs_raster(t, ops, self.scale, clip) || bitmap.is_some() && !even(t))
            .or_else(|| Some(place.unwrap_or(Affine::IDENTITY)).filter(|&t| between(t)));
        let draw = |image: &mut PictureLayer, layer: &DisplayLayer, clip| {
            if let Some(t) = turn {
                self.turned_layer(image, layer, ops, bitmap, t, clip)?;
            } else {
                self.layer_ops(image, layer, ops, clip, place)?;
            }
            if let Some(page) = page {
                self.hosted(image, layer, page, clip)?;
            } else if let Some(mut picture) = bitmap.filter(|_| turn.is_none()) {
                picture.opacity *= layer.opacity as f32;
                self.picture(image, place.map_or(picture, |t| picture.transformed(t)), clip)?;
            }
            Ok(())
        };
        let group =
            layer.opacity < 1. && (ops.len() > 1 && turn.is_none() || !ops.is_empty() && (page.is_some() || bitmap.is_some() && turn.is_none()));
        if !group {
            return draw(image, layer, clip);
        }
        let bounds = if ops
            .iter()
            .any(|op| matches!(op, Op::Text { .. } | Op::Picture { .. }))
            || hosted
        {
            clip
        } else {
            let frame = op_bounds(ops).points(1.);
            let placed = place.map_or(frame, |t| t.bounds(frame));
            clip.intersect(Edges::frame(placed).device(self.scale, true))
        };
        if !bounds.positive() {
            return draw(image, layer, Edges::default());
        }
        let mut group = PictureLayer::covering(bounds.points(1.))?;
        let opaque = DisplayLayer {
            opacity: 1.,
            ..*layer
        };
        draw(&mut group, &opaque, clip)?;
        image.composite(&group, layer.opacity as f32)?;
        Ok(())
    }

    fn turned_layer(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        ops: &[Op],
        bitmap: Option<Picture>,
        t: Affine,
        clip: Edges,
    ) -> Result<(), PaintError> {
        let size = turned_scale(t);
        let holds = bitmap.is_some() || ops.iter().any(|op| matches!(op, Op::Text { .. } | Op::Picture { .. }));
        let moved = holds.then(|| Affine { tx: -layer.frame.x, ty: -layer.frame.y, ..Affine::IDENTITY });
        let corner = moved.map_or((0., 0.), |_| (layer.frame.x, layer.frame.y));
        let (tx, ty) = t.apply(corner.0, corner.1);
        let device = Affine {
            a: t.a / size,
            b: t.b / size,
            c: t.c / size,
            d: t.d / size,
            tx: tx * self.scale,
            ty: ty * self.scale,
        };
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let behind = super::Behind {
            layer: &*image,
            place: device,
            parent: self.behind,
        };
        let painter = Painter {
            scale: self.scale * size,
            transformed: self.transformed || holds,
            ..self.under(&behind)
        };
        let mut bounds = op_bounds(ops);
        if let Some(picture) = bitmap {
            bounds = bounds.union(Edges::frame(picture.shape.frame));
        }
        if let Some(moved) = moved {
            bounds = Edges::frame(moved.bounds(bounds.points(1.)));
        }
        let mut bounds = bounds.device(painter.scale, true);
        if !bounds.positive() || !clip.positive() {
            return self.layer_ops(image, layer, ops, Edges::default(), moved);
        }
        if holds {
            let spare = bounds.bottom - bounds.top;
            bounds = Edges {
                left: bounds.left - spare,
                top: bounds.top - spare,
                right: bounds.right + spare,
                bottom: bounds.bottom + spare,
            }
            .outward();
        }
        let opaque = DisplayLayer {
            opacity: 1.,
            ..*layer
        };
        let mut source = PictureLayer::covering(bounds.points(1.))?;
        painter.layer_ops(&mut source, &opaque, ops, bounds, moved)?;
        if let (Some(picture), Some(moved)) = (bitmap, moved) {
            painter.picture(&mut source, picture.transformed(moved), bounds)?;
        }
        let shifted = holds && even(device) && device.a == 1.;
        Self::turned_pixels(image, device, &source, clip, layer.opacity as f32, shifted)
    }

    fn layer_ops(
        &self,
        image: &mut PictureLayer,
        layer: &DisplayLayer,
        ops: &[Op],
        clip: Edges,
        transform: Option<Affine>,
    ) -> Result<(), PaintError> {
        let moved = transform.unwrap_or(Affine::IDENTITY);
        for &op in ops {
            let mut quad = match op {
                Op::Picture { frame, radius } => {
                    Self { moved, ..*self }.placed_picture(image, layer, frame, radius, clip)?;
                    continue;
                }
                Op::Text {
                    frame,
                    color,
                    align,
                } => {
                    Self { moved, ..*self }.text(image, layer, frame, color, align, clip)?;
                    continue;
                }
                Op::Vector { frame, picture, color, tint } => {
                    let zoom = moved.a;
                    let frame = Frame { x: frame.x + moved.tx / zoom, y: frame.y + moved.ty / zoom, ..frame };
                    Self { scale: self.scale * zoom, ..*self }
                        .vector(image, layer, Op::Vector { frame, picture, color, tint }, clip)?;
                    continue;
                }
                Op::Corners { frame, color } => {
                    let (radii, smooth) = self.runtime.resources.corners(layer)?;
                    if !radii.iter().all(|r| r.is_finite() && *r >= 0.) {
                        return Err(Error::Geometry.into());
                    }
                    Quad {
                        shape: BoxShape {
                            frame,
                            radii,
                            smooth,
                        },
                        color: packed(color, layer.opacity),
                        ..Default::default()
                    }
                }
                Op::Fill { .. } | Op::Stroke { .. } => {
                    rectangle(op, layer.opacity).ok_or(Error::Geometry)?
                }
            };
            if let Some(t) = transform {
                let bounds = t.bounds(quad.shape.frame);
                let straight = t.straight();
                if !straight && (!axis_aligned(t) || crate::clip::off_grid(bounds, self.scale)) {
                    self.angled_fill(
                        image,
                        quad,
                        t,
                        clip.intersect(Edges::frame(bounds).device(self.scale, true)),
                    )?;
                    continue;
                }
                quad = quad.transformed(t);
                if !quad.shape.valid() || !quad.border.is_finite() {
                    return Err(Error::Geometry.into());
                }
                if straight && quad.shape.radii == [0.; 4] && !self.rounded_clip {
                    let exact =
                        self.runtime.resources.layout().is_some_and(|layout| {
                            crate::clip::is_fractional(layout, layer.element)
                        });
                    let rect = Edges::frame(quad.shape.frame).device(self.scale, exact);
                    self.straight(image, quad, rect, clip)?;
                    continue;
                }
            } else if !self.transformed && self.runtime.resources.layout().is_some_and(|layout| !layout.is_fractional(layer.element)) {
                quad = quad.on_pixels(self.scale);
            }
            self.quad(image, quad, clip)?;
        }
        Ok(())
    }

    fn angled_fill(
        &self,
        image: &mut PictureLayer,
        quad: Quad,
        t: Affine,
        clip: Edges,
    ) -> Result<(), PaintError> {
        if !clip.positive() || quad.color & 255 == 0 {
            return Ok(());
        }
        let Edges {
            left,
            top,
            right,
            bottom,
        } = Edges::frame(quad.shape.frame);
        let points = [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| {
            let (x, y) = t.apply(x, y);
            [x, y].map(|v| v as f32 * self.scale as f32)
        });
        if !points.iter().flatten().all(|v| v.is_finite()) {
            return Err(Error::Geometry.into());
        }
        let mut coverage = Runs {
            top: clip.top.floor() as i64,
            ..Default::default()
        };
        let mut above = section(&points, 1, coverage.top as f32);
        for row in coverage.top..clip.bottom.ceil() as i64 {
            let y = row as f32;
            let below = section(&points, 1, y + 1.);
            let across = section(&points, 1, y + 0.5);
            let mut first = above[0].min(below[0]);
            let mut last = above[1].max(below[1]);
            for [x, v] in points {
                if y <= v && v <= y + 1. {
                    first = first.min(x);
                    last = last.max(x);
                }
            }
            let mut start = (first.floor() as i64).max(clip.left.floor() as i64);
            let stop = (last.ceil() as i64).min(clip.right.ceil() as i64);
            let full = above[0].max(below[0]).ceil() as i64..above[1].min(below[1]).floor() as i64;
            while start < stop {
                let (end, value) = if full.contains(&start) {
                    (full.end.min(stop), 1.)
                } else {
                    let x = start as f32;
                    let (h, a) = edge_coverage(across, x);
                    let (v, b) = edge_coverage(section(&points, 0, x + 0.5), y);
                    let blend = (h * a + v * b) / (a + b).max(1. / 65536.);
                    (start + 1, blend.max(h.min(v)))
                };
                if value > 0. {
                    coverage.runs.push(Run { start, end, value });
                }
                start = end;
            }
            coverage.ends.push(coverage.runs.len());
            above = below;
        }
        image.ink().canvas_mut().fill(bgra(quad.color), &coverage);
        Ok(())
    }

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
                page_scale: self.page_scale,
                fade: self.fade,
                effects: self.effects,
                rounded_clip: self.rounded_clip,
                transformed: self.transformed,
                placed: self.placed,
                moved: Affine::IDENTITY,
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
        let placed = |size: f64| Affine {
            a: t.a / size,
            b: t.b / size,
            c: t.c / size,
            d: t.d / size,
            tx: t.tx * self.scale,
            ty: t.ty * self.scale,
        };
        let page = edges(image.area()).points(1.);
        let layer = |size| {
            let seen = Edges::frame(placed(size).inverse()?.bounds(page));
            let around = Edges { left: seen.left - 2., top: seen.top - 2., right: seen.right + 2., bottom: seen.bottom + 2. };
            PictureLayer::covering(around.points(1.)).ok()
        };
        let upright = t.b.abs() < 1e-9 && t.c.abs() < 1e-9;
        let kept = |side: f64| (side.abs() - 1.).abs() < 1e-9;
        let size = match upright {
            true if kept(t.a) || kept(t.d) => 1.,
            true => turned_scale(t).max(1.),
            false => turned_scale(t),
        };
        let (size, mut content) = match layer(size) {
            Some(content) => (size, content),
            None => (1., image.empty()),
        };
        let device = placed(size);
        if !device.is_finite() {
            return Err(Error::Geometry.into());
        }
        let whole = edges(content.area());
        let behind = super::Behind { layer: &*image, place: device, parent: self.behind };
        Painter { scale: self.scale * size, ..self.under(&behind) }.draw(&mut content, children, whole)?;
        Self::turned_pixels(image, device, &content, clip, 1., false)
    }

    pub(super) fn turned_pixels(
        image: &mut PictureLayer,
        device: Affine,
        content: &PictureLayer,
        clip: Edges,
        opacity: f32,
        shifted: bool,
    ) -> Result<(), PaintError> {
        let area = content.area();
        let frame = Frame {
            x: area.columns.start as f64,
            y: area.rows.start as f64,
            width: (area.columns.end - area.columns.start) as f64,
            height: (area.rows.end - area.rows.start) as f64,
        };
        let part = clip.intersect(Edges::frame(device.bounds(frame)));
        if !part.positive() {
            return Ok(());
        }
        let mut turned = PictureLayer::covering(part.points(1.))?;
        let pixels = content.image().ok_or(Error::Geometry)?;
        if shifted {
            let Edges { left, top, right, bottom } = Edges::frame(device.bounds(frame));
            let place = [left, top, right, bottom].map(|edge| edge as f32);
            let area = turned.area().clone();
            turned.ink().canvas_mut().draw_bilinear(pixels, &area, place, 1.);
        } else {
            turned.draw_pixels(pixels, frame, device, false, None, None)?;
        }
        if !integral(clip) {
            let coverage = polygon_coverage(&[corners(clip)], false, turned.area());
            turned.ink().canvas_mut().keep(&coverage);
        }
        image.composite(&turned, opacity)?;
        Ok(())
    }

    /// The children drawn upright into a blank layer of the picture's size,
    /// with the edges of the whole layer.
    pub(super) fn isolated(&self, image: &PictureLayer, children: &[Command]) -> Result<(PictureLayer, Edges), PaintError> {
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
            place: Affine::IDENTITY,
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
        let mut shown = image.empty();
        if let Some(soft) = Soft::new(&content, sigma, self.scale, false, |_| ())? {
            shown.draw_pixels(soft.image()?, soft.frame, Affine::IDENTITY, true, None, None)?;
        }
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
        let (mask, _) = Self { fade: 1., ..*self }.isolated(if self.shades.is_some() { &shown } else { image }, stencil)?;
        shown.keep_alpha(&mask)?;
        self.lay(image, shown, whole, clip)
    }

    pub(super) fn strips(
        &self,
        image: &mut PictureLayer,
        content: u32,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
        let (body, strips) = children.split_at((content as usize).min(children.len()));
        for &strip in strips {
            let Command::Quad(strip) = strip else { return Err(Error::Group.into()) };
            let Quad { shape, color, .. } = self.list.quads[strip as usize];
            let fade = self.fade * (color & 255) as f32 / 255.;
            let part = clip.intersect(Edges::frame(shape.frame).device(self.scale, true));
            if fade > 0. && part.positive() {
                Self { fade, ..*self }.draw(image, body, part)?;
            }
        }
        Ok(())
    }

    pub(super) fn faded(&self, image: &mut PictureLayer, leaf: Command, clip: Edges) -> Result<(), PaintError> {
        let edges = |area: &Area| Edges {
            left: area.columns.start as f64,
            top: area.rows.start as f64,
            right: area.columns.end as f64,
            bottom: area.rows.end as f64,
        };
        let part = clip.intersect(edges(image.area()));
        if !part.positive() {
            return Ok(());
        }
        let mut own = PictureLayer::covering(part.points(1.))?;
        let behind = super::Behind { layer: &*image, place: Affine::IDENTITY, parent: self.behind };
        Painter { fade: 1., ..self.under(&behind) }.draw(&mut own, &[leaf], part)?;
        image.composite(&own, self.fade)?;
        Ok(())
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
        let [r, g, b, a] = color.to_be_bytes().map(|v| f32::from(v) / 255.);
        let soft = Soft::new(&content, sigma, self.scale, true, |pixel| {
            let alpha = pixel[3] * a;
            *pixel = [b * alpha, g * alpha, r * alpha, alpha];
        })?;
        let moved = Affine {
            tx: f64::from(offset[0]) * self.scale,
            ty: f64::from(offset[1]) * self.scale,
            ..Affine::IDENTITY
        };
        let mut shown = image.empty();
        if let Some(soft) = soft {
            shown.draw_pixels(soft.image()?, soft.frame, moved, false, None, None)?;
        }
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
        let (mut layer, _) = self.isolated(image, children)?;
        let replaced = Area {
            columns: part.left as i64..part.right as i64,
            rows: part.top as i64..part.bottom as i64,
        };
        cut_region(image, &mut layer, &replaced, mode);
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
        let resize_into = |bytes: &[u8], from: [u32; 2], to: [u32; 2], out: &mut Vec<u8>| -> Result<(), PaintError> {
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
            out.clear();
            out.extend_from_slice(layer.bgra());
            Ok(())
        };
        let mut scratch = Vec::new();
        let mut blurred = Vec::new();
        let mut cells = Vec::new();
        let stride = crate::passes::VALUES + 2;
        for chunk in values.chunks_exact(stride) {
            let mut pass = crate::passes::read(&chunk[..crate::passes::VALUES]);
            let [w, h] = pass[0].fill_size(size, current_size);
            if current_size != [w, h] {
                resize_into(&current, current_size, [w, h], &mut scratch)?;
                std::mem::swap(&mut current, &mut scratch);
            }
            let density = [w as f32 / size[0], h as f32 / size[1]];
            crate::passes::draw_into(
                current.as_chunks::<4>().0,
                w as usize,
                [0.; 2],
                density,
                size,
                &pass,
                &mut cells,
                &mut blurred,
            );
            let axis =
                |i: usize| (target[i] as f32 * chunk[crate::passes::VALUES + i]).round().max(1.) as u32;
            let output = [w.min(axis(0)), h.min(axis(1))];
            if output == [w, h] {
                std::mem::swap(&mut current, &mut blurred);
            } else {
                resize_into(&blurred, [w, h], output, &mut current)?;
            }
            current_size = output;
        }
        for pixel in current.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let [rw, rh] = current_size.map(|v| v as usize);
        let bitmap = Image::new(&current, rw, rh, rw * 4).ok_or(Error::Geometry)?;
        self.paint_bitmap(image, shape, shape.frame, 1., None, 1., clip, bitmap)
    }

    pub(super) fn projected(
        &self,
        image: &mut PictureLayer,
        projection: crate::turns::Projection,
        children: &[Command],
        clip: Edges,
    ) -> Result<(), PaintError> {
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
        let c0 = (visible.left.floor() as i64 - area.columns.start).clamp(0, width as i64) as usize;
        let c1 = (visible.right.ceil() as i64 - area.columns.start).clamp(0, width as i64) as usize;
        let r0 = (visible.top.floor() as i64 - area.rows.start).clamp(0, height as i64) as usize;
        let r1 = (visible.bottom.ceil() as i64 - area.rows.start).clamp(0, height as i64) as usize;
        let rows = r0..r1;
        let columns = c0..c1;
        let workers = loom_pixels::workers(rows.len().saturating_mul(columns.len()).saturating_mul(8), rows.len());
        project_pixels(src, dst, [width, height], [x0, y0], back, (columns, rows), workers);
        let mut shown = image.empty();
        if !shown.ink().canvas_mut().replace_bytes(&out) {
            return Err(Error::Geometry.into());
        }
        self.lay(image, shown, whole, clip)
    }
}


#[cfg(test)]
mod cut_tests {
    use super::*;

    #[test]
    fn clipped_cut_bytes_match_the_old_full_image_roundtrip() {
        let frame = Frame { x: -9., y: 13., width: 65., height: 31. };
        let (width,height) = (65,31);
        let mut image = PictureLayer::covering(frame).unwrap();
        let mut layer = image.empty();
        let bytes = |seed: usize| (0..width * height).flat_map(|i| {
            let alpha = (i * 73 + seed) as u8;
            let part = |n| ((i * n + seed) % (usize::from(alpha) + 1)) as u8;
            [part(11), part(19), part(31), alpha]
        }).collect::<Vec<_>>();
        let (under,over) = (bytes(3),bytes(97));
        assert!(image.ink().canvas_mut().replace_bytes(&under));
        assert!(layer.ink().canvas_mut().replace_bytes(&over));
        let area = Area { columns: -7..27, rows: 17..41 };
        for mode in [Cutout::SourceOut,Cutout::DestinationOut,Cutout::Copy] {
            let mut old = under.clone();
            let scaled = |value: u8, by: u8| ((u32::from(value) * u32::from(255 - by) + 127) / 255) as u8;
            for y in area.rows.clone() {
                for x in area.columns.clone() {
                    let index = ((y - 13) as usize * width + (x + 9) as usize) * 4;
                    for channel in 0..4 {
                        old[index + channel] = match mode {
                            Cutout::SourceOut => scaled(over[index + channel], under[index + 3]),
                            Cutout::DestinationOut | Cutout::Copy => scaled(under[index + channel], over[index + 3]),
                        };
                    }
                }
            }
            let mut painted = image.empty();
            painted.draw_pixels(Image::new(&old,width,height,width*4).unwrap(),frame,Affine::IDENTITY,true,None,None).unwrap();
            let mut expected = image.clone();
            expected.ink().canvas_mut().replace(&area, painted.ink().canvas());
            let mut actual = image.clone();
            cut_region(&mut actual, &mut layer, &area, mode);
            assert_eq!(actual.bgra(),expected.bgra(),"{mode:?}");
        }
        let empty = Area { columns: 1..1, rows: 20..25 };
        cut_region(&mut image, &mut layer, &empty, Cutout::Copy);
        assert_eq!(image.bgra(), under);
    }

    #[test]
    fn cut_inside_a_valid_layer_can_start_at_the_origin_limit() {
        let frame = Frame { x: 999_999_999., y: 0., width: 2., height: 1. };
        let mut image = PictureLayer::covering(frame).unwrap();
        let mut layer = image.empty();
        assert!(image.ink().canvas_mut().replace_bytes(&[255; 8]));
        assert!(layer.ink().canvas_mut().replace_bytes(&[128; 8]));
        let area = Area { columns: 1_000_000_000..1_000_000_001, rows: 0..1 };
        cut_region(&mut image, &mut layer, &area, Cutout::DestinationOut);
        assert_eq!(image.bgra(), &[255, 255, 255, 255, 127, 127, 127, 127]);
    }
}
