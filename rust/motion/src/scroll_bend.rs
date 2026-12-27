use crate::transforms::Matrix;
use std::f64::consts::FRAC_PI_2;
use std::sync::LazyLock;

const DEPTH: f64 = 25.;
const LEAD: f64 = 4.;
const STRIPS: usize = 8;
const PERSPECTIVE: f64 = 1. / 240.;
pub const BAND: f64 = DEPTH - LEAD;
pub const FADE: f64 = 6.;
pub const ALPHAS: [f32; 6] = [1., 0.96, 0.84, 0.64, 0.36, 0.];

pub struct Profile {
    pub length: f64,
    pub points: Vec<(f64, f64)>,
}

static PROFILE: LazyLock<Profile> = LazyLock::new(|| {
    let step = FRAC_PI_2 / STRIPS as f64;
    let length = 2. * (step / 2.).sin() * DEPTH;
    let mut lens = Matrix::IDENTITY;
    lens.0[11] = PERSPECTIVE;
    let mut profile = Profile { length: 0., points: Vec::new() };
    for strip in 0..STRIPS {
        let angle = strip as f64 * step;
        let [a, _, _, _, _, d, _, q, _, _, _, _, _, y, _, r] = lens
            .translated(0., angle.sin() * DEPTH, (1. - angle.cos()) * DEPTH)
            .rotated(angle + step / 2., [1., 0., 0.])
            .0;
        let place = |at: f64| ((d * at + y) / (q * at + r), a / (q * at + r));
        profile.points.extend([place(0.), place(length)]);
        profile.length += length;
        if place(length).0 >= BAND {
            break;
        }
    }
    profile
});

pub fn profile() -> &'static Profile {
    &PROFILE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strips_cover_the_band_without_gaps_and_shrink_towards_the_edge() {
        let Profile { length, points } = profile();
        assert_eq!(points[0], (0., 1.));
        assert!(points.last().unwrap().0 >= BAND);
        assert!(points[points.len() - 3].0 < BAND);
        assert!(points.windows(2).all(|pair| pair[1].0 >= pair[0].0 - 1e-9 && pair[1].1 <= pair[0].1 + 1e-9));
        assert!(points[1..points.len() - 1].chunks(2).all(|pair| (pair[0].0 - pair[1].0).abs() < 1e-9));
        assert!(*length > BAND && *length < DEPTH * FRAC_PI_2);
    }
}
