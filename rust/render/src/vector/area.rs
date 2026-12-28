use super::{VectorNode, VectorPicture, VectorStroke, VectorTransform, affine, coordinate_count, path_bounds};
use crate::{Frame, drawing::Join, geometry::Affine, list::{Error, MAX_GROUP_DEPTH}};

pub fn effect_transform(t: Affine) -> VectorTransform {
    VectorTransform {
        a: t.a,
        b: t.b,
        c: t.c,
        d: t.d,
        tx: 0.,
        ty: 0.,
    }
}

pub fn union_frame(a: Option<Frame>, b: Option<Frame>) -> Option<Frame> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Some(Frame {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    })
}

fn expand_frame(frame: Frame, by: f64) -> Frame {
    Frame {
        x: frame.x - by,
        y: frame.y - by,
        width: frame.width + 2. * by,
        height: frame.height + 2. * by,
    }
}

fn stroke_reach(n: &VectorNode, t: Affine, stroke: Option<VectorStroke<'_>>, unit: f64) -> f64 {
    if !n.is_stroked() {
        return 0.;
    }
    let mitered = stroke.and_then(|s| s.join).map_or(n.join == 0, |j| j == Join::Miter);
    let width = stroke
        .and_then(|s| s.width)
        .map_or(f64::from(n.stroke_width) * t.magnitude(), |w| w * unit);
    let limit = if mitered { f64::from(n.miter) } else { 1. }.max(std::f64::consts::SQRT_2);
    width / 2. * limit
}

pub fn node_verbs_points<'a>(
    source: &'a VectorPicture<'_>,
    points: &'a [f32],
    node: &VectorNode,
) -> Result<(&'a [u8], &'a [f32]), Error> {
    let start = node.verb_start as usize;
    let count = node.verb_count as usize;
    let verbs = source.verbs.get(start..start + count).ok_or(Error::Index)?;
    let pstart = node.point_start as usize;
    let pcount = coordinate_count(verbs)?;
    let pts = points.get(pstart..pstart + pcount).ok_or(Error::Index)?;
    Ok((verbs, pts))
}

pub fn painted_area(
    source: &VectorPicture<'_>,
    points: &[f32],
    index: usize,
    t: Affine,
    stroke: Option<VectorStroke<'_>>,
    unit: f64,
    depth: usize,
) -> Result<Option<Frame>, Error> {
    if depth > MAX_GROUP_DEPTH {
        return Err(Error::Limit);
    }
    let n = source.nodes.get(index).ok_or(Error::Index)?;
    if !n.is_group {
        let (verbs, pts) = node_verbs_points(source, points, n)?;
        let Some(bounds) = path_bounds(verbs, pts, t, false)? else {
            return Ok(None);
        };
        let edge = stroke_reach(n, t, stroke, unit);
        return Ok(Some(expand_frame(bounds, edge)));
    }
    let mut area = None;
    let mut child = index + 1;
    let end = (n.end as usize).min(source.nodes.len());
    while child < end {
        let next = source.nodes[child];
        let local = affine(source, next.transform).then(t);
        area = union_frame(
            area,
            painted_area(source, points, child, local, stroke, unit, depth + 1)?,
        );
        child = (child + 1).max(next.end as usize);
    }
    let Some(area) = area else {
        return Ok(None);
    };
    if n.effect >= 0 {
        let effect = source.effects.get(n.effect as usize).ok_or(Error::Index)?;
        let reach = f64::from(effect.reach(&effect_transform(t)));
        return Ok(Some(expand_frame(area, reach)));
    }
    Ok(Some(area))
}
