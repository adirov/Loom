use crate::{Frame, shader_fills::positive};

pub fn lengths(shape: [f32; 4], stack: [f32; 4], detail: f64, time: f32) -> Vec<[f32; 4]> {
    let [seed, count, radius, wave] = shape;
    let knots = (positive(count, 12.) as usize).clamp(3, 32);
    let steps = ((detail.min(512.) / knots as f64) as usize).max(4);
    let layers = (positive(stack[0], 2.) as usize).clamp(1, 4);
    let inset = positive(stack[1], 0.1);
    let random = |salt: f32| {
        let x = (seed * 12.9898 + salt * 78.233).sin() * 43_758.547;
        x - x.floor()
    };
    let mut samples = vec![[0.; 4]; knots * steps];
    for layer in 0..layers {
        let waves: [_; 3] = std::array::from_fn(|i| {
            let salt = (layer * 16 + i) as f32;
            let height = (0.1 + 0.2 * random(salt)) * 0.3;
            let pace = 2. / ((0.4 + 0.1 * random(salt + 8.)) * 0.3);
            (height, pace)
        });
        let mut reaches = [0.; 32];
        for (knot, reach) in reaches[..knots].iter_mut().enumerate() {
            let sum = waves.iter().fold(0., |sum, &(height, pace)| {
                sum + height * (pace * knot as f32 + 0.3 * pace * time).sin()
            });
            *reach = positive(radius, 0.45) + positive(wave, 0.05) * sum;
        }
        let scale = (1. - layer as f32 * inset).max(0.);
        for (knot, section) in samples.chunks_exact_mut(steps).enumerate() {
            let [a, b, c, d] = [knots - 1, 0, 1, 2].map(|i| reaches[(knot + i) % knots]);
            let bend = 2. * a - 5. * b + 4. * c - d;
            let twist = 3. * b - a - 3. * c + d;
            for (i, sample) in section.iter_mut().enumerate() {
                let t = i as f32 / steps as f32;
                sample[layer] = (b + 0.5 * t * (c - a + t * (bend + t * twist))).max(0.) * scale;
            }
        }
    }
    for sample in &mut samples {
        sample[..layers].sort_unstable_by(|a, b| b.total_cmp(a));
    }
    samples
}

pub fn hold(point: [f64; 2], size: [f64; 2], [tl, tr, br, bl]: [f64; 4]) -> [f64; 2] {
    let [w, h] = size.map(|v| v / 2.);
    let (x, y) = (point[0] - w, point[1] - h);
    let far = x.hypot(y);
    if far == 0. {
        return point;
    }
    let radius = match (x < 0., y < 0.) {
        (true, true) => tl,
        (false, true) => tr,
        (false, false) => br,
        (true, false) => bl,
    };
    let (dx, dy) = (x.abs() / far, y.abs() / far);
    let (cx, cy) = (w - radius, h - radius);
    let mut edge = (w / dx).min(h / dy);
    if edge * dx > cx && edge * dy > cy {
        let along = dx * cx + dy * cy;
        edge = along
            + (along * along - cx * cx - cy * cy + radius * radius)
                .max(0.)
                .sqrt();
    }
    if edge < far {
        [w + x / far * edge, h + y / far * edge]
    } else {
        point
    }
}

pub fn opacity(depth: usize, alpha: f64, ink: f64) -> f64 {
    let covered = |n: usize| ink * (1. - (1. - alpha).powf(n as f64));
    let below = covered(depth);
    if below < 1. {
        (covered(depth + 1) - below) / (1. - below)
    } else {
        0.
    }
}

pub struct BlobLayer {
    pub color: [f64; 4],
    pub verbs: Vec<u8>,
    pub coordinates: Vec<f32>,
}

pub fn layers(
    arguments: &[[f32; 4]; 8],
    time: f32,
    frame: Frame,
    radii: [f64; 4],
) -> Vec<BlobLayer> {
    if frame.width <= 0. || frame.height <= 0. {
        return Vec::new();
    }
    let [r, g, b, a] = if arguments[0][3] > 0. {
        arguments[0].map(f64::from)
    } else {
        [1.; 4]
    };
    let alpha = f64::from(positive(arguments[2][2], 0.35).min(1.));
    let rounded = radii != [0.; 4];
    let detail = if rounded { 28. } else { 7. };
    let samples = lengths(
        arguments[1],
        arguments[2],
        detail * frame.width.max(frame.height).sqrt(),
        time,
    );
    let mut result = Vec::new();
    for depth in 0..4 {
        if !samples.iter().any(|sample| sample[depth] > 0.) {
            break;
        }
        let mut verbs = Vec::with_capacity(samples.len() + 1);
        let mut coordinates = Vec::with_capacity(samples.len() * 2);
        for (i, sample) in samples.iter().enumerate() {
            let angle = std::f64::consts::TAU * i as f64 / samples.len() as f64;
            let length = f64::from(sample[depth]);
            let point = [
                frame.width * (0.5 + length * angle.cos()),
                frame.height * (0.5 - length * angle.sin()),
            ];
            let [dx, dy] = if rounded {
                hold(point, [frame.width, frame.height], radii)
            } else {
                point
            };
            verbs.push(if i == 0 { 0 } else { 1 });
            coordinates.push((frame.x + dx) as f32);
            coordinates.push((frame.y + dy) as f32);
        }
        verbs.push(4);
        result.push(BlobLayer {
            color: [r, g, b, opacity(depth, alpha, a)],
            verbs,
            coordinates,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_samples_wrap_and_sort_nested_layers() {
        let lengths = lengths([0.; 4], [4., 0.001, 0., 0.], 70., 0.);
        assert_eq!(lengths.len(), 60);
        assert_eq!(lengths[0][0], 0.45);
        assert!(
            lengths
                .iter()
                .all(|length| length.windows(2).all(|p| p[0] >= p[1]))
        );
        assert!(lengths.iter().any(|length| length[0] > 0.45));
    }

    #[test]
    fn overlapping_layers_share_the_ink_opacity() {
        let outer = opacity(0, 0.5, 0.5);
        let inner = opacity(1, 0.5, 0.5);
        assert_eq!(outer, 0.25);
        assert_eq!(outer + inner * (1. - outer), 0.375);
        assert_eq!(opacity(1, 1., 1.), 0.);
    }

    #[test]
    fn rounded_corner_holds_the_outline_on_its_ray() {
        let point = hold([10., 10.], [10., 10.], [0., 0., 5., 0.]);
        assert!((point[0] - (5. + 5. / 2f64.sqrt())).abs() < 1e-12);
        assert_eq!(point[0], point[1]);
        assert_eq!(hold([3., 3.], [10., 10.], [5.; 4]), [3., 3.]);
    }
}
