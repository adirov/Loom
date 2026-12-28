use crate::border::{Border, BorderDrawing};
use crate::list::{BoxShape, Command, Error, Path, PathStyle, Quad};
use crate::runtime::packed;
use crate::scene_masks::ScenePaths;
use crate::stroke::{Stroke as TracedStroke, StrokeOutlines, Trim};
use crate::{Frame, TableRange};
use loom_runtime::display::{Outline, Rgba, Stroke};

impl ScenePaths {
    pub(super) fn stroked(
        &mut self,
        data: Outline<'_>,
        frame: Frame,
        fits: bool,
        fill: Option<Rgba>,
        even_odd: bool,
        stroke: Stroke,
        dashes: &[f64],
    ) -> Result<(Option<Command>, Option<Command>), Error> {
        let dash = stroke.dash.slice(dashes).ok_or(Error::Index)?;
        let [start, end] = stroke.trim.unwrap_or([0., 1.]);
        let parsed = path_prefix(data).ok_or(Error::Limit)?;
        let points: Vec<f32> = parsed
            .points
            .into_iter()
            .flatten()
            .map(|v| v as f32)
            .collect();
        let transform = Self::fit_transform(&parsed.verbs, &points, frame, fits)?;
        let body = if let Some(fill) = fill {
            Some(self.push_path(
                &parsed.verbs,
                &points,
                &[],
                transform,
                PathStyle::Fill { even_odd },
                packed(fill, 1.),
            )?)
        } else {
            None
        };
        if !(stroke.width > 0.) {
            return Ok((body, None));
        }
        let edge = PathStyle::Stroke {
            width: stroke.width as f32,
            miter: 10.,
            cap: stroke.cap as u32,
            join: stroke.join as u32,
            dash: TableRange::default(),
        };
        let color = packed(stroke.color, 1.);
        let inner = transform.magnitude();
        let stroke_cmd = if dash.is_empty()
            && start <= 0.
            && end >= 1.
            && stroke.phase.is_finite()
            && inner.is_finite()
            && parsed.verbs.len() <= 1 << 16
        {
            if let Some(Command::Path(index)) = body {
                let path = *self.paths.get(index as usize).ok_or(Error::Index)?;
                let next = self.paths.len() as u32;
                self.paths.push(Path {
                    style: edge,
                    color,
                    ..path
                });
                Some(Command::Path(next))
            } else {
                Some(self.push_path(&parsed.verbs, &points, &[], transform, edge, color)?)
            }
        } else {
            let mut traced = TracedStroke::default();
            StrokeOutlines::with_cached(|outlines| {
                outlines.trace(
                    &parsed.verbs,
                    &points,
                    Trim {
                        start,
                        end,
                        dash: &dash[..dash.len().min(32)],
                        phase: stroke.phase,
                        scale: if inner > 0. { 1. / inner } else { 1. },
                    },
                    &mut traced,
                )
            })?;
            if traced.verbs.is_empty() {
                None
            } else {
                for length in &mut traced.dashes {
                    *length = (f64::from(*length) * inner) as f32;
                }
                Some(self.push_path(
                    &traced.verbs,
                    &traced.points,
                    &traced.dashes,
                    transform,
                    edge,
                    color,
                )?)
            }
        };
        Ok(match (body, stroke_cmd) {
            (Some(body), stroke_cmd) => (Some(body), stroke_cmd),
            (None, stroke_cmd) => (stroke_cmd, None),
        })
    }

