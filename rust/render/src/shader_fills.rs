use std::array::from_fn;

pub type Color = [f32; 4];
pub type Arguments = [Color; 8];

pub const SHARP_SIDE: u32 = 128;
pub const COARSE_SIDE: u32 = 16;

const INDIGO: Color = [0.36, 0.32, 0.96, 1.];
const MAGENTA: Color = [0.85, 0.3, 0.75, 1.];
const SKY: Color = [0.2, 0.7, 0.95, 1.];
const MESH_PATH: [[f32; 2]; 8] = [
    [0.8, 0.1],
    [0.6, 0.2],
    [0.35, 0.25],
    [0.25, 0.6],
    [0.2, 0.9],
    [0.4, 0.8],
    [0.65, 0.75],
    [0.75, 0.4],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum BuiltinFill {
    Gradient = 0,
    Aurora = 1,
    MeshGradient = 2,
}

impl BuiltinFill {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "gradient" => Some(Self::Gradient),
            "aurora" => Some(Self::Aurora),
            "meshGradient" => Some(Self::MeshGradient),
            _ => None,
        }
    }

    pub fn from_kind(kind: u32) -> Option<Self> {
        match kind {
            0 => Some(Self::Gradient),
            1 => Some(Self::Aurora),
            2 => Some(Self::MeshGradient),
            _ => None,
        }
    }

    pub fn raster(self, side: u32, opacity: f32, arguments: &Arguments, time: f32) -> Vec<u8> {
        match self {
            Self::Gradient => raster_gradient(side, opacity, arguments),
            Self::Aurora => raster_aurora(side, opacity, arguments, time),
            Self::MeshGradient => raster_mesh(side, opacity, arguments, time),
        }
    }
}

pub fn number(value: f32, fallback: f32) -> f32 {
    if value != 0. { value } else { fallback }
}

pub fn positive(value: f32, fallback: f32) -> f32 {
    if value > 0. { value } else { fallback }
}

pub fn premultiplied([r, g, b, a]: Color, fallback: Color) -> Color {
    if a > 0. { [r * a, g * a, b * a, a] } else { fallback }
}

pub fn mix<const N: usize>(from: [f32; N], to: [f32; N], amount: f32) -> [f32; N] {
    from_fn(|i| from[i] + (to[i] - from[i]) * amount)
}

#[inline(always)]
pub fn round_channel(value: f32) -> u8 {
    (value + 0.5_f32.next_down()) as u8
}

fn scratch<'a, T: Copy + Default>(
    n: usize,
    stack: &'a mut [T; SHARP_SIDE as usize],
    heap: &'a mut Vec<T>,
) -> &'a mut [T] {
    if n <= SHARP_SIDE as usize {
        &mut stack[..n]
    } else {
        heap.resize(n, T::default());
        heap.as_mut_slice()
    }
}

fn adjusted(color: [f32; 3], brightness: f32, saturation: f32) -> [f32; 3] {
    let high = color[0].max(color[1]).max(color[2]);
    let spread = high - color[0].min(color[1]).min(color[2]);
    let value = (high * brightness).clamp(0., 1.);
    if spread <= 0. {
        return [value; 3];
    }
    let gain = (spread / high * saturation).clamp(0., 1.) * high / spread;
    color.map(|channel| value * (1. - gain * (1. - channel / high)))
}

#[inline(never)]
pub fn raster_gradient(side: u32, opacity: f32, arguments: &Arguments) -> Vec<u8> {
    if side == 0 {
        return Vec::new();
    }
    let (from, to) = (
        premultiplied(arguments[0], INDIGO),
        premultiplied(arguments[1], MAGENTA),
    );
    let (across, up) = (number(arguments[2][0], 90.) * 0.0174533).sin_cos();
    let delta: Color = from_fn(|i| to[i] - from[i]);
    let at = |i: u32| (i as f32 + 0.5) / side as f32;
    let n = side as usize;
    let (mut stack, mut heap) = ([0f32; SHARP_SIDE as usize], Vec::new());
    let x_terms = scratch(n, &mut stack, &mut heap);
    for (x, slot) in x_terms.iter_mut().enumerate() {
        *slot = (at(x as u32) - 0.5) * across;
    }
    let mut pixels = vec![0u8; n * n * 4];
    let rows = pixels.as_chunks_mut::<4>().0.chunks_exact_mut(n);
    for (y, row) in rows.enumerate() {
        let y_term = (at(y as u32) - 0.5) * up;
        for (pixel, &x_term) in row.iter_mut().zip(x_terms.iter()) {
            let amount = (x_term - y_term + 0.5).clamp(0., 1.);
            let [r, g, b, a] = [
                from[0] + delta[0] * amount,
                from[1] + delta[1] * amount,
                from[2] + delta[2] * amount,
                from[3] + delta[3] * amount,
            ];
            *pixel = [b, g, r, a].map(|channel| round_channel(channel * opacity * 255.));
        }
    }
    pixels
}

