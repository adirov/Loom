use super::{shade::Content, shader::Arguments};
use loom_render::silhouette::Silhouette;

pub fn finest(arguments: &Arguments) -> f32 {
    let [radius, sigma, ..] = arguments[0];
    loom_render::silhouette::finest(radius, sigma)
}

pub fn draw(content: &Content<'_>, arguments: &Arguments) -> Vec<u8> {
    let [radius, blur, gain, bias] = arguments[0];
    let spec = Silhouette {
        radius,
        blur,
        gain,
        bias,
        tint: arguments[1],
        invert: arguments[2][0] > 0.,
    };
    loom_render::silhouette::draw(content.pixels, content.columns, content.density, spec, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 41;
    const WHITE: [f32; 4] = [1.; 4];

    fn alphas(look: [f32; 4], tint: [f32; 4], invert: f32, inside: impl Fn(usize, usize) -> bool) -> Vec<[u8; 4]> {
        let pixels: Vec<_> = (0..SIDE * SIDE).map(|i| if inside(i % SIDE, i / SIDE) { [0, 90, 0, 255] } else { [0; 4] }).collect();
        let content = Content { pixels: &pixels, columns: SIDE, rows: SIDE, origin: [0.; 2], density: [2.; 2] };
        let mut arguments = [[0.; 4]; 8];
        arguments[..3].copy_from_slice(&[look, tint, [invert, 0., 0., 0.]]);
        draw(&content, &arguments).as_chunks::<4>().0.to_vec()
    }

    fn square(x: usize, y: usize) -> bool {
        (15..26).contains(&x) && (15..26).contains(&y)
    }

    fn area(shown: &[[u8; 4]]) -> f32 {
        shown.iter().map(|pixel| f32::from(pixel[3]) / 255.).sum()
    }

    #[test]
    fn a_radius_grows_and_shrinks_the_outline() {
        let at = |shown: &[[u8; 4]], x: usize, y: usize| shown[y * SIDE + x][3];
        let grown = alphas([4., 0., 0., 0.], WHITE, 0., square);
        assert_eq!([6, 7, 33, 34].map(|x| at(&grown, x, 20)), [0, 255, 255, 0]);
        assert_eq!((at(&grown, 9, 9), at(&grown, 8, 8)), (255, 0));
        let half = alphas([0.25, 0., 0., 0.], WHITE, 0., square);
        assert_eq!([13, 14, 15].map(|x| at(&half, x, 20)), [0, 128, 255]);
        let shrunk = alphas([-2., 0., 0., 0.], WHITE, 0., square);
        assert_eq!([18, 19, 21, 22].map(|x| at(&shrunk, x, 20)), [0, 255, 255, 0]);
        assert_eq!(area(&alphas([-3., 0., 0., 0.], WHITE, 0., square)), 0.);
        let full = alphas([-1., 0., 0., 0.], WHITE, 0., |_, _| true);
        assert_eq!([1, 2, 38, 39].map(|x| at(&full, x, 20)), [0, 255, 255, 0]);
    }

    #[test]
    fn a_large_disc_is_round() {
        let shown = alphas([8., 0., 0., 0.], WHITE, 0., |x, y| (x, y) == (20, 20));
        let wanted = std::f32::consts::PI * 16.5 * 16.5;
        assert!((area(&shown) - wanted).abs() < 0.03 * wanted, "{} {wanted}", area(&shown));
    }

    #[test]
    fn a_blur_keeps_the_area_and_a_threshold_restores_the_edge() {
        let soft = alphas([0., 1., 0., 0.], WHITE, 0., square);
        assert!((area(&soft) - 121.).abs() < 1., "{}", area(&soft));
        assert!((90..165).contains(&soft[20 * SIDE + 15][3]));
        let cut = alphas([0., 1., 255., 0.5 - 0.5 * 255.], WHITE, 0., square);
        assert!(cut[20 * SIDE + 15][3] == 255 && cut[20 * SIDE + 14][3] == 0 && cut[15 * SIDE + 15][3] == 0);
    }

    #[test]
    fn the_silhouette_takes_one_color_and_can_be_inverted() {
        let tint = [1., 0.5, 0., 0.5];
        let shown = alphas([0.; 4], tint, 0., square);
        assert_eq!((shown[20 * SIDE + 20], shown[0]), ([128, 64, 0, 128], [0; 4]));
        let inverted = alphas([0.; 4], tint, 1., square);
        assert_eq!((inverted[20 * SIDE + 20], inverted[0]), ([0; 4], [128, 64, 0, 128]));
    }

    #[test]
    fn a_large_radius_lowers_the_resolution() {
        let look = |radius: f32, sigma: f32| finest(&[[radius, sigma, 0., 0.], [0.; 4], [0.; 4], [0.; 4], [0.; 4], [0.; 4], [0.; 4], [0.; 4]]);
        assert_eq!((look(-64., 8.), look(2., 64.)), (0.5, 0.5));
        assert!(look(0., 0.) > 1e6);
    }
}