    pub(super) fn border(
        &mut self,
        shape: BoxShape,
        stroke: Stroke,
        dashes: &[f64],
    ) -> Result<Option<Result<Command, Quad>>, Error> {
        if shape.frame.width <= 0. || shape.frame.height <= 0. {
            return Ok(None);
        }
        let dash = stroke.dash.slice(dashes).ok_or(Error::Index)?;
        let mut border = BorderDrawing::default();
        StrokeOutlines::with_cached(|outlines| {
            border.prepare(
                shape,
                packed(stroke.color, 1.),
                Border::Line {
                    border: stroke.width,
                    width: None,
                    dash,
                    phase: stroke.phase,
                    trim: stroke.trim,
                },
                false,
                outlines,
            )
        })?;
        let list = border.list();
        if let Some(&quad) = list.quads.first() {
            return Ok(Some(Err(quad)));
        }
        let Some(&path) = list.paths.first() else {
            return Ok(None);
        };
        let cmd = self.push_path(
            list.verbs,
            list.coordinates,
            list.dashes,
            path.transform,
            path.style,
            path.color,
        )?;
        Ok(Some(Ok(cmd)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_drawing::SceneDrawing;
    use loom_runtime::display::{
        Cap, Command as SceneCommand, Effect, Join, MaskKind, Scene, Step,
    };

    #[test]
    fn linear_mask_stroke_uses_the_original_gradient_span_only_for_smooth_edges() {
        use loom_runtime::display::{SceneGradient, Shell};
        let bounds = Frame {
            x: 10.,
            y: 6.,
            width: 20.,
            height: 20.,
        };
        let path = Frame {
            x: 2.,
            y: 5.,
            width: 16.,
            height: 8.,
        };
        let mask = MaskOperand::Path {
            trim: None,
            data: "M2 5 L18 13".into(),
            stroke: 2.,
            outline: vec![],
            cap: Cap::Round,
            join: Join::Miter,
            even_odd: false,
        };
        let step = Step::Shade {
            shell: Shell {
                frame: bounds,
                radii: [0.; 4],
                smooth: false,
            },
            gradient: 0,
        };
        let mut scene = Scene::default();
        scene.gradients.push(SceneGradient {
            shape: GradientShape::Linear { angle: 180. },
            stops: loom_runtime::model::TableRange { start: 0, count: 2 },
        });
        scene
            .stops
            .extend([(0., [1., 0., 0., 1.]), (1., [0., 1., 0., 1.])]);
        let brush = |scene: &Scene| {
            mask_gradient(
                scene,
                step,
                &mask,
                bounds,
                path,
                &[MOVE, LINE],
                &[2., 5., 18., 13.],
            )
        };
        let (_, stops) = brush(&scene).unwrap();
        assert_eq!(stops.map(|s| s.at), [-0.4, 1.6]);
        scene.stops[1].1[3] = 0.5;
        assert!(brush(&scene).is_none());
        let corner = &[0., 0., 2., 0., 2., 2.];
        assert!(!smooth_outline(
            &[MOVE, LINE, LINE],
            corner,
            Cap::Round,
            Join::Miter
        ));
        assert!(smooth_outline(
            &[MOVE, LINE, LINE],
            corner,
            Cap::Round,
            Join::Round
        ));
        assert!(!smooth_outline(
            &[MOVE, LINE, LINE],
            corner,
            Cap::Butt,
            Join::Round
        ));
    }

    #[test]
    fn filled_outline_counts_both_draws_inside_a_content_mask() {
        let frame = Frame {
            x: 8.,
            y: 6.,
            width: 40.,
            height: 20.,
        };
        let mut scene = Scene::default();
        scene.paths.push("M0 0 L10 0 L10 10 Z".into());
        let path = |fill, stroke| Step::Path {
            path: 0,
            frame,
            fits: true,
            fill,
            even_odd: true,
            stroke,
        };
        let stroke = Stroke {
            width: 1.5,
            color: [0., 0., 1., 1.],
            cap: Cap::Round,
            join: Join::Bevel,
            phase: 0.,
            trim: None,
            dash: TableRange::default(),
        };
        for step in [
            Step::Group {
                effect: Effect::Mask {
                    operand: 0,
                    kind: MaskKind::Content,
                    bounds: frame,
                    stencil: 2,
                },
                end: 3,
            },
            path(Some([1.; 4]), Some(stroke)),
            path(None, Some(stroke)),
        ] {
            scene.commands.push(SceneCommand {
                element: 0,
                instance: 0,
                step,
            });
        }
        let drawing =
            SceneDrawing::new(&scene, frame, &(), &crate::runtime::Display::default()).unwrap();
        let list = drawing.list();
        assert!(matches!(
            list.commands,
            [
                Command::Group { children: 3, .. },
                Command::Path(0),
                Command::Path(1),
                Command::Path(2)
            ]
        ));
        assert!(matches!(
            list.layers,
            [crate::list::Layer::Mask { content: 2, .. }]
        ));
        assert!(matches!(
            list.paths[0].style,
            PathStyle::Fill { even_odd: true }
        ));
        assert!(matches!(
            list.paths[1].style,
            PathStyle::Stroke {
                width: 1.5,
                cap: 1,
                join: 2,
                ..
            }
        ));
        assert_eq!(list.paths[1].color, 0x0000ffff);
        assert_eq!(list.paths[0].verbs, list.paths[1].verbs);
        assert_eq!(list.paths[0].coordinates, list.paths[1].coordinates);
    }

    #[test]
    fn dashed_and_trimmed_path_and_border_strokes_render_through_scene_drawing() {
        use crate::list::Surface as PaintSurface;
        use crate::software::paint;
        use loom_runtime::display::Shell;

        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 40.,
            height: 20.,
        };
        let mut scene = Scene::default();
        scene.paths.push("M0 5 L10 5".into());
        scene.dashes.extend([6., 4.]);
        let dash = TableRange { start: 0, count: 2 };
        let fitted_stroke = Stroke {
            width: 2.,
            color: [1., 0., 0., 1.],
            cap: Cap::Butt,
            join: Join::Miter,
            phase: 0.,
            trim: None,
            dash,
        };
        scene.commands.push(SceneCommand {
            element: 0,
            instance: 0,
            step: Step::Path {
                path: 0,
                frame,
                fits: true,
                fill: None,
                even_odd: false,
                stroke: Some(fitted_stroke),
            },
        });
        let drawing =
            SceneDrawing::new(&scene, frame, &(), &crate::runtime::Display::default()).unwrap();
        let list = drawing.list();
        assert_eq!(list.dashes, &[6., 4.]);
        assert!(matches!(
            list.paths[0].style,
            PathStyle::Stroke { dash: TableRange { start: 0, count: 2 }, .. }
        ));

        let mut trimmed_scene = Scene::default();
        trimmed_scene.paths.push("M4 10 L36 10".into());
        trimmed_scene.dashes.extend([6., 6.]);
        trimmed_scene.commands.push(SceneCommand {
            element: 0,
            instance: 0,
            step: Step::Path {
                path: 0,
                frame,
                fits: false,
                fill: Some([0., 0., 1., 1.]),
                even_odd: false,
                stroke: Some(Stroke {
                    width: 4.,
                    color: [1., 0., 0., 1.],
                    cap: Cap::Butt,
                    join: Join::Miter,
                    phase: 3.,
                    trim: Some([0.25, 0.75]),
                    dash: TableRange { start: 0, count: 2 },
                }),
            },
        });
        trimmed_scene.commands.push(SceneCommand {
            element: 1,
            instance: 1,
            step: Step::Path {
                path: 0,
                frame,
                fits: false,
                fill: None,
                even_odd: false,
                stroke: Some(Stroke {
                    width: 2.,
                    color: [0., 1., 0., 1.],
                    cap: Cap::Butt,
                    join: Join::Miter,
                    phase: 0.,
                    trim: Some([0.5, 0.5]),
                    dash: TableRange::default(),
                }),
            },
        });
        let trimmed =
            SceneDrawing::new(&trimmed_scene, frame, &(), &crate::runtime::Display::default())
                .unwrap();
        let surface = PaintSurface {
            width: 40.,
            height: 20.,
            scale: 1.,
            effects: true,
        };
        let empty = crate::runtime::Display::default();
        let trimmed_layer = paint(surface, trimmed.list(), &empty).unwrap();
        let pixels = trimmed_layer.bgra();
        let at = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 40 + x) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        assert_eq!(at(5, 10)[3], 0);
        assert_eq!(at(34, 10)[3], 0);
        assert!((12..28).any(|x| at(x, 10)[2] > 200));
        assert!((12..28).any(|x| at(x, 10)[3] == 0));

        let mut border_scene = Scene::default();
        border_scene.dashes.extend([6., 6.]);
        border_scene.commands.push(SceneCommand {
            element: 0,
            instance: 0,
            step: Step::Border {
                shell: Shell {
                    frame: Frame {
                        x: 2.,
                        y: 2.,
                        width: 36.,
                        height: 16.,
                    },
                    radii: [0.; 4],
                    smooth: false,
                },
                stroke: Stroke {
                    width: 2.,
                    color: [0., 1., 0., 1.],
                    cap: Cap::Butt,
                    join: Join::Miter,
                    phase: 0.,
                    trim: None,
                    dash: TableRange { start: 0, count: 2 },
                },
            },
        });
        let border_drawing =
            SceneDrawing::new(&border_scene, frame, &(), &empty).unwrap();
        let border_layer = paint(surface, border_drawing.list(), &empty).unwrap();
        let border_pixels = border_layer.bgra();
        let top_lit = (4..36).filter(|&x| border_pixels[(3 * 40 + x) * 4 + 1] > 200).count();
        let top_gap = (4..36).filter(|&x| border_pixels[(3 * 40 + x) * 4 + 3] == 0).count();
        assert!(top_lit > 6 && top_gap > 6, "lit={top_lit} gap={top_gap}");
    }
}

#[cfg(test)]
#[test]
fn partial_path_retains_complete_verbs_and_enforces_the_source_limit() {
    let mut paths = ScenePaths::default();
    let style = PathStyle::Fill { even_odd: false };
    paths
        .path("M0 0 L5 7 C1 2".into(), Frame::default(), false, style, 0xff)
        .unwrap();
    assert_eq!(paths.verbs, [0, 1]);
    assert_eq!(paths.coordinates, [0., 0., 5., 7.]);
    let oversized = " ".repeat(loom_vectors::path::MAX_BYTES + 1);
    assert!(matches!(
        paths.path(oversized.as_str().into(), Frame::default(), false, style, 0xff),
        Err(Error::Limit)
    ));
    assert_eq!(paths.paths.len(), 1);
}

#[derive(Default)]
pub(super) struct PathAnchors {
    transforms: Vec<(u32, u32, loom_runtime::display::Affine)>,
}

impl PathAnchors {
    pub(super) fn place(
        &mut self,
        at: usize,
        command: &loom_runtime::display::Command,
        layout: Option<&crate::runtime::PageLayout>,
        display: &crate::runtime::Display,
    ) -> loom_runtime::display::Step {
        use crate::geometry::Edges;
        use loom_runtime::display::{Effect, Step};
        use loom_runtime::layout::style::flag;

        while self
            .transforms
            .last()
            .is_some_and(|(end, _, _)| *end as usize <= at)
        {
            self.transforms.pop();
        }
        let mut step = command.step;
        match &mut step {
            Step::Group {
                effect: Effect::Transform(t),
                end,
            } => {
                self.transforms.push((*end, command.element, *t));
            }
            Step::Path { frame, .. } if !self.transforms.is_empty() => {
                let Some((layout, (_, grid))) = layout.zip(display.surface()) else {
                    return step;
                };
                let tree = &layout.layout.tree;
                let Some(node) = tree.nodes.get(command.element as usize) else {
                    return step;
                };
                let scale = grid.density();
                if !scale.is_finite()
                    || scale <= 0.
                    || !tree.style(command.element).has(flag::FRACTIONAL)
                {
                    return step;
                }
                let mut parent = node.parent;
                for _ in 0..tree.nodes.len() {
                    let Some(p) = tree
                        .nodes
                        .get(parent as usize)
                        .filter(|p| p.kind.transparent())
                    else {
                        break;
                    };
                    parent = p.parent;
                }
                let (mut x, mut y) = (frame.x - node.frame.x, frame.y - node.frame.y);
                let mut translated_parent = false;
                for &(_, element, t) in &self.transforms {
                    if t.a != 1. || t.d != 1. || t.b != 0. || t.c != 0. {
                        return step;
                    }
                    if element != command.element {
                        x += t.tx;
                        y += t.ty;
                        // A fractional parent carries its subpixel offset into the child path.
                        translated_parent |= element == parent && !tree.style(parent).has(flag::FRACTIONAL);
                    }
                }
                if translated_parent {
                    let anchor = Edges {
                        left: x,
                        right: x,
                        top: y,
                        bottom: y,
                    }
                    .device(scale, false);
                    frame.x += anchor.left / scale - x;
                    frame.y += anchor.top / scale - y;
                }
            }
            _ => {}
        }
        step
    }
}

#[derive(Default)]
pub struct AnchoredPaths(Vec<(usize, Frame)>);

impl AnchoredPaths {
    pub fn new(
        scene: &loom_runtime::display::Scene,
        frame: crate::runtime::RuntimeFrame<'_>,
    ) -> Self {
        use loom_runtime::display::Step;
        let mut adjusted = Self::default();
        if scene.paths.is_empty() {
            return adjusted;
        }
        let layout = frame.resources.layout();
        if !layout.is_some_and(|l| l.layout.tree.styles.has_fractional()) {
            return adjusted;
        }
        let mut anchors = PathAnchors::default();
        for (at, item) in scene.commands.iter().enumerate() {
            if let Step::Path { frame: placed, .. } = anchors.place(at, item, layout, frame.display)
                && let Step::Path {
                    frame: original, ..
                } = item.step
                && placed != original
            {
                adjusted.0.push((at, placed));
            }
        }
        adjusted
    }

