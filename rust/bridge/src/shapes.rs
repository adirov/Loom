#![forbid(unsafe_code)]

use loom_motion::{FlowPath, Point, RadialProgressGlyphGeometry as Glyph, Size, effects};

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomRadialSegment {
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomRadialShape {
    stem: LoomRadialSegment,
    first: LoomRadialSegment,
    second: LoomRadialSegment,
    line_width: f64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomBlurRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LoomBlurFrames {
    gradient: LoomBlurRect,
    solid: LoomBlurRect,
}

pub(crate) fn glyph(kind: u32, diameter: f64, inner: f64, value: f64) -> LoomRadialShape {
    let g = match kind {
        0 => Glyph::arrow(diameter),
        1 => Glyph::cross(diameter, inner),
        _ => Glyph::morph(diameter, inner, value),
    };
    let [stem, first, second] = [g.stem, g.first, g.second]
        .map(|s| LoomRadialSegment { from_x: s.from.x, from_y: s.from.y, to_x: s.to.x, to_y: s.to.y });
    LoomRadialShape { stem, first, second, line_width: g.line_width }
}

pub(crate) fn flow_path(diameter: f64, x: f64, y: f64, radius: f64, output: &mut [f64]) -> bool {
    let path = FlowPath::new(diameter, Point { x, y }, radius);
    let m = path.measure;
    let head = [m.stem_length, m.entry_distance, m.entry_angle, Glyph::arrow(diameter).line_width];
    let points = path.points.iter().flat_map(|p| [p.x, p.y]);
    write(output, head.into_iter().chain(points).chain(path.distances.iter().copied()))
}

pub(crate) fn blur_frames(width: f64, height: f64, shown: f64, edge: f64, top: bool) -> LoomBlurFrames {
    let layout = effects::blur(Size { width, height }, shown, edge, top);
    let [gradient, solid] = [layout.gradient, layout.solid]
        .map(|r| LoomBlurRect { x: r.origin.x, y: r.origin.y, width: r.size.width, height: r.size.height });
    LoomBlurFrames { gradient, solid }
}

pub(crate) fn blur_stops(output: &mut [f64]) -> bool {
    write(output, effects::GRADIENT_STOPS.iter().flat_map(|&(at, alpha)| [at, alpha]))
}

fn write(output: &mut [f64], values: impl Iterator<Item = f64>) -> bool {
    let mut written = 0;
    for value in values {
        let Some(slot) = output.get_mut(written) else { return false };
        *slot = value;
        written += 1;
    }
    written == output.len()
}
