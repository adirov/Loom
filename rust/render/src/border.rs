use crate::{
    Frame, TableRange,
    geometry::{Affine, Edges},
    list::{BoxShape, Command, DisplayList, Error, Layer, Path, PathStyle, Quad, frame_ok},
    stroke::{Stroke, StrokeOutlines, Trim},
};

impl BoxShape {
    pub fn needs_contour(self) -> bool {
        let [tl, tr, br, bl] = self.radii.map(f64::from);
        let limit = self.frame.width.min(self.frame.height) / 2. + 0.001;
        let wide = [tl, tr, br, bl].into_iter().any(|r| r > limit);
        let fits = tl + tr <= self.frame.width + 0.001
            && bl + br <= self.frame.width + 0.001
            && tl + bl <= self.frame.height + 0.001
            && tr + br <= self.frame.height + 0.001;
        wide && fits
    }
}

pub fn fitted_corners(frame: Frame, values: [f64; 4], inset: f64, proportional: bool) -> [f64; 4] {
    let limit = frame.width.min(frame.height) / 2.;
    let mut corners = values.map(|r| (r - inset).max(0.));
    if !proportional {
        return corners.map(|v| v.min(limit).max(0.));
    }
    let [tl, tr, br, bl] = corners;
    let mut factor = 1f64;
    for (span, total) in [
        (frame.width, tl + tr),
        (frame.width, bl + br),
        (frame.height, tl + bl),
        (frame.height, tr + br),
    ] {
        if total > span && total > 0. {
            factor = factor.min(span.max(0.) / total)
        }
    }
    for c in &mut corners {
        *c *= factor
    }
    corners
}

#[derive(Clone, Copy, Debug)]
pub enum Border<'a> {
    Sides {
        top: f64,
        leading: f64,
        bottom: f64,
        trailing: f64,
    },
    Moving(&'a [Frame]),
    Line {
        border: f64,
        width: Option<f64>,
        dash: &'a [f64],
        phase: f64,
        trim: Option<[f64; 2]>,
    },
}

#[derive(Default)]
pub struct BorderDrawing {
    commands: Vec<Command>,
    quads: Vec<Quad>,
    layers: Vec<Layer>,
    paths: Vec<Path>,
    source: Stroke,
    traced: Stroke,
    intervals: Vec<f64>,
}

fn normalize(pattern: &[f64], result: &mut Vec<f64>) -> bool {
    result.clear();
    if !pattern.contains(&0.) {
        result.extend_from_slice(pattern);
        return true;
    }
    for _ in 0..if pattern.len().is_multiple_of(2) {
        1
    } else {
        2
    } {
        for &length in pattern {
            if result.len() >= 2 && result.last() == Some(&0.) {
                result.pop();
                *result.last_mut().unwrap() += length;
            } else {
                result.push(length)
            }
        }
    }
    if result.len() == 2 {
        if result[1] == 0. {
            result.clear()
        } else if result[0] == 0. {
            return false;
        }
    }
    true
}

pub fn contour(out: &mut Stroke, frame: Frame, radii: [f64; 4], arc: f64) {
    let Frame { x, y, width, height } = frame;
    let bounds = loom_vectors::geometry::Rect { x, y, width, height };
    loom_vectors::geometry::contour(bounds, radii, arc, |verb, values| {
        out.verbs.push(verb);
        out.points.extend(values.iter().map(|v| *v as f32))
    });
}

pub fn stroke_contour(out: &mut Stroke, frame: Frame, corners: [f64; 4], inset: f64) {
    contour(out, frame, fitted_corners(frame, corners, inset, false), 0.5522847498307936);
}

