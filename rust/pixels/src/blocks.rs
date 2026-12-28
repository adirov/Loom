use crate::grid::{COARSE, Color, FINE, Level};

pub(crate) const LANES: usize = 16;
pub(crate) const HALVES: [f64; LANES] =
    [0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5, 9.5, 10.5, 11.5, 12.5, 13.5, 14.5, 15.5];

pub(crate) type Colors = [f32; LANES * 4];
pub(crate) type Levels = [Level; LANES];

#[inline(always)]
pub(crate) fn each(of: impl Fn(usize) -> f32) -> Colors {
    let mut colors = [0.0; LANES * 4];
    for (index, color) in colors.iter_mut().enumerate() {
        *color = of(index);
    }
    colors
}

#[inline(always)]
pub(crate) fn spread(parts: &[f32; LANES]) -> Colors {
    let mut colors = [0.0; LANES * 4];
    for (color, &part) in colors.as_chunks_mut::<4>().0.iter_mut().zip(parts) {
        *color = [part; 4];
    }
    colors
}

#[inline(always)]
pub(crate) fn alphas(colors: &Colors) -> Colors {
    let mut alphas = [0.0; LANES * 4];
    for (alpha, color) in alphas.as_chunks_mut::<4>().0.iter_mut().zip(colors.as_chunks::<4>().0) {
        *alpha = [color[3]; 4];
    }
    alphas
}

pub(crate) fn same(color: Color) -> Colors {
    each(|index| color[index % 4])
}

#[inline(always)]
pub(crate) fn colors(levels: &Levels) -> Colors {
    let levels = levels.as_flattened();
    each(|index| {
        let level = f32::from(levels[index]);
        level * COARSE + level * FINE
    })
}

#[inline(always)]
pub(crate) fn rounded(colors: &Colors) -> Levels {
    const WHOLE: f32 = 12_582_912.0;
    let mut levels = [[0; 4]; LANES];
    for (level, color) in levels.as_flattened_mut().iter_mut().zip(colors) {
        let value = color * 255.0;
        let below = if value < 255.0 { value } else { 255.0 };
        let inside = if below >= 0.0 { below } else { 0.0 };
        *level = if cfg!(target_arch = "aarch64") {
            inside.round() as i32 as u8
        } else {
            let near = inside + WHOLE;
            near.to_bits().wrapping_add(u32::from(inside - (near - WHOLE) >= 0.5)) as u8
        };
    }
    levels
}

#[inline(always)]
pub(crate) fn over(source: &Colors, under: &Colors) -> Colors {
    let alphas = alphas(source);
    each(|index| source[index] + under[index] * (1.0 - alphas[index]))
}

pub(crate) fn put_over(out: &mut [Level], sources: &[Level], filled: u8) {
    let count = if cfg!(target_arch = "aarch64") { 0 } else { out.len() / 4 * 4 };
    let ((blocks, out), (levels, sources)) = (out.split_at_mut(count), sources.split_at(count));
    for (out, levels) in blocks.as_chunks_mut::<4>().0.iter_mut().zip(levels.as_chunks::<4>().0) {
        let rests = levels.map(|level| [255 - u16::from(level[3]); 4]);
        let pairs = levels.as_flattened().iter().zip(rests.as_flattened());
        out.as_flattened_mut().iter_mut().zip(pairs).for_each(|(out, (&level, &rest))| *out = put(level, *out, rest));
        out.iter_mut().for_each(|out| out[3] |= filled);
    }
    for (out, source) in out.iter_mut().zip(sources) {
        let rest = 255 - u16::from(source[3]);
        out.iter_mut().zip(source).for_each(|(out, &level)| *out = put(level, *out, rest));
        out[3] |= filled;
    }
}

#[inline(always)]
fn put(level: u8, under: u8, rest: u16) -> u8 {
    let product = u16::from(under) * rest + 128;
    level.saturating_add(((product + (product >> 8)) >> 8) as u8)
}

#[inline(always)]
pub(crate) fn in_blocks(out: &mut [Level], mut work: impl FnMut(usize, &mut Levels)) {
    let (blocks, rest) = out.as_chunks_mut::<LANES>();
    let whole = blocks.len() * LANES;
    for (index, block) in blocks.iter_mut().enumerate() {
        work(index * LANES, block);
    }
    if !rest.is_empty() {
        let mut block = [[0; 4]; LANES];
        block[..rest.len()].copy_from_slice(rest);
        work(whole, &mut block);
        rest.copy_from_slice(&block[..rest.len()]);
    }
}

#[inline(always)]
pub(crate) fn padded<T: Copy + Default>(items: &[T]) -> [T; LANES] {
    items.first_chunk().copied().unwrap_or_else(|| {
        let mut block = [T::default(); LANES];
        block[..items.len()].copy_from_slice(items);
        block
    })
}

#[cfg(test)]
mod tests {
    use super::{LANES, colors, over, put_over, rounded};

    #[test]
    fn levels_over_levels_are_equal_to_colors_over_colors() {
        let every: Vec<u8> = (0..=255).collect();
        for alpha in 0..=255 {
            for level in 0..=255 {
                for unders in every.as_chunks::<LANES>().0 {
                    let (source, under) = ([[level, level, level, alpha]; LANES], unders.map(|under| [under; 4]));
                    let mut out = under;
                    put_over(&mut out, &source, 0);
                    assert_eq!(out, rounded(&over(&colors(&source), &colors(&under))));
                }
            }
        }
    }
}
