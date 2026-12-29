#![forbid(unsafe_code)]

mod effects;

use loom_pixels::{Clip, Image, Page};

fn sizes<const COUNT: usize>(program: &mut &[f64]) -> Option<[usize; COUNT]> {
    let (numbers, rest) = program.split_first_chunk()?;
    *program = rest;
    let is_size = |&number: &f64| (0.0..1e15).contains(&number) && number.fract() == 0.0;
    numbers
        .iter()
        .all(is_size)
        .then(|| numbers.map(|number| number as usize))
}

pub(crate) fn draw(program: &[f64], bytes: &[u8], mask: &[f32], pixels: &mut [u8]) -> bool {
    drawn(program, bytes, mask, pixels).is_some()
}

fn drawn(mut program: &[f64], mut bytes: &[u8], mask: &[f32], pixels: &mut [u8]) -> Option<()> {
    let [width, height, bytes_per_row, is_opaque] = sizes(&mut program)?;
    let [left, right, top, bottom, is_crisp, count] = sizes(&mut program)?;
    let mut images = Vec::new();
    for _ in 0..count {
        let [width, height, bytes_per_row, length] = sizes(&mut program)?;
        let (image, rest) = bytes.split_at_checked(length)?;
        images.push(Image::new(image, width, height, bytes_per_row)?);
        bytes = rest;
    }
    let page = Page {
        width,
        height,
        bytes_per_row,
        is_opaque: is_opaque == 1,
    };
    if matches!(program.first(), Some(&effects::CORNERS | &effects::SHADOW)) {
        if [left, right, top, bottom, is_crisp, count, is_opaque] != [0, width, 0, height, 0, 0, 0]
            || !mask.is_empty()
            || !bytes.is_empty()
        {
            return None;
        }
        return effects::apply(&page, program, pixels);
    }
    let clip = Clip {
        columns: left..right,
        rows: top..bottom,
        mask: (!mask.is_empty()).then_some(mask),
        is_crisp: is_crisp == 1,
    };
    loom_pixels::draw(pixels, &page, program, &images, Some(&clip)).ok()
}

pub(crate) fn coverage(mut program: &[f64], mask: &[f32], values: &mut [f32]) -> bool {
    let Some([width, height, even_odd, is_crisp]) = sizes(&mut program) else {
        return false;
    };
    let is_whole = mask.is_empty() || mask.len() == values.len();
    if !is_whole || loom_pixels::coverage(program, width, height, even_odd == 1, values).is_err() {
        return false;
    }
    if is_crisp == 1 {
        for value in values.iter_mut() {
            *value = if *value > 1.0 / 512.0 { 1.0 } else { 0.0 };
        }
    }
    for (value, part) in values.iter_mut().zip(mask) {
        *value *= part;
    }
    true
}

