use super::{Point, batch::Target, hit::ProjectivePose};
use crate::{
    display::{Pose, PathShift},
    layout::{box_model::Insets, tree::Kind},
    model::{Frame, Value},
    session::EvaluatedProperty,
    values::{Result, Values},
};
use loom_motion::transforms::Matrix;

fn anchor(values: Values<'_>, value: Value, rtl: bool) -> Result<Point> {
    let mut p = Point { x: 0.5, y: 0.5 };
    match value {
        Value::Record(id) => {
            let (keys, items) = values.record(id)?;
            for (&key, &item) in keys.iter().zip(items) {
                let Some(v) = values.double(item).filter(|v| !v.is_nan()) else {
                    continue;
                };
                let value = v.clamp(-1e7, 1e7);
                match values.string(key)? {
                    "x" => p.x = value,
                    "y" => p.y = value,
                    _ => (),
                }
            }
        }
        Value::String(id) => {
            let start = if rtl { 1. } else { 0. };
            let edge = values.string(id)?;
            p.x = match edge {
                "leading" | "topLeading" | "bottomLeading" => start,
                "trailing" | "topTrailing" | "bottomTrailing" => 1. - start,
                _ => 0.5,
            };
            p.y = match edge {
                "top" | "topLeading" | "topTrailing" => 0.,
                "bottom" | "bottomLeading" | "bottomTrailing" => 1.,
                _ => 0.5,
            };
        }
        _ => (),
    }
    Ok(p)
}

pub(super) fn project(
    values: Values<'_>,
    props: &[EvaluatedProperty],
    target: &Target,
    kind: Kind,
    mut frame: Frame,
    padding: Insets,
    pose: Pose,
    own_matrix: Option<Matrix>,
    leaning: Option<Matrix>,
) -> Result<ProjectivePose> {
    let read = |key| {
        props
            .iter()
            .find(|p| p.key == key)
            .map_or(Value::Null, |p| p.value)
    };
    let center = if target.is_scroll_control {
        Point { x: 0.5, y: 0.5 }
    } else {
        anchor(values, read(85), target.rtl)?
    };
    let insets = match kind {
        Kind::Divider
        | Kind::Image
        | Kind::Spinner
        | Kind::Svg
        | Kind::Media
        | Kind::Segments
        | Kind::Toggle
        | Kind::Progress
        | Kind::ColorPicker => true,
        Kind::Slider => {
            !target.control.vertical
                && (values.double(read(119)).is_none() || read(169) == Value::Null)
        }
        _ => false,
    };
    if insets && !target.control.mirrored {
        frame.x += padding.leading;
        frame.y += padding.top;
        frame.width = (frame.width - padding.horizontal()).max(0.);
        frame.height = (frame.height - padding.vertical()).max(0.);
    }
    let center = Point {
        x: frame.x + frame.width * center.x,
        y: frame.y + frame.height * center.y,
    };
    let combined = match (leaning, own_matrix) {
        (Some(leaning), Some(own_matrix)) => Some(leaning.concat(own_matrix)),
        (Some(m), None) | (None, Some(m)) => Some(m),
        (None, None) => None,
    };
    let pose = matrix(pose, center);
    Ok(match combined {
        Some(m) => compose(from_matrix(m, center), pose),
        None => pose,
    })
}

pub(super) fn on_path(path: Option<PathShift>, frame: Frame, own: Option<ProjectivePose>) -> ProjectivePose {
    let [x, y] = path.map_or([frame.x, frame.y], |path| path.corner(frame));
    let still = ProjectivePose { center: Point { x, y }, xx: 1., xy: 0., xw: 0., yx: 0., yy: 1., yw: 0., tx: 0., ty: 0., tw: 1. };
    let own = own.unwrap_or(still);
    let Some(path) = path else { return own };
    let away = [x - own.center.x, y - own.center.y];
    let scaled = ProjectivePose {
        center: own.center,
        xx: path.scale,
        yy: path.scale,
        tx: away[0] * (1. - path.scale),
        ty: away[1] * (1. - path.scale),
        ..still
    };
    compose(compose(scaled, own), ProjectivePose { tx: path.shift[0], ty: path.shift[1], ..still })
}

fn from_matrix(m: Matrix, center: Point) -> ProjectivePose {
    ProjectivePose {
        center,
        xx: m.0[0],
        xy: m.0[1],
        xw: m.0[3],
        yx: m.0[4],
        yy: m.0[5],
        yw: m.0[7],
        tx: m.0[12],
        ty: m.0[13],
        tw: m.0[15],
    }
}