#[inline(never)]
pub fn raster_aurora(side: u32, opacity: f32, arguments: &Arguments, time: f32) -> Vec<u8> {
    if side == 0 {
        return Vec::new();
    }
    let first = premultiplied(arguments[0], INDIGO);
    let second = premultiplied(arguments[1], MAGENTA);
    let third = premultiplied(arguments[2], SKY);
    let time = time * number(arguments[3][0], 0.4);
    let at = |i: u32| (i as f32 + 0.5) / side as f32;
    let n = side as usize;
    let (mut stack, mut heap) = ([[0.; 2]; SHARP_SIDE as usize], Vec::new());
    let phases = scratch(n, &mut stack, &mut heap);
    for (x, phase) in phases.iter_mut().enumerate() {
        let x = at(x as u32);
        *phase = [x * 3.1 + time * 1.3, (x * 1.9 - time * 1.1).sin()];
    }
    let mut pixels = vec![0u8; n * n * 4];
    let rows = pixels.as_chunks_mut::<4>().0.chunks_exact_mut(n);
    for (y, row) in rows.enumerate() {
        let y = at(y as u32);
        let row_sin = (y * 2.3 + time).sin();
        let row_phase = y * 3.7 - time * 0.9;
        for (pixel, &[column_phase, column_sin]) in row.iter_mut().zip(phases.iter()) {
            let across = 0.5 + 0.5 * (column_phase + row_sin).sin();
            let down = 0.5 + 0.5 * (row_phase + column_sin).sin();
            let [r, g, b, a] = mix(mix(first, second, across), third, down * 0.6);
            *pixel = [b, g, r, a].map(|channel| round_channel(channel * opacity * 255.));
        }
    }
    pixels
}

#[inline(always)]
fn mesh_pixel<const ADJUSTED: bool>(
    dx: f32,
    dy: f32,
    sin: f32,
    cos: f32,
    points: &[([f32; 2], Color); 4],
    brightness: f32,
    saturation: f32,
    white: f32,
    opacity: f32,
    alpha: u8,
) -> [u8; 4] {
    let x = (0.5 + dx * cos - dy * sin).clamp(0., 1.);
    let y = (0.5 + dx * sin + dy * cos).clamp(0., 1.);
    let mut color = [0f32; 3];
    let mut total = 0f32;
    for &([px, py], [r, g, b, _]) in points {
        let dd = (0.92 - ((x - px) * (x - px) + (y - py) * (y - py)).sqrt()).max(0.);
        let weight = dd * dd * dd;
        total += weight;
        color[0] += weight * r;
        color[1] += weight * g;
        color[2] += weight * b;
    }
    let denom = total.max(0.00001);
    let mut color = [color[0] / denom, color[1] / denom, color[2] / denom];
    if ADJUSTED {
        color = adjusted(color, brightness, saturation);
    }
    let [r, g, b] = color.map(|channel| (channel + white).min(1.));
    [
        round_channel(b * opacity * 255.),
        round_channel(g * opacity * 255.),
        round_channel(r * opacity * 255.),
        alpha,
    ]
}

