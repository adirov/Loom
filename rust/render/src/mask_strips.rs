use crate::{Frame, geometry::Edges};
use loom_runtime::display::MaskBand;

const STEPS: i32 = 12;

pub fn cut(band: MaskBand, area: Edges, scale: f64, [by, from]: [f64; 2]) -> Vec<(Frame, f64)> {
    if !area.positive() {
        return Vec::new();
    }
    let mut edges = vec![area.left];
    for step in 0..=2 * STEPS {
        let at = band.center + band.reach * (f64::from(step) / f64::from(STEPS) - 1.);
        let edge = ((at * by + from) * scale).round() / scale;
        if edge > edges[edges.len() - 1] && edge < area.right {
            edges.push(edge);
        }
    }
    edges.push(area.right);
    edges
        .windows(2)
        .map(|pair| {
            let [left, right] = [pair[0], pair[1]];
            let alpha = band.alpha(((left + right) / 2. - from) / by);
            (Edges { left, right, ..area }.points(1.), alpha)
        })
        .collect()
}