pub(super) fn compose(a: ProjectivePose, b: ProjectivePose) -> ProjectivePose {
    ProjectivePose {
        center: a.center,
        xx: b.xx * a.xx + b.yx * a.xy + b.tx * a.xw,
        xy: b.xy * a.xx + b.yy * a.xy + b.ty * a.xw,
        xw: b.xw * a.xx + b.yw * a.xy + b.tw * a.xw,
        yx: b.xx * a.yx + b.yx * a.yy + b.tx * a.yw,
        yy: b.xy * a.yx + b.yy * a.yy + b.ty * a.yw,
        yw: b.xw * a.yx + b.yw * a.yy + b.tw * a.yw,
        tx: b.xx * a.tx + b.yx * a.ty + b.tx * a.tw,
        ty: b.xy * a.tx + b.yy * a.ty + b.ty * a.tw,
        tw: b.xw * a.tx + b.yw * a.ty + b.tw * a.tw,
    }
}

pub(super) fn cube_side(matrix: Option<Matrix>, frame: Frame) -> ProjectivePose {
    let m = matrix.map_or([0.; 16], |matrix| matrix.0);
    ProjectivePose {
        center: Point { x: frame.x + frame.width / 2., y: frame.y + frame.height / 2. },
        xx: m[0],
        xy: m[1],
        xw: m[3],
        yx: m[4],
        yy: m[5],
        yw: m[7],
        tx: m[12],
        ty: m[13],
        tw: m[15],
    }
}