#[inline(never)]
fn raster_mesh_mode<const ADJUSTED: bool>(
    side: u32,
    opacity: f32,
    arguments: &Arguments,
    time: f32,
) -> Vec<u8> {
    if side == 0 {
        return Vec::new();
    }
    let [left, top, width, height] = arguments[6];
    let [left, top, width, height] = if width > 0. && height > 0. {
        [left, top, width, height]
    } else {
        [0., 0., 1., 1.]
    };
    let phase = (time + arguments[4][0]).rem_euclid(8.);
    let step = phase.floor();
    let points: [_; 4] = from_fn(|i| {
        let from = 2 * i + step as usize;
        (
            mix(MESH_PATH[from % 8], MESH_PATH[(from + 1) % 8], phase - step),
            arguments[i],
        )
    });
    let [brightness, saturation, white, _] = arguments[5];
    let (brightness, saturation) = (positive(brightness, 1.), positive(saturation, 1.));
    let at = |i: u32| (i as f32 + 0.5) / side as f32;
    let n = side as usize;
    let (mut stack, mut heap) = ([[0f32; 4]; SHARP_SIDE as usize], Vec::new());
    let axes = scratch(n, &mut stack, &mut heap);
    for (i, slot) in axes.iter_mut().enumerate() {
        let p = at(i as u32);
        let dx = (p - left) / width - 0.5;
        let dy = 0.5 - (p - top) / height;
        *slot = [dx, dx * dx, dy, dy * dy];
    }
    let alpha = round_channel(1. * opacity * 255.);
    let mut pixels = vec![0u8; n * n * 4];
    let rows = pixels.as_chunks_mut::<4>().0.chunks_exact_mut(n);
    let half = n / 2;
    let sym_x = n.is_multiple_of(2)
        && (0..half).all(|i| axes[i][1].to_bits() == axes[n - 1 - i][1].to_bits());
    let sym_y = n.is_multiple_of(2)
        && (0..half).all(|i| axes[i][3].to_bits() == axes[n - 1 - i][3].to_bits());
    let sym_xy =
        sym_x && sym_y && (0..half).all(|i| axes[i][1].to_bits() == axes[i][3].to_bits());
    if sym_xy {
        let mut trig = vec![(0f32, 0f32); half * (half + 1) / 2];
        let mut idx = 0;
        for (y, &[_, _, _, dy2]) in axes[..half].iter().enumerate() {
            for &[_, dx2, ..] in &axes[..=y] {
                trig[idx] = (0.784 * (dx2 + dy2)).sin_cos();
                idx += 1;
            }
        }
        for (y, row) in rows.enumerate() {
            let dy = axes[y][2];
            let my = if y < half { y } else { n - 1 - y };
            let row_base = my * (my + 1) / 2;
            for (x, pixel) in row.iter_mut().enumerate() {
                let mx = if x < half { x } else { n - 1 - x };
                let (sin, cos) = if mx <= my {
                    trig[row_base + mx]
                } else {
                    trig[mx * (mx + 1) / 2 + my]
                };
                *pixel = mesh_pixel::<ADJUSTED>(
                    axes[x][0], dy, sin, cos, &points, brightness, saturation, white, opacity,
                    alpha,
                );
            }
        }
    } else if sym_x && sym_y {
        let mut trig = vec![(0f32, 0f32); half * half];
        for y in 0..half {
            let dy2 = axes[y][3];
            let base = y * half;
            for x in 0..half {
                trig[base + x] = (0.784 * (axes[x][1] + dy2)).sin_cos();
            }
        }
        for (y, row) in rows.enumerate() {
            let dy = axes[y][2];
            let my = if y < half { y } else { n - 1 - y };
            let trig_row = &trig[my * half..my * half + half];
            for (x, pixel) in row.iter_mut().enumerate() {
                let mx = if x < half { x } else { n - 1 - x };
                let (sin, cos) = trig_row[mx];
                *pixel = mesh_pixel::<ADJUSTED>(
                    axes[x][0], dy, sin, cos, &points, brightness, saturation, white, opacity,
                    alpha,
                );
            }
        }
    } else {
        for (y, row) in rows.enumerate() {
            let [_, _, dy, dy2] = axes[y];
            for (x, pixel) in row.iter_mut().enumerate() {
                let (sin, cos) = (0.784 * (axes[x][1] + dy2)).sin_cos();
                *pixel = mesh_pixel::<ADJUSTED>(
                    axes[x][0], dy, sin, cos, &points, brightness, saturation, white, opacity,
                    alpha,
                );
            }
        }
    }
    pixels
}