pub(crate) fn bounds(path: &[f64], bounds: &mut [f64]) -> bool {
    let Ok(Some(found)) = loom_pixels::bounds(path) else {
        return false;
    };
    let is_whole = bounds.len() == found.len();
    if is_whole {
        bounds.copy_from_slice(&found);
    }
    is_whole
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: [f64; 12] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    const LEFT: [f64; 13] = [
        0.0, 0.0, 0.0, 1.0, 1.0, 0.5, 0.5, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0,
    ];
    const PAGE: [f64; 10] = [2.0, 1.0, 8.0, 0.0, 0.0, 2.0, 0.0, 1.0, 0.0, 0.0];
    const RED: [f64; 8] = [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0];

    fn red(page: &[f64]) -> Vec<f64> {
        [page, &RED, &PLACES, &LEFT].concat()
    }

    #[test]
    fn a_step_changes_only_its_own_pixels() {
        let mut pixels = [9; 8];
        assert!(draw(&red(&PAGE), &[], &[], &mut pixels));
        assert_eq!(pixels, [0, 0, 255, 255, 9, 9, 9, 9]);
        assert!(draw(&red(&PAGE), &[], &[0.0, 1.0], &mut pixels));
        assert_eq!(pixels, [0, 0, 255, 255, 9, 9, 9, 9]);
        let one_image = [&PAGE[..9], &[1.0, 1.0, 1.0, 4.0, 4.0]].concat();
        assert!(draw(&red(&one_image), &[1, 2, 3, 4], &[], &mut pixels));
    }

    #[test]
    fn a_head_that_does_not_fit_is_refused() {
        let mut pixels = [9; 8];
        for (place, number) in [
            (0, 0.0),
            (0, 3.0),
            (0, -1.0),
            (1, 2.0),
            (1, f64::NAN),
            (2, 4.0),
            (2, 7.5),
            (2, 1e18),
            (4, -1.0),
            (9, 1.0),
            (9, 1e14),
        ] {
            let mut page = PAGE;
            page[place] = number;
            assert!(
                !draw(&red(&page), &[], &[], &mut pixels),
                "{place} {number}"
            );
        }
        assert!(!draw(&red(&PAGE), &[], &[1.0], &mut pixels));
        assert!(!draw(&red(&PAGE)[..30], &[], &[], &mut pixels));
        assert!(!draw(&PAGE[..9], &[], &[], &mut pixels));
        for image in [
            [1.0, 1.0, 4.0, 5.0],
            [2.0, 1.0, 4.0, 4.0],
            [1.0, 2.0, 4.0, 4.0],
        ] {
            let page = [&PAGE[..9], &[1.0], &image[..]].concat();
            assert!(!draw(&red(&page), &[1; 4], &[], &mut pixels), "{image:?}");
        }
        assert_eq!(pixels, [9; 8]);
    }

    #[test]
    fn coverage_is_cut_by_the_mask() {
        let program = |crisp| [&[2.0, 1.0, 0.0, crisp], &PLACES[..], &LEFT].concat();
        let mut values = [0.0; 2];
        assert!(coverage(&program(0.0), &[], &mut values));
        assert_eq!(values, [1.0, 0.0]);
        assert!(coverage(&program(1.0), &[0.25, 1.0], &mut values));
        assert_eq!(values, [0.25, 0.0]);
        assert!(!coverage(&program(0.0), &[1.0], &mut values));
        assert!(!coverage(&program(0.0), &[], &mut [0.0; 3]));
        assert!(!coverage(&program(0.0)[..20], &[], &mut values));
        assert!(!coverage(&[], &[], &mut values));
    }

    #[test]
    fn a_path_without_points_has_no_bounds() {
        let mut found = [0.0; 4];
        let line = [0.0, 2.0, 0.0, 1.0, 2.0, 1.0, 4.0, 8.0];
        assert!(bounds(&line, &mut found));
        assert_eq!(found, [1.0, 2.0, 3.0, 6.0]);
        assert!(!bounds(&line, &mut [0.0; 3]));
        assert!(!bounds(&[0.0, 0.0], &mut found));
        assert!(!bounds(&line[..7], &mut found));
        assert_eq!(found, [1.0, 2.0, 3.0, 6.0]);
    }
}

#[repr(C)]
pub struct LoomPixelBlur {
    radius: f32,
    radius_y: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    width: f64,
    height: f64,
    scale: f64,
    has_rect: bool,
    extends_edges: bool,
    linear_light: bool,
}

impl LoomPixelBlur {
    pub(crate) fn apply(self, pixels: &mut [f32], width: usize, height: usize) -> bool {
        let look = loom_pixels::Blur {
            radius: self.radius,
            radius_y: self.radius_y,
            within: self
                .has_rect
                .then_some([self.left, self.top, self.right, self.bottom]),
            extends_edges: self.extends_edges,
            linear_light: self.linear_light,
            size: [self.width, self.height],
            scale: self.scale,
        };
        loom_pixels::blur(pixels, width, height, &look)
    }
}
