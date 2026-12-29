#![forbid(unsafe_code)]

const RADII: [f32; 7] = [0., 2., 4.47, 9.17, 18.44, 36.93, 73.9];

#[repr(C)]
#[derive(Default)]
pub(crate) struct Focus {
    pub(crate) center: f32,
    pub(crate) band: f32,
    pub(crate) blur: f32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Rows {
    pub(crate) top: isize,
    pub(crate) bottom: isize,
}

impl Focus {
    pub(crate) fn new(center: f32, band: f32, blur: f32) -> Self {
        Self {
            center: center.clamp(0., 1.),
            band: band.clamp(0., 0.5),
            blur: blur.clamp(0., 24.),
        }
    }

    pub(crate) fn ramp(&self, y: f32) -> f32 {
        let offset = y - self.center;
        let side = if offset < 0. {
            self.center
        } else {
            1. - self.center
        };
        let t = ((offset.abs() - self.band) / (side - self.band).max(1e-4)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    pub(crate) fn rows(&self, height: isize) -> Rows {
        let height = height.max(0);
        let top = (height as f32 * (self.center - self.band)).ceil() as isize;
        let bottom = (height as f32 * (self.center + self.band)).floor() as isize;
        let top = top.saturating_add(1).clamp(0, height);
        let bottom = bottom.saturating_sub(1).clamp(0, height);
        if top >= bottom {
            Rows {
                top: height,
                bottom: height,
            }
        } else {
            Rows { top, bottom }
        }
    }
}

pub(crate) fn level(sigma: f32) -> f32 {
    let mut level = 0.;
    for (index, (&low, &high)) in RADII.iter().zip(&RADII[1..]).enumerate() {
        if sigma > low {
            level = index as f32
                + ((sigma * sigma - low * low) / (high * high - low * low)).clamp(0., 1.);
        }
    }
    level
}

pub(crate) fn count(sigma: f32, width: isize, height: isize) -> isize {
    let mut side = width.min(height);
    let mut count = 0;
    for &radius in &RADII[1..] {
        if side < 4 || !(sigma > 0.) {
            break;
        }
        count += 1;
        if radius >= sigma {
            break;
        }
        side = side / 2 + side % 2;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_takes_only_the_rows_and_levels_outside_focus() {
        let focus = Focus::new(0.625, 0.125, 8.);
        assert_eq!(focus.ramp(0.), 1.);
        assert_eq!(focus.ramp(0.75), 0.);
        assert_eq!(focus.ramp(1.), 1.);
        assert_eq!(focus.ramp(0.25), focus.ramp(0.875));
        assert_eq!(level(1.), 0.25);
        assert_eq!(level(4.47), 2.);
        assert_eq!(count(12., 2200, 1400), 4);
        assert_eq!(count(48., 16, 40), 3);
        let rows = focus.rows(100);
        assert_eq!((rows.top, rows.bottom), (51, 74));
        let joined = Focus::new(0.5, 0., 6.).rows(10);
        assert_eq!((joined.top, joined.bottom), (10, 10));
    }
}
