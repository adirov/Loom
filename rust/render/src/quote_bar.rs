use crate::{Frame, runtime::Rgba};

pub const WIDTH: f64 = 3.;
const RADIUS: f64 = 3.;
const STEP: f64 = 18.;
const SLANT: f64 = 3.;
const BASE_ALPHA: f64 = 0.2;
const TERTIARY_ALPHA: f64 = 0.4;
const TALLEST: f64 = 1_000_000.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuoteBar {
    pub color: Rgba,
    stripes: Option<Stripes>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stripes {
    first: f64,
    height: f64,
    inks: [Option<Rgba>; 2],
}

impl QuoteBar {
    pub fn new(color: Rgba, secondary: Option<Rgba>, tertiary: Option<Rgba>) -> Self {
        let Some(secondary) = secondary else {
            return Self { color, stripes: None };
        };
        let is_monochrome = (secondary[3] - BASE_ALPHA).abs() < 0.001;
        let first = match (tertiary.is_some(), is_monochrome) {
            (true, true) => -2.,
            (true, false) => 0.,
            (false, true) => -4.,
            (false, false) => 5.,
        };
        let [red, green, blue, alpha] = color;
        let faint = [red, green, blue, TERTIARY_ALPHA];
        Self {
            color: if is_monochrome { [red, green, blue, alpha * BASE_ALPHA] } else { color },
            stripes: Some(Stripes {
                first,
                height: if tertiary.is_some() { 6. } else { 9. },
                inks: [Some(if is_monochrome { color } else { secondary }), tertiary.map(|own| if is_monochrome { faint } else { own })],
            }),
        }
    }

    pub fn stripes<E>(self, bar: Frame, draw: impl FnMut(Rgba, &[[f64; 2]]) -> Result<(), E>) -> Result<(), E> {
        self.stripes_with_radius(bar, RADIUS, draw)
    }

    pub fn stripes_with_radius<E>(
        self,
        bar: Frame,
        radius: f64,
        draw: impl FnMut(Rgba, &[[f64; 2]]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.stripes_in(bar, radius, 0. ..f64::INFINITY, draw)
    }

    pub fn stripes_in<E>(
        self, bar: Frame, radius: f64, visible: std::ops::Range<f64>,
        mut draw: impl FnMut(Rgba, &[[f64; 2]]) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(stripes) = self.stripes.filter(|_| bar.height < TALLEST) else {
            return Ok(());
        };
        let mut points = Vec::with_capacity(16);
        for (ink, below) in stripes.inks.into_iter().zip([0., stripes.height]) {
            let Some(ink) = ink else { continue };
            let start = (visible.start - stripes.first - below - stripes.height - SLANT) / STEP;
            let mut down = start.ceil().max(0.) * STEP;
            while down < bar.height && down + stripes.first + below < visible.end {
                points.clear();
                stripes.trace(bar.y + stripes.first + down + below, bar, radius, &mut points);
                draw(ink, &points)?;
                down += STEP;
            }
        }
        Ok(())
    }
}

impl Stripes {
    fn trace(self, top: f64, bar: Frame, radius: f64, points: &mut Vec<[f64; 2]>) {
        let left = top + SLANT;
        let right = bar.x + bar.width;
        let bottom = bar.y + bar.height;
        let radius = radius.min(bar.height / 2.);
        if top >= bar.y + radius && left + self.height <= bottom - radius {
            points.extend([[bar.x, left], [right, top], [right, top + self.height], [bar.x, left + self.height]]);
            return;
        }
        let arc = (0..5).map(|step| {
            let (sin, cos) = (f64::from(step) * std::f64::consts::PI / 8.).sin_cos();
            [radius * (1. - cos), radius * (1. - sin)]
        });
        let mut lower = [[0.; 2]; 6];
        let mut count = 0;
        let mut last: Option<([f64; 2], f64)> = None;
        for [x, corner] in arc.chain((radius < bar.width).then_some([bar.width, 0.])) {
            let edge = left - SLANT * x / bar.width;
            let point = [bar.x + x, edge.max(bar.y + corner)];
            let room = (edge + self.height).min(bottom - corner) - point[1];
            if let Some((before, held)) = last
                && (held > 0.) != (room > 0.)
            {
                let part = held / (held - room);
                points.push([before[0] + (point[0] - before[0]) * part, before[1] + (point[1] - before[1]) * part]);
            }
            if room > 0. {
                points.push(point);
                lower[count] = [point[0], point[1] + room];
                count += 1;
            }
            last = Some((point, room));
        }
        points.extend(lower[..count].iter().rev());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: Rgba = [0., 0., 1., 1.];
    const RED: Rgba = [1., 0., 0., 1.];
    const FAINT: Rgba = [0., 0., 1., 0.2];

    fn bar(height: f64) -> Frame {
        Frame { x: 10., y: 20., width: WIDTH, height }
    }

    fn drawn(quote: QuoteBar, height: f64) -> Vec<(Rgba, Vec<[f64; 2]>)> {
        let mut drawn = Vec::new();
        quote
            .stripes(bar(height), |ink, points| {
                drawn.push((ink, points.to_vec()));
                Ok::<_, ()>(())
            })
            .unwrap();
        drawn
    }

    #[test]
    fn a_bar_of_one_color_has_no_stripes() {
        let quote = QuoteBar::new(BLUE, None, Some(RED));
        assert_eq!(quote.color, BLUE);
        assert!(drawn(quote, 60.).is_empty());
    }

    #[test]
    fn a_second_color_goes_down_in_slanted_stripes() {
        let quote = QuoteBar::new(BLUE, Some(RED), None);
        assert_eq!(quote.color, BLUE);
        let stripes = drawn(quote, 60.);
        assert_eq!(stripes.len(), 4);
        assert!(stripes.iter().all(|(ink, _)| *ink == RED));
        assert_eq!(stripes[0].1, [[10., 28.], [13., 25.], [13., 34.], [10., 37.]]);
        assert_eq!(stripes[1].1[1], [13., 43.]);
    }

    #[test]
    fn a_third_color_follows_the_second() {
        let green = [0., 1., 0., 1.];
        let stripes = drawn(QuoteBar::new(BLUE, Some(RED), Some(green)), 40.);
        let inks: Vec<_> = stripes.iter().map(|(ink, _)| *ink).collect();
        assert_eq!(inks, [RED, RED, RED, green, green, green]);
        assert_eq!(stripes[1].1, [[10., 41.], [13., 38.], [13., 44.], [10., 47.]]);
        assert_eq!(stripes[3].1, [[10., 29.], [13., 26.], [13., 32.], [10., 35.]]);
    }

    #[test]
    fn one_color_in_two_strengths_fades_the_bar() {
        let quote = QuoteBar::new(BLUE, Some(FAINT), Some(RED));
        assert_eq!(quote.color, FAINT);
        let stripes = drawn(quote, 20.);
        let third = [0., 0., 1., 0.4];
        assert_eq!(stripes.iter().map(|(ink, _)| *ink).collect::<Vec<_>>(), [BLUE, BLUE, third, third]);
    }

    #[test]
    fn a_stripe_stays_inside_the_round_ends() {
        for height in [1., 4., 5.5, 6., 24., 31., 60.] {
            let radius = RADIUS.min(height / 2.);
            for quote in [
                QuoteBar::new(BLUE, Some(RED), None),
                QuoteBar::new(BLUE, Some(FAINT), None),
                QuoteBar::new(BLUE, Some(RED), Some(RED)),
                QuoteBar::new(BLUE, Some(FAINT), Some(RED)),
            ] {
                for [x, y] in drawn(quote, height).into_iter().flat_map(|(_, points)| points) {
                    let across = (13. - x).min(3.);
                    let corner = if x - 10. >= radius { 0. } else { radius - (radius * radius - (10. + radius - x).powi(2)).max(0.).sqrt() };
                    assert!((0. ..=3.).contains(&across), "{height} {x} {y}");
                    assert!(y >= 20. + corner - 0.13 && y <= 20. + height - corner + 0.13, "{height} {x} {y} {corner}");
                }
            }
        }
    }
}