pub(super) fn matrix(pose: Pose, center: Point) -> ProjectivePose {
    let angle = pose.rotation * std::f64::consts::PI / 180.;
    let x = pose.scale[0] * pose.scale[1];
    let y = pose.scale[0] * pose.scale[2];
    ProjectivePose {
        center,
        xx: x * angle.cos(),
        xy: y * angle.sin(),
        xw: 0.,
        yx: -x * angle.sin(),
        yy: y * angle.cos(),
        yw: 0.,
        tx: pose.offset[0],
        ty: pose.offset[1],
        tw: 1.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::{
        Point,
        hit::{Hit, HitEdge, HitNode, HitTree, HitWalk},
    };
    use crate::model::TableRange;

    #[test]
    fn transformed_child_outside_bounds_requires_an_unclipped_path() {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 20.,
            height: 20.,
        };
        let mut nodes = [
            HitNode {
                frame,
                children: TableRange { start: 0, count: 1 },
                moved_child: true,
                escapes_frame: true,
                ..Default::default()
            },
            HitNode {
                frame,
                parent: Some(0),
                pose: Some(0),
                ..Default::default()
            },
        ];
        let poses = [matrix(
            Pose {
                offset: [40., 0.],
                scale: [1., 2., 0.5],
                rotation: 90.,
                flips: false,
            },
            Point { x: 10., y: 10. },
        )];
        let mut tree = HitTree {
            pin_offset: 0.,
            nodes: &mut nodes,
            edges: &[HitEdge {
                child: 1,
                pinned_shift: None,
            }],
            poses: &poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        };
        let mut walk = HitWalk::default();
        let point = Point { x: 58., y: 12. };
        let expected = Point { x: 14., y: 6. };
        let Hit {
            instance,
            point: local,
        } = walk.first(&tree, 0, point, |_| true).unwrap();
        assert_eq!(instance, 1);
        assert_eq!(local, expected);
        assert_eq!(walk.local_point(&tree, 0, 1, point), Some(expected));
        tree.nodes[0].escapes_frame = false;
        assert!(walk.first(&tree, 0, point, |_| true).is_none());
        tree.nodes[0].escapes_frame = true;
        let singular = [matrix(
            Pose {
                scale: [0.; 3],
                ..Default::default()
            },
            Point::default(),
        )];
        tree.poses = &singular;
        assert!(walk.first(&tree, 0, point, |_| true).is_none());
    }

    #[test]
    fn projective_tilt_matrix_maps_screen_point_back_to_local_frame() {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 100.,
        };
        let mut nodes = [
            HitNode {
                frame,
                children: TableRange { start: 0, count: 1 },
                moved_child: true,
                escapes_frame: true,
                ..Default::default()
            },
            HitNode {
                frame,
                parent: Some(0),
                pose: Some(0),
                ..Default::default()
            },
        ];
        let mut tilt = Matrix::IDENTITY;
        tilt.0[11] = -1. / 500.;
        let tilt = tilt.rotated(0.6, [0., 1., 0.]);
        let poses = [compose(
            matrix(Pose::default(), Point { x: 50., y: 50. }),
            from_matrix(tilt, Point { x: 50., y: 50. }),
        )];
        let tree = HitTree {
            pin_offset: 0.,
            nodes: &mut nodes,
            edges: &[HitEdge {
                child: 1,
                pinned_shift: None,
            }],
            poses: &poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        };
        let mut walk = HitWalk::default();
        let dx = 40.;
        let m = tilt.0;
        let w = dx * m[3] + m[15];
        let screen = Point {
            x: 50. + (dx * m[0] + m[12]) / w,
            y: 50. + (dx * m[1] + m[13]) / w,
        };
        let Hit { instance, point } = walk.first(&tree, 0, screen, |_| true).unwrap();
        assert_eq!(instance, 1);
        assert!((point.x - 90.).abs() < 1e-9);
        assert!((point.y - 50.).abs() < 1e-9);
    }

    #[test]
    fn pose_applies_after_leaning_and_own_matrix() {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 100.,
        };
        let mut nodes = [
            HitNode {
                frame,
                children: TableRange { start: 0, count: 1 },
                moved_child: true,
                escapes_frame: true,
                ..Default::default()
            },
            HitNode {
                frame,
                parent: Some(0),
                pose: Some(0),
                ..Default::default()
            },
        ];
        let mut yaw = Matrix::IDENTITY;
        yaw.0[11] = -1. / 500.;
        let leaning = yaw.rotated(0.5, [0., 1., 0.]);
        let own_matrix = Matrix::IDENTITY.rotated(-0.5, [0., 1., 0.]);
        let pose = Pose {
            offset: [12., -8.],
            scale: [2., 1., 1.],
            ..Default::default()
        };
        let combined = leaning.concat(own_matrix);
        let center = Point { x: 50., y: 50. };
        let poses = [compose(from_matrix(combined, center), matrix(pose, center))];
        let tree = HitTree {
            pin_offset: 0.,
            nodes: &mut nodes,
            edges: &[HitEdge {
                child: 1,
                pinned_shift: None,
            }],
            poses: &poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        };
        let mut walk = HitWalk::default();
        let dx = 30.;
        let dy = 10.;
        let v = [dx, dy, 0., 1.];
        let mut t = [0.; 4];
        for c in 0..4 {
            t[c] = v[0] * combined.0[c]
                + v[1] * combined.0[4 + c]
                + v[2] * combined.0[8 + c]
                + v[3] * combined.0[12 + c];
        }
        let screen = Point {
            x: 50. + (t[0] / t[3]) * 2. + 12.,
            y: 50. + (t[1] / t[3]) * 2. - 8.,
        };
        let Hit { instance, point } = walk.first(&tree, 0, screen, |_| true).unwrap();
        assert_eq!(instance, 1);
        assert!((point.x - (50. + dx)).abs() < 1e-9);
        assert!((point.y - (50. + dy)).abs() < 1e-9);
    }

    #[test]
    fn four_by_four_composition_preserves_z_cross_terms_before_projection() {
        let frame = Frame {
            x: 0.,
            y: 0.,
            width: 100.,
            height: 100.,
        };
        let mut nodes = [
            HitNode {
                frame,
                children: TableRange { start: 0, count: 1 },
                moved_child: true,
                escapes_frame: true,
                ..Default::default()
            },
            HitNode {
                frame,
                parent: Some(0),
                pose: Some(0),
                ..Default::default()
            },
        ];
        let mut perspective = Matrix::IDENTITY;
        perspective.0[11] = -1. / 400.;
        let leaning = perspective.rotated(0.6, [0., 1., 0.]);
        let own_matrix = Matrix::IDENTITY.rotated(0.5, [1., 0., 0.]);
        let combined = leaning.concat(own_matrix);
        let center = Point { x: 50., y: 50. };
        let poses = [compose(
            from_matrix(combined, center),
            matrix(Pose::default(), center),
        )];
        let tree = HitTree {
            pin_offset: 0.,
            nodes: &mut nodes,
            edges: &[HitEdge {
                child: 1,
                pinned_shift: None,
            }],
            poses: &poses,
            lazy: &[],
            offsets: &[],
            grid_starts: &[],
            row_edges: &[],
            content_poses: &[],
        };
        let mut walk = HitWalk::default();
        let dx = 35.;
        let dy = 20.;
        let m = combined.0;
        let w = dx * m[3] + dy * m[7] + m[15];
        let screen = Point {
            x: 50. + (dx * m[0] + dy * m[4] + m[12]) / w,
            y: 50. + (dx * m[1] + dy * m[5] + m[13]) / w,
        };
        let Hit { instance, point } = walk.first(&tree, 0, screen, |_| true).unwrap();
        assert_eq!(instance, 1);
        assert!((point.x - (50. + dx)).abs() < 1e-9);
        assert!((point.y - (50. + dy)).abs() < 1e-9);
    }
}
