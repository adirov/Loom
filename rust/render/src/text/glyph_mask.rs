#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crop {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
    pub bytes: usize,
}

pub fn pack(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    stride: usize,
    colored: bool,
) -> Option<Crop> {
    if !matches!(stride, 1 | 4) || colored && stride != 4 || width == 0 || height == 0 {
        return None;
    }
    let row = width.checked_mul(stride)?;
    let body = pixels.get_mut(..row.checked_mul(height)?)?;
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (y, line) in body.chunks_exact(row).enumerate() {
        let mut alphas = line[stride - 1..].iter().step_by(stride);
        if let Some(first) = alphas.position(|&a| a != 0) {
            left = left.min(first.saturating_sub(1));
            let end = alphas
                .rposition(|&a| a != 0)
                .map_or(first + 1, |last| first + 2 + last);
            right = right.max((end + 1).min(width));
            top = top.min(y.saturating_sub(1));
            bottom = (y + 2).min(height);
        }
    }
    if bottom == 0 {
        return None;
    }
    let across = right - left;
    let mut written = 0;
    for y in top..bottom {
        let first = y * row + left * stride;
        if colored || stride == 1 {
            let count = across * stride;
            body.copy_within(first..first + count, written);
            written += count;
        } else {
            for i in (first + 3..first + 4 * across).step_by(4) {
                body[written] = body[i];
                written += 1;
            }
        }
    }
    Some(Crop {
        left,
        top,
        width: across,
        height: bottom - top,
        bytes: written,
    })
}

pub fn touches(a: &[u8], size: [usize; 2], b: &[u8], other: [usize; 2], delta: [isize; 2]) -> bool {
    fn axis(first: usize, second: usize, offset: isize) -> Option<(usize, usize, usize)> {
        let start = 1 + offset.max(0) as usize;
        let from = 1 + offset.min(0).unsigned_abs();
        let count = first
            .checked_sub(start)?
            .min(second.checked_sub(from)?)
            .checked_sub(1)?;
        (count > 0).then_some((start, from, count))
    }
    let Some((x, u, wide)) = axis(size[0], other[0], delta[0]) else {
        return false;
    };
    let Some((y, v, tall)) = axis(size[1], other[1], delta[1]) else {
        return false;
    };
    if size[0].saturating_mul(size[1]) > a.len() || other[0].saturating_mul(other[1]) > b.len() {
        return false;
    }
    (0..tall).any(|i| {
        let p = (y + i) * size[0] + x;
        let q = (v + i) * other[0] + u;
        (0..wide).any(|j| a[p + j] != 0 && b[q + j] != 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_keeps_one_pixel_around_each_side_and_all_color_channels() {
        let mut rgba = vec![0; 7 * 5 * 4];
        rgba[17 * 4..18 * 4].copy_from_slice(&[12, 13, 14, 45]);
        rgba[19 * 4 + 3] = 33;
        let mut alpha = rgba.clone();
        let area = pack(&mut rgba, 7, 5, 4, true).unwrap();
        assert_eq!(
            area,
            Crop {
                left: 2,
                top: 1,
                width: 5,
                height: 3,
                bytes: 60
            }
        );
        assert_eq!(&rgba[24..28], &[12, 13, 14, 45]);
        assert_eq!(
            pack(&mut alpha, 7, 5, 4, false),
            Some(Crop { bytes: 15, ..area })
        );
        assert_eq!(alpha[6], 45);
        assert_eq!(alpha[8], 33);
        assert_eq!(pack(&mut alpha[..15], 5, 3, 1, false).unwrap().bytes, 15);
    }

    #[test]
    fn a_clipped_edge_and_degenerate_masks_are_bounded() {
        assert_eq!(pack(&mut [1], 1, 1, 1, false).unwrap().width, 1);
        assert_eq!(pack(&mut [0; 8], 2, 1, 4, false), None);
        assert_eq!(pack(&mut [0; 7], 2, 1, 4, true), None);
        assert_eq!(pack(&mut [0; 8], usize::MAX, 2, 4, true), None);
        assert_eq!(pack(&mut [1], 1, 1, 1, true), None);
    }

    #[test]
    fn only_the_interiors_of_two_letter_masks_can_meet() {
        let mut a = [0; 25];
        a[8] = 1;
        let mut b = [0; 9];
        b[4] = 2;
        assert!(touches(&a, [5, 5], &b, [3, 3], [2, 0]));
        assert!(touches(&b, [3, 3], &a, [5, 5], [-2, 0]));
        assert!(!touches(&a, [5, 5], &b, [3, 3], [1, 0]));
        assert!(!touches(&a, [5, 5], &b, [3, 3], [isize::MIN, isize::MAX]));
        assert!(!touches(&a, [5, 5], &b[..2], [3, 3], [2, 0]));
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Position {
    pub x: isize,
    pub y: isize,
    pub fraction: f64,
    pub rise: f64,
    pub key: u32,
}

pub fn position(
    glyph: u16,
    x: f64,
    y: f64,
    height: f64,
    steps: u32,
    color_offset: f64,
) -> Position {
    if color_offset.is_finite() {
        let up = ((height - y) * 64.).round() / 64.;
        let row = up.floor();
        return Position {
            x: (x + color_offset + 0.5).floor() as isize,
            y: (height - row) as isize,
            key: u32::from(glyph) | (((up - row) * 64.) as u32) << 16,
            rise: up - row,
            fraction: 0.,
        };
    }
    let bias = 1. / 1024.;
    let count = steps.clamp(1, 5);
    let step = ((x + bias) * f64::from(count)).floor() as isize;
    let phase = step.rem_euclid(count as isize) as u32;
    Position {
        x: step.div_euclid(count as isize),
        y: (height - (height - y + bias).floor()) as isize,
        key: (u32::from(glyph) << 3) | phase,
        fraction: (f64::from(phase) + 0.5) / f64::from(count),
        rise: 0.,
    }
}

#[test]
fn phases_wrap_left_of_zero_and_color_glyphs_keep_their_vertical_phase() {
    let p = position(41, -0.3, 6.25, 30., 4, f64::NAN);
    assert_eq!((p.x, p.y, p.key, p.fraction), (-1, 7, 41 * 8 + 2, 0.625));
    let color = position(42, 1.7, 6.25, 30., 4, -3.);
    assert_eq!(
        (color.x, color.y, color.key, color.rise),
        (-1, 7, 42 + (48 << 16), 0.75)
    );
}