    pub fn frame(&self, at: usize, original: Frame) -> Frame {
        self.0
            .binary_search_by_key(&at, |(index, _)| *index)
            .map_or(original, |index| self.0[index].1)
    }
}

pub fn path_offset(
    kind: Option<crate::Kind>,
    data: Outline<'_>,
    fits: bool,
    frame: &mut Frame,
    transform: &mut crate::geometry::Affine,
) -> [f64; 2] {
    use crate::Kind;
    if !fits
        && (matches!(data, Outline::Drawn { .. })
            || matches!(
                kind,
                Some(
                    Kind::Spinner
                        | Kind::InfiniteProgress
                        | Kind::RadialProgress
                        | Kind::VoiceBlob
                        | Kind::PieChart
                )
            ))
    {
        let mut offset = [std::mem::take(&mut frame.x), std::mem::take(&mut frame.y)];
        if (transform.a, transform.b, transform.c, transform.d) == (1., 0., 0., 1.) {
            offset[0] += std::mem::take(&mut transform.tx);
            offset[1] += std::mem::take(&mut transform.ty);
        }
        offset
    } else {
        [0.; 2]
    }
}

#[test]
fn authored_contours_are_trimmed_before_their_layer_translation() {
    use crate::geometry::Affine;
    let mut frame = Frame { x: 18., y: 18., width: 264., height: 264. };
    let mut shifted = Affine { a: 1., b: 0., c: 0., d: 1., tx: 10., ty: 12. };
    assert_eq!(path_offset(Some(crate::Kind::Rect), Outline::Text("M0 0"), false, &mut frame, &mut shifted), [0.; 2]);
    assert_eq!([frame.x, frame.y], [18.; 2]);
    assert_eq!([shifted.tx, shifted.ty], [10., 12.]);
    assert_eq!(path_offset(Some(crate::Kind::InfiniteProgress), Outline::Text("M0 0"), false, &mut frame, &mut shifted), [28., 30.]);
    assert_eq!([frame.x, frame.y], [0.; 2]);
    assert_eq!([shifted.tx, shifted.ty], [0.; 2]);
    let mut scaled = Affine { a: 2., b: 0., c: 0., d: 2., tx: 10., ty: 12. };
    let mut drawn = Frame { x: 16., y: 124., width: 400., height: 310. };
    assert_eq!(
        path_offset(Some(crate::Kind::ZStack), Outline::Drawn { verbs: &[], points: &[], whole: true }, false, &mut drawn, &mut scaled),
        [16., 124.]
    );
    assert_eq!([drawn.x, drawn.y], [0.; 2]);
    assert_eq!([scaled.tx, scaled.ty], [10., 12.]);
}

pub fn original_points(verbs: &[u8], points: &[[f64; 2]], offset: [f64; 2]) -> Option<Vec<f32>> {
    if points.is_empty() || crate::path::coordinate_count(verbs).ok()? != points.len() * 2 {
        return None;
    }
    let placed = placed_points(points, offset);
    placed.iter().all(|p| p.is_finite()).then_some(placed)
}

#[test]
fn original_paths_still_reject_empty_incomplete_and_overflowing_geometry() {
    assert!(original_points(&[4], &[], [0.; 2]).is_none());
    assert!(original_points(&[0, 3], &[[1., 2.]], [0.; 2]).is_none());
    assert!(original_points(&[0], &[[1., 2.]], [f64::MAX, 0.]).is_none());
    assert_eq!(original_points(&[0], &[[1., 2.]], [3., 4.]), Some(vec![4., 6.]));
}

pub fn placed_points(points: &[[f64; 2]], [dx, dy]: [f64; 2]) -> Vec<f32> {
    points
        .iter()
        .flat_map(|&[x, y]| [(x + dx) as f32, (y + dy) as f32])
        .collect()
}

#[test]
fn place_progress_controls_before_rounding_their_paths() {
    let local = [[3.0168, 12.5]];
    let placed = placed_points(&local, [350., 32.]);
    assert_eq!(placed, [353.0168_f32, 44.5]);
    assert_ne!(placed[0], local[0][0] as f32 + 350.);
    assert_eq!(placed_points(&local, [0.; 2]), [3.0168_f32, 12.5]);
}

pub fn path_prefix(data: Outline<'_>) -> Option<loom_vectors::path::Path> {
    data.prefix().map(|(path, _)| path)
}

use crate::list::{ColorStop, Gradient};
use loom_runtime::display::{Cap, GradientShape, Join, MaskOperand, Scene, Step};
use loom_vectors::path::{CLOSE, CUBIC, LINE, MOVE, QUAD};

fn smooth_outline(verbs: &[u8], points: &[f32], cap: Cap, join: Join) -> bool {
    type Point = [f64; 2];
    fn direction(from: Point, to: Point) -> Option<Point> {
        let (x, y) = (to[0] - from[0], to[1] - from[1]);
        let length = x.hypot(y);
        (length > 1e-3).then(|| [x / length, y / length])
    }
    let smooth = |a: Option<Point>, b: Option<Point>| {
        join == Join::Round
            || a.zip(b)
                .is_none_or(|(a, b)| a[0] * b[0] + a[1] * b[1] >= 0.99)
    };
    let mut points = points
        .chunks_exact(2)
        .map(|p| [f64::from(p[0]), f64::from(p[1])]);
    let (mut start, mut from) = ([0.; 2], [0.; 2]);
    let (mut first, mut last) = (None, None);
    let mut complete = true;
    for &verb in verbs {
        let count = match verb {
            MOVE | LINE => 1,
            QUAD => 2,
            CUBIC => 3,
            CLOSE => 0,
            _ => return false,
        };
        let mut segment = [start; 3];
        for point in &mut segment[..count] {
            let Some(next) = points.next() else {
                return false;
            };
            *point = next;
        }
        let to = segment[count.saturating_sub(1)];
        if verb == MOVE {
            if !complete {
                return false;
            }
            start = to;
            from = to;
            first = None;
            last = None;
            complete = false;
            continue;
        }
        let segment = &segment[..count.max(1)];
        let leaves = segment.iter().find_map(|&p| direction(from, p));
        if !smooth(last, leaves) {
            return false;
        }
        first = first.or(leaves);
        last = segment
            .iter()
            .rev()
            .copied()
            .chain([from])
            .find_map(|p| direction(p, to))
            .or(last);
        from = to;
        complete = verb == CLOSE || cap == Cap::Round;
        if verb == CLOSE {
            if !smooth(last, first) {
                return false;
            }
            first = None;
            last = None;
        }
    }
    complete
}

pub fn mask_gradient(
    scene: &Scene,
    step: Step,
    mask: &MaskOperand,
    bounds: Frame,
    path: Frame,
    verbs: &[u8],
    points: &[f32],
) -> Option<(Gradient, [ColorStop; 2])> {
    let MaskOperand::Path {
        stroke,
        outline,
        cap,
        join,
        ..
    } = mask
    else {
        return None;
    };
    let width = match outline.as_slice() {
        [] => *stroke,
        [width] => *width,
        _ => return None,
    };
    let Step::Shade { shell, gradient } = step else {
        return None;
    };
    if width <= 0. || shell.radii != [0.; 4] || shell.frame != bounds {
        return None;
    }
    let paint = scene.gradients.get(gradient as usize)?;
    let GradientShape::Linear { angle } = paint.shape else {
        return None;
    };
    let &[a, b] = paint.stops.slice(&scene.stops)? else {
        return None;
    };
    if a.1[3] != 1. || b.1[3] != 1. || !smooth_outline(verbs, points, *cap, *join) {
        return None;
    }
    let turn = (angle - 90.) * std::f64::consts::PI / 180.;
    let (y, x) = turn.sin_cos();
    let span = |w: f64, h: f64| (x.abs() * w + y.abs() * h).max(0.001);
    let source = span(bounds.width, bounds.height);
    let target = span(path.width + width, path.height + width);
    let dx = bounds.width / 2. - (path.x + path.width / 2.);
    let dy = bounds.height / 2. - (path.y + path.height / 2.);
    let start = (dx * x + dy * y - source / 2.) / target + 0.5;
    let scale = source / target;
    let stops = [a, b].map(|(at, color)| ColorStop {
        at: (start + at * scale) as f32,
        color: packed(color, 1.),
    });
    Some((
        Gradient {
            angle: angle as f32,
            stops: TableRange { start: 0, count: 2 },
        },
        stops,
    ))
}
