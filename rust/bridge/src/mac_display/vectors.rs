use super::{Frame, Node, Op, PathRows, Snapshot, Style, build_mac_rows};
use loom_render::list::{Command, PathStyle};
use loom_render::vector::VectorDrawing;
use loom_runtime::display::Pixels;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Cache {
    entries: Vec<(u64, Op, Arc<[Node]>)>,
    rows: usize,
    rasters: Vec<(u64, Op, f64, Arc<Pixels>)>,
    area: usize,
}

impl Cache {
    pub(super) fn layers(
        &mut self,
        page: &Snapshot<'_, '_>,
        element: u32,
        op: Op,
        frame: Frame,
        native_stroke: bool,
    ) -> Option<Arc<[Node]>> {
        let Op::Vector {
            picture,
            color,
            tint,
            ..
        } = op
        else {
            return None;
        };
        let local = Frame {
            x: 0.,
            y: 0.,
            ..frame
        };
        let key = Op::Vector {
            frame: local,
            picture,
            color,
            tint,
        };
        let stroke = page.layout.vector_stroke(element);
        let keep = stroke == Default::default();
        if keep
            && let Some((_, _, layers)) = self
                .entries
                .iter()
                .find(|(session, saved, _)| *session == page.session_id && *saved == key)
        {
            return Some(layers.clone());
        }
        let layers: Arc<[Node]> = paths(page, key, picture, stroke, native_stroke)?.into();
        let rows: usize = layers.iter().map(|node| node.path.len()).sum();
        if keep && rows <= 4096 {
            if self.entries.len() >= 32 || self.rows + rows > 8192 {
                self.entries.clear();
                self.rows = 0;
            }
            self.entries.push((page.session_id, key, layers.clone()));
            self.rows += rows;
        }
        Some(layers)
    }

    pub(super) fn pixels(
        &mut self,
        page: &Snapshot<'_, '_>,
        element: u32,
        op: Op,
        frame: Frame,
        scale: f64,
        remaining: &mut usize,
    ) -> Option<Arc<Pixels>> {
        let Op::Vector { picture, color, tint, .. } = op else { return None };
        let local = Frame { x: 0., y: 0., ..frame };
        let key = Op::Vector { frame: local, picture, color, tint };
        let stroke = page.layout.vector_stroke(element);
        let keep = stroke == Default::default();
        let surface = loom_render::list::Surface {
            width: frame.width as f32,
            height: frame.height as f32,
            scale: scale as f32,
            effects: true,
        };
        surface.validate().ok()?;
        let width = (surface.width * surface.scale).ceil() as u32;
        let height = (surface.height * surface.scale).ceil() as u32;
        let area = width.checked_mul(height)? as usize;
        *remaining = remaining.checked_sub(area)?;
        if keep && let Some((_, _, _, image)) = self.rasters.iter().find(
            |(session, saved, density, _)| *session == page.session_id && *saved == key && *density == scale
        ) {
            return Some(image.clone());
        }
        let bgra = loom_render::software::vector_pixels_stroked(
            surface,
            page.session.vector(picture)?,
            local,
            color,
            tint,
            page.session.trust(),
            stroke,
        ).ok()?;
        if bgra.len() != area * 4 {
            return None;
        }
        let image = Arc::new(Pixels { width, height, bgra });
        if keep && area <= 1 << 20 {
            if self.rasters.len() >= 32 || self.area + area > 1 << 20 {
                self.rasters.clear();
                self.area = 0;
            }
            self.rasters.push((page.session_id, key, scale, image.clone()));
            self.area += area;
        }
        Some(image)
    }
}

fn paths(
    page: &Snapshot<'_, '_>,
    op: Op,
    picture: u32,
    mut stroke: loom_render::vector::VectorStroke<'_>,
    native_stroke: bool,
) -> Option<Vec<Node>> {
    let vector = page.session.vector(picture)?;
    if !vector.effects.is_empty()
        || !vector.gradients.is_empty()
        || vector.nodes.len() > 64
        || vector.nodes.iter().any(|node| node.dash_offset != 0.)
    {
        return None;
    }
    let ([start, end], phase) = if native_stroke {
        let trim = stroke.trim.take().unwrap_or([0., 1.]);
        (trim.map(|v| v.clamp(0., 1.)), std::mem::take(&mut stroke.phase))
    } else {
        ([0., 1.], 0.)
    };
    let drawing = VectorDrawing::stroked(
        page.session.document().vectors(),
        op,
        page.session.trust(),
        stroke,
    )
    .ok()?;
    let list = drawing.list();
    if list.commands.len() > 24 {
        return None;
    }
    let mut result = Vec::with_capacity(list.commands.len());
    for &command in list.commands {
        let Command::Path(index) = command else {
            return None;
        };
        let shape = list.paths.get(index as usize)?;
        let verbs = shape.verbs.slice(list.verbs)?;
        let points = shape
            .coordinates
            .slice(list.coordinates)?
            .chunks_exact(2)
            .map(|xy| {
                let (x, y) = shape.transform.apply(f64::from(xy[0]), f64::from(xy[1]));
                [x, y]
            })
            .collect::<Vec<_>>();
        let mut rows = build_mac_rows(verbs, &points, true)?;
        let mut style = Style {
            kind: 20,
            ..Style::default()
        };
        let ink = shape.color.to_be_bytes().map(|c| f64::from(c) / 255.);
        match shape.style {
            PathStyle::Fill { even_odd } => {
                style.flags = 4 | (u32::from(even_odd) << 1);
                style.color = ink;
            }
            PathStyle::Stroke {
                width,
                cap,
                join,
                dash,
                miter,
            } => {
                style.flags = 8 | cap << 4 | join << 6;
                style.radii = ink;
                style.args = [f64::from(width), start, end, phase, f64::from(miter), 0.];
                rows.extend(
                    dash.slice(list.dashes)?
                        .iter()
                        .map(|&d| [5., f64::from(d), 0., 0., 0., 0., 0.]),
                );
            }
        }
        result.push(Node {
            style,
            path: PathRows::Shared(rows.into()),
            ..Node::default()
        });
    }
    Some(result)
}

pub(super) fn bitmap(paths: &[Node], frame: Frame, scale: f64) -> Option<&Node> {
    let [path] = paths else { return None };
    let fits = [frame.width, frame.height]
        .iter()
        .all(|v| (1.0..=2048.0).contains(&(v * scale).ceil()));
    (fits && path.path.as_slice().iter().all(|row| row[0] < 5.)).then_some(path)
}