pub fn raster_mesh(side: u32, opacity: f32, arguments: &Arguments, time: f32) -> Vec<u8> {
    let [brightness, saturation, ..] = arguments[5];
    if positive(brightness, 1.) == 1. && positive(saturation, 1.) == 1. {
        raster_mesh_mode::<false>(side, opacity, arguments, time)
    } else {
        raster_mesh_mode::<true>(side, opacity, arguments, time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: Color = [0.; 4];
    const TEXELS: [(usize, usize); 4] = [(0, 0), (100, 20), (40, 90), (127, 127)];

    fn gradient(arguments: &Arguments) -> impl Fn(f32, f32) -> Color {
        let (from, to) = (
            premultiplied(arguments[0], INDIGO),
            premultiplied(arguments[1], MAGENTA),
        );
        let (across, up) = (number(arguments[2][0], 90.) * 0.0174533).sin_cos();
        move |x, y| mix(from, to, ((x - 0.5) * across - (y - 0.5) * up + 0.5).clamp(0., 1.))
    }

    fn aurora(arguments: &Arguments, time: f32) -> impl Fn(f32, f32) -> Color {
        let first = premultiplied(arguments[0], INDIGO);
        let second = premultiplied(arguments[1], MAGENTA);
        let third = premultiplied(arguments[2], SKY);
        let time = time * number(arguments[3][0], 0.4);
        move |x, y| {
            let across = 0.5 + 0.5 * (x * 3.1 + time * 1.3 + (y * 2.3 + time).sin()).sin();
            let down = 0.5 + 0.5 * (y * 3.7 - time * 0.9 + (x * 1.9 - time * 1.1).sin()).sin();
            mix(mix(first, second, across), third, down * 0.6)
        }
    }

    fn mesh(arguments: &Arguments, time: f32) -> impl Fn(f32, f32) -> Color {
        let [left, top, width, height] = arguments[6];
        let [left, top, width, height] = if width > 0. && height > 0. {
            [left, top, width, height]
        } else {
            [0., 0., 1., 1.]
        };
        let phase = (time + arguments[4][0]).rem_euclid(8.);
        let step = phase.floor();
        let points: [_; 4] = from_fn(|i| {
            let from = 2 * i + step as usize;
            (
                mix(MESH_PATH[from % 8], MESH_PATH[(from + 1) % 8], phase - step),
                arguments[i],
            )
        });
        let [brightness, saturation, white, _] = arguments[5];
        let (brightness, saturation) = (positive(brightness, 1.), positive(saturation, 1.));
        move |x, y| {
            let (dx, dy) = ((x - left) / width - 0.5, 0.5 - (y - top) / height);
            let (sin, cos) = (0.784 * (dx * dx + dy * dy)).sin_cos();
            let (x, y) = (
                (0.5 + dx * cos - dy * sin).clamp(0., 1.),
                (0.5 + dx * sin + dy * cos).clamp(0., 1.),
            );
            let (mut color, mut total) = ([0.; 3], 0.);
            for ([px, py], [r, g, b, _]) in points {
                let near = (0.92 - ((x - px) * (x - px) + (y - py) * (y - py)).sqrt()).max(0.);
                let weight = near * near * near;
                total += weight;
                color = [
                    color[0] + weight * r,
                    color[1] + weight * g,
                    color[2] + weight * b,
                ];
            }
            let color = color.map(|channel| channel / total.max(0.00001));
            let color = if brightness == 1. && saturation == 1. {
                color
            } else {
                adjusted(color, brightness, saturation)
            };
            let [r, g, b] = color.map(|channel| (channel + white).min(1.));
            [r, g, b, 1.]
        }
    }

    fn color(rgba: u32) -> Color {
        rgba.to_be_bytes().map(|channel| f32::from(channel) / 255.)
    }

    fn check(pixels: &[u8], expected: [[u8; 4]; 4]) {
        for ((x, y), [r, g, b, a]) in TEXELS.into_iter().zip(expected) {
            let at = (y * SHARP_SIDE as usize + x) * 4;
            let drawn = &pixels[at..at + 4];
            assert!(
                drawn
                    .iter()
                    .zip([b, g, r, a])
                    .all(|(drawn, wanted)| drawn.abs_diff(wanted) <= 1),
                "{drawn:?} at {x}, {y}"
            );
        }
    }

    fn call() -> Arguments {
        let [a, b, c, d] = [0x568fd6ff, 0x626ed5ff, 0xa667d5ff, 0x7664daff].map(color);
        [a, b, c, d, CLEAR, [1., 1., 0., 0.], [-0.1, -0.1, 1.2, 1.2], CLEAR]
    }

    #[test]
    fn fills_match_the_metal_functions() {
        let mut arguments = [CLEAR; 8];
        arguments[..3].copy_from_slice(&[color(0xff0000ff), color(0x0000ff80), [45., 0., 0., 0.]]);
        let gradient = BuiltinFill::Gradient.raster(SHARP_SIDE, 1., &arguments, 0.);
        check(
            &gradient,
            [[128, 0, 64, 192], [15, 0, 121, 135], [198, 0, 29, 227], [127, 0, 64, 191]],
        );
        arguments[..4].copy_from_slice(&[
            color(0x2481ccff),
            color(0xff2d55ff),
            color(0x34c75980),
            [0.5, 0., 0., 0.],
        ]);
        let aurora = BuiltinFill::Aurora.raster(SHARP_SIDE, 1., &arguments, 3.);
        check(
            &aurora,
            [[154, 81, 126, 244], [55, 120, 183, 247], [108, 88, 96, 202], [34, 115, 129, 196]],
        );
        let mesh = BuiltinFill::MeshGradient.raster(SHARP_SIDE, 1., &call(), 2.75);
        check(
            &mesh,
            [[93, 125, 213, 255], [128, 111, 213, 255], [110, 122, 215, 255], [139, 102, 216, 255]],
        );
        let mut arguments = call();
        arguments[4..7].copy_from_slice(&[[-3.5, 0., 0., 0.], [0.9, 1.1, 0.2, 0.], CLEAR]);
        let adjusted = BuiltinFill::MeshGradient.raster(SHARP_SIDE, 1., &arguments, 2.);
        check(
            &adjusted,
            [[162, 132, 246, 255], [132, 157, 245, 255], [171, 140, 243, 255], [127, 150, 243, 255]],
        );
    }

    #[test]
    fn shader_rasters_match_per_pixel_sampling() {
        fn reference(side: u32, opacity: f32, color: impl Fn(f32, f32) -> Color) -> Vec<u8> {
            let at = |i: u32| (i as f32 + 0.5) / side as f32;
            let mut pixels = Vec::with_capacity((side * side * 4) as usize);
            for y in 0..side {
                for x in 0..side {
                    let [r, g, b, a] = color(at(x), at(y));
                    pixels.extend(
                        [b, g, r, a].map(|channel| (channel * opacity * 255.).round() as u8),
                    );
                }
            }
            pixels
        }
        let mut rng = 43u32;
        for side in [0, 1, 7, COARSE_SIDE, 31, SHARP_SIDE, 129] {
            for opacity in [0u8, 1, 17, 128, 254, 255] {
                for time in [-1e6, -3.3, 0., 0.1, 2.75, 37., 1e6, f32::INFINITY, f32::NAN] {
                    for mode in 0..4 {
                        let mut arguments = [CLEAR; 8];
                        for row in arguments.iter_mut().take(4) {
                            for value in row {
                                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                                *value = match mode {
                                    0 => 0.,
                                    1 => rng as f32 / u32::MAX as f32,
                                    2 => rng as i32 as f32 / 1e9,
                                    _ => f32::from_bits(rng),
                                };
                            }
                        }
                        let alpha = f32::from(opacity) / 255.;
                        let expected = [
                            reference(side, alpha, gradient(&arguments)),
                            reference(side, alpha, aurora(&arguments, time)),
                            reference(side, alpha, mesh(&arguments, time)),
                        ];
                        for (kind, expected) in expected.into_iter().enumerate() {
                            let fill = BuiltinFill::from_kind(kind as u32).unwrap();
                            assert_eq!(fill.raster(side, alpha, &arguments, time), expected);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_scaled_grid_stays_within_two_levels() {
        let arguments = call();
        let color = mesh(&arguments, 5.3);
        let pixels = raster_mesh(SHARP_SIDE, 1., &arguments, 5.3);
        let last = SHARP_SIDE as usize - 1;
        for step in 0..90_000 {
            let (x, y) = (
                ((step % 300) as f32 + 0.5) / 300.,
                ((step / 300) as f32 + 0.5) / 300.,
            );
            let [u, v] = [x, y].map(|at| (at * SHARP_SIDE as f32 - 0.5).clamp(0., last as f32));
            let (left, top) = (u as usize, v as usize);
            let (right, bottom) = ((left + 1).min(last), (top + 1).min(last));
            let texel = |x: usize, y: usize| -> [f32; 3] {
                from_fn(|i| f32::from(pixels[(y * (last + 1) + x) * 4 + 2 - i]))
            };
            let above = mix(texel(left, top), texel(right, top), u.fract());
            let below = mix(texel(left, bottom), texel(right, bottom), u.fract());
            for (shown, wanted) in mix(above, below, v.fract()).into_iter().zip(color(x, y)) {
                assert!(
                    (shown - wanted * 255.).abs() <= 2.,
                    "{shown} instead of {} at {x}, {y}",
                    wanted * 255.
                );
            }
        }
    }

    #[test]
    fn hostile_arguments_are_drawn() {
        for value in [-1e6, -1., 1e-38, 1e6] {
            for kind in 0..3 {
                let fill = BuiltinFill::from_kind(kind).unwrap();
                assert_eq!(fill.raster(COARSE_SIDE, 1., &[[value; 4]; 8], value).len(), 1024);
            }
        }
        assert!(BuiltinFill::from_kind(3).is_none());
    }
}