impl BorderDrawing {
    pub fn prepare(
        &mut self,
        shape: BoxShape,
        color: u32,
        edge: Border<'_>,
        clipped: bool,
        cache: &mut StrokeOutlines,
    ) -> Result<(), Error> {
        self.commands.clear();
        self.quads.clear();
        self.layers.clear();
        self.paths.clear();
        self.traced.verbs.clear();
        self.traced.points.clear();
        self.traced.dashes.clear();
        let frame = shape.frame;
        if !frame_ok(frame) || !shape.radii.iter().all(|v| v.is_finite() && *v >= 0.) {
            return Err(Error::Geometry);
        }
        let Frame {
            x,
            y,
            width: w,
            height: h,
        } = frame;
        if w == 0. || h == 0. || color & 255 == 0 {
            return Ok(());
        }
        let mut clip = clipped && shape.radii != [0.; 4];
        match edge {
            Border::Sides {
                top,
                leading,
                bottom,
                trailing,
            } => {
                if ![top, leading, bottom, trailing]
                    .iter()
                    .all(|n| n.is_finite())
                {
                    return Err(Error::Geometry);
                }
                let top = top.clamp(0., h);
                let bottom = bottom.clamp(0., h - top);
                let leading = leading.clamp(0., w);
                let trailing = trailing.clamp(0., w - leading);
                let middle = (h - top - bottom).max(0.);
                for (x, y, width, height) in [
                    (x, y, w, top),
                    (x, y + h - bottom, w, bottom),
                    (x, y + top, leading, middle),
                    (x + w - trailing, y + top, trailing, middle),
                ] {
                    self.fill(
                        Frame {
                            x,
                            y,
                            width,
                            height,
                        },
                        color,
                    );
                }
            }
            Border::Moving(rects) => {
                if rects.len() > 4 {
                    return Err(Error::Limit);
                }
                for &rect in rects {
                    if !frame_ok(rect) {
                        return Err(Error::Geometry);
                    }
                    let cut = Edges::frame(frame).intersect(Edges::frame(rect));
                    if !cut.positive() {
                        continue;
                    }
                    if clip || rects.len() == 1 {
                        self.fill(cut.points(1.), color)
                    } else {
                        contour(&mut self.traced, cut.points(1.), [0.; 4], 0.)
                    }
                }
                self.path(color, PathStyle::Fill { even_odd: false });
            }
            Border::Line {
                border,
                width,
                dash,
                phase,
                trim,
            } => {
                let line = width.unwrap_or(border);
                if dash.len() > 32 {
                    return Err(Error::Limit);
                }
                if ![border, line, phase].iter().all(|n| n.is_finite())
                    || !dash.iter().all(|n| n.is_finite() && *n >= 0.)
                {
                    return Err(Error::Geometry);
                }
                if border <= 0. || line <= 0. || !normalize(dash, &mut self.intervals) {
                    return Ok(());
                }
                let dashed = self.intervals.iter().any(|&d| d > 0.);
                let stroke = width.is_some() || trim.is_some() || phase != 0. && dashed;
                if !stroke && !dashed {
                    self.commands.push(Command::Quad(0));
                    self.quads.push(Quad {
                        shape,
                        border: border as f32,
                        border_color: color,
                        ..Default::default()
                    });
                    return self.list().validate();
                }
                clip = clipped && line > border;
                let inset = border / 2.;
                let inner = Frame {
                    x: x + inset,
                    y: y + inset,
                    width: w - border,
                    height: h - border,
                };
                if inner.width <= 0. || inner.height <= 0. {
                    return Ok(());
                }
                let corners = shape.radii.map(f64::from);
                self.source.verbs.clear();
                self.source.points.clear();
                if stroke {
                    stroke_contour(&mut self.source, inner, corners, inset);
                } else {
                    contour(&mut self.source, inner, corners.map(|v| (v - inset).max(0.)), 0.5522847498);
                }
                let [start, end] = trim.unwrap_or([0., 1.]);
                self.intervals.truncate(32);
                cache.trace(
                    &self.source.verbs,
                    &self.source.points,
                    Trim {
                        start,
                        end,
                        dash: &self.intervals,
                        phase,
                        scale: 1.,
                    },
                    &mut self.traced,
                )?;
                let dash = TableRange {
                    start: 0,
                    count: self.traced.dashes.len() as u32,
                };
                self.path(
                    color,
                    PathStyle::Stroke {
                        width: line as f32,
                        miter: 10.,
                        cap: 0,
                        join: 0,
                        dash,
                    },
                );
            }
        }
        if clip && !self.commands.is_empty() {
            self.layers.push(if shape.radii == [0.; 4] {
                Layer::Clip(frame)
            } else {
                Layer::RoundedClip(shape)
            });
            self.commands.insert(
                0,
                Command::Group {
                    layer: 0,
                    children: self.commands.len() as u32,
                },
            );
        }
        self.list().validate()
    }
    fn fill(&mut self, frame: Frame, color: u32) {
        if frame.width <= 0. || frame.height <= 0. {
            return;
        }
        self.commands.push(Command::Quad(self.quads.len() as u32));
        self.quads.push(Quad {
            shape: BoxShape {
                frame,
                ..Default::default()
            },
            color,
            ..Default::default()
        });
    }
    fn path(&mut self, color: u32, style: PathStyle) {
        if self.traced.verbs.is_empty() {
            return;
        }
        self.commands.push(Command::Path(0));
        self.paths.push(Path {
            verbs: TableRange {
                start: 0,
                count: self.traced.verbs.len() as u32,
            },
            coordinates: TableRange {
                start: 0,
                count: self.traced.points.len() as u32,
            },
            transform: Affine::IDENTITY,
            style,
            color,
            gradient: None,
        });
    }
    pub fn list(&self) -> DisplayList<'_> {
        DisplayList {
            commands: &self.commands,
            quads: &self.quads,
            layers: &self.layers,
            paths: &self.paths,
            verbs: &self.traced.verbs,
            coordinates: &self.traced.points,
            dashes: &self.traced.dashes,
            ..Default::default()
        }
    }
}

#[test]
fn asymmetric_corners_keep_the_short_edge_in_a_clip() {
    let frame = Frame { x: 20., y: -1., width: 3., height: 38. };
    let strip = |radius, proportional| BoxShape {
        frame,
        radii: fitted_corners(frame, [radius, 0., 0., radius], 0., proportional).map(|v| v as f32),
        smooth: false,
    };
    assert!(strip(3., true).needs_contour());
    assert!(!strip(3., false).needs_contour());
    assert!(!strip(1.5009, true).needs_contour());
    assert!(strip(1.5011, true).needs_contour());
    let narrow = BoxShape {
        frame: Frame { x: 40., y: 492.5, width: 0.5, height: 3. },
        radii: [1.5; 4],
        smooth: false,
    };
    assert!(!narrow.needs_contour());
}
