use std::array::from_fn;

const FINEST: f32 = 32.;
const TAILS: f32 = 3.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silhouette {
    pub radius: f32,
    pub blur: f32,
    pub gain: f32,
    pub bias: f32,
    pub tint: [f32; 4],
    pub invert: bool,
}

pub fn finest(radius: f32, sigma: f32) -> f32 {
    FINEST / radius.abs().max(sigma).max(f32::MIN_POSITIVE)
}

fn spread(pixels: &[[u8; 4]], columns: usize, radius: f32, shrink: bool) -> Vec<Vec<u8>> {
    let rows = pixels.len() / columns;
    let margin = radius.ceil() as usize;
    let width = columns + 2 * margin;
    let mut levels = vec![Vec::new(); (2 * margin + 1).ilog2() as usize + 1];
    let mut planes = Vec::new();
    for reach in radius as usize..=margin {
        let mut plane = vec![if shrink { 255 } else { 0 }; pixels.len()];
        let border = if shrink { reach } else { 0 };
        if columns > 2 * border && rows > 2 * border {
            if shrink {
                for row in plane
                    .chunks_exact_mut(columns)
                    .skip(border)
                    .take(rows - 2 * border)
                {
                    row[border..columns - border].fill(0);
                }
            }
            for down in 0..=reach {
                let half = (reach * (reach + 1) - down * down).isqrt();
                levels[(2 * half + 1).ilog2() as usize].push((planes.len(), border, down, half));
            }
        }
        planes.push(plane);
    }
    if levels.iter().all(Vec::is_empty) {
        return planes;
    }
    let mut row = vec![0; width];
    let mut next = vec![0; width];
    for (y, line) in pixels.chunks_exact(columns).enumerate() {
        row[..margin].fill(0);
        row[margin + columns..].fill(0);
        let middle = &mut row[margin..margin + columns];
        for (v, pixel) in middle.iter_mut().zip(line) {
            *v = if shrink { 255 - pixel[3] } else { pixel[3] };
        }
        if middle.iter().all(|&v| v == 0) {
            continue;
        }
        for (level, offsets) in levels.iter().enumerate() {
            let span = 1 << level;
            if level > 0 {
                for ((v, a), b) in next.iter_mut().zip(&row).zip(&row[span / 2..]) {
                    *v = (*a).max(*b);
                }
                std::mem::swap(&mut row, &mut next);
            }
            for &(index, border, down, half) in offsets {
                let left = &row[margin + border - half..];
                let right = &row[margin + border + half + 1 - span..];
                let mut scatter = |to: usize| {
                    if (border..rows - border).contains(&to) {
                        let start = to * columns;
                        let out = &mut planes[index][start + border..start + columns - border];
                        for ((out, a), b) in out.iter_mut().zip(left).zip(right) {
                            *out = (*out).max(*a).max(*b);
                        }
                    }
                };
                scatter(y + down);
                if down > 0 && down <= y {
                    scatter(y - down);
                }
            }
        }
    }
    planes
}

fn add(sums: &mut [f32], row: &[f32], share: f32) {
    let n = sums.len().min(row.len());
    let sums = &mut sums[..n];
    let row = &row[..n];
    for i in 0..n {
        sums[i] += row[i] * share;
    }
}

fn add_pair(sums: &mut [f32], a: &[f32], b: &[f32], share: f32) {
    let n = sums.len();
    let (a, b) = (&a[..n], &b[..n]);
    for i in 0..n {
        sums[i] += (a[i] + b[i]) * share;
    }
}

fn soften(
    plane: &mut [f32],
    columns: usize,
    sigma: f32,
    out: &mut [[u8; 4]],
    color: impl Fn(f32) -> [u8; 4],
) {
    let reach = (TAILS * sigma).ceil() as usize;
    let mut weights: Vec<f32> = (0..=reach)
        .map(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp())
        .collect();
    let inv_total = 1. / (weights[0] + 2. * weights[1..].iter().sum::<f32>());
    for weight in &mut weights {
        *weight *= inv_total;
    }
    let w0 = weights[0];
    let mut sums = vec![0.; columns];
    let mut padded = vec![0.; columns + 2 * reach];
    let rows = plane.len() / columns;
    let mut bounds = Vec::with_capacity(rows);
    for row in plane.chunks_exact_mut(columns) {
        let Some(first) = row.iter().position(|&v| v != 0.) else {
            bounds.push(0..0);
            continue;
        };
        let end = row.iter().rposition(|&v| v != 0.).unwrap() + 1;
        let range = first.saturating_sub(reach)..(end + reach).min(columns);
        let n = range.len();
        padded[reach + first..reach + end].copy_from_slice(&row[first..end]);
        let dst = &mut sums[range.clone()];
        let center = &padded[reach + range.start..][..n];
        for i in 0..n {
            dst[i] = center[i] * w0;
        }
        let mut d = 1;
        while d + 3 <= reach {
            let [w1, w2, w3, w4] = [weights[d], weights[d + 1], weights[d + 2], weights[d + 3]];
            let l1 = &padded[reach + range.start - d..][..n];
            let r1 = &padded[reach + range.start + d..][..n];
            let l2 = &padded[reach + range.start - (d + 1)..][..n];
            let r2 = &padded[reach + range.start + (d + 1)..][..n];
            let l3 = &padded[reach + range.start - (d + 2)..][..n];
            let r3 = &padded[reach + range.start + (d + 2)..][..n];
            let l4 = &padded[reach + range.start - (d + 3)..][..n];
            let r4 = &padded[reach + range.start + (d + 3)..][..n];
            for i in 0..n {
                dst[i] += (l1[i] + r1[i]) * w1
                    + (l2[i] + r2[i]) * w2
                    + (l3[i] + r3[i]) * w3
                    + (l4[i] + r4[i]) * w4;
            }
            d += 4;
        }
        while d <= reach {
            let w = weights[d];
            let l = &padded[reach + range.start - d..][..n];
            let r = &padded[reach + range.start + d..][..n];
            for i in 0..n {
                dst[i] += (l[i] + r[i]) * w;
            }
            d += 1;
        }
        row[range.clone()].copy_from_slice(dst);
        padded[reach + first..reach + end].fill(0.);
        bounds.push(range);
    }
    let zero_color = color(0.);
    let mut pairs = Vec::with_capacity(reach);
    let mut singles = Vec::with_capacity(reach);
    for (y, pixels) in out.chunks_exact_mut(columns).enumerate() {
        let start = y.saturating_sub(reach);
        let end = (y + reach + 1).min(rows);
        let mut lo = columns;
        let mut hi = 0;
        for range in &bounds[start..end] {
            if !range.is_empty() {
                lo = lo.min(range.start);
                hi = hi.max(range.end);
            }
        }
        if lo >= hi {
            pixels.fill(zero_color);
            continue;
        }
        pixels[..lo].fill(zero_color);
        pixels[hi..].fill(zero_color);
        let n = hi - lo;
        let dst = &mut sums[lo..hi];
        if !bounds[y].is_empty() {
            let center = &plane[y * columns + lo..][..n];
            for i in 0..n {
                dst[i] = center[i] * w0;
            }
        } else {
            dst.fill(0.);
        }
        pairs.clear();
        singles.clear();
        let sym_max = y.min(rows - 1 - y).min(reach);
        for d in 1..=sym_max {
            let up = y - d;
            let dn = y + d;
            let has_up = !bounds[up].is_empty();
            let has_dn = !bounds[dn].is_empty();
            let w = weights[d];
            if has_up && has_dn {
                pairs.push((w, up * columns + lo, dn * columns + lo));
            } else if has_up {
                singles.push((w, up * columns + lo));
            } else if has_dn {
                singles.push((w, dn * columns + lo));
            }
        }
        for d in sym_max + 1..=reach {
            let w = weights[d];
            if y >= d {
                let up = y - d;
                if !bounds[up].is_empty() {
                    singles.push((w, up * columns + lo));
                }
            }
            if y + d < rows {
                let dn = y + d;
                if !bounds[dn].is_empty() {
                    singles.push((w, dn * columns + lo));
                }
            }
        }
        let mut p = 0;
        while p + 3 < pairs.len() {
            let (w1, u1, d1) = pairs[p];
            let (w2, u2, d2) = pairs[p + 1];
            let (w3, u3, d3) = pairs[p + 2];
            let (w4, u4, d4) = pairs[p + 3];
            let (l1, r1) = (&plane[u1..][..n], &plane[d1..][..n]);
            let (l2, r2) = (&plane[u2..][..n], &plane[d2..][..n]);
            let (l3, r3) = (&plane[u3..][..n], &plane[d3..][..n]);
            let (l4, r4) = (&plane[u4..][..n], &plane[d4..][..n]);
            for i in 0..n {
                dst[i] += (l1[i] + r1[i]) * w1
                    + (l2[i] + r2[i]) * w2
                    + (l3[i] + r3[i]) * w3
                    + (l4[i] + r4[i]) * w4;
            }
            p += 4;
        }
        while p < pairs.len() {
            let (w, u, d) = pairs[p];
            add_pair(dst, &plane[u..], &plane[d..], w);
            p += 1;
        }
        let mut s = 0;
        while s + 3 < singles.len() {
            let (w1, o1) = singles[s];
            let (w2, o2) = singles[s + 1];
            let (w3, o3) = singles[s + 2];
            let (w4, o4) = singles[s + 3];
            let r1 = &plane[o1..][..n];
            let r2 = &plane[o2..][..n];
            let r3 = &plane[o3..][..n];
            let r4 = &plane[o4..][..n];
            for i in 0..n {
                dst[i] += r1[i] * w1 + r2[i] * w2 + r3[i] * w3 + r4[i] * w4;
            }
            s += 4;
        }
        while s < singles.len() {
            let (w, o) = singles[s];
            add(dst, &plane[o..], w);
            s += 1;
        }
        for (pixel, &alpha) in pixels[lo..hi].iter_mut().zip(dst.iter()) {
            *pixel = color(alpha);
        }
    }
}

pub fn draw(
    pixels: &[[u8; 4]],
    columns: usize,
    density: [f32; 2],
    spec: Silhouette,
    bgra: bool,
) -> Vec<u8> {
    if pixels.is_empty() || columns == 0 {
        return Vec::new();
    }
    let density = (density[0] * density[1]).sqrt();
    let shrink = spec.radius < 0.;
    let [radius, sigma] = [spec.radius.abs(), spec.blur].map(|v| (v * density).clamp(0., 2. * FINEST));
    let [r, g, b, a] = spec.tint;
    let gain = if spec.gain > 0. { spec.gain } else { 1. };
    let scale = gain / 255.;
    let [r255, g255, b255, a255] = [r, g, b, 1.].map(|c| c * a * 255.);
    let color = |alpha: f32| {
        let cover = (alpha * scale + spec.bias).clamp(0., 1.);
        let cover = if spec.invert { 1. - cover } else { cover };
        let a_byte = (a255 * cover + 0.5) as u8;
        let r_byte = ((r255 * cover + 0.5) as u8).min(a_byte);
        let g_byte = ((g255 * cover + 0.5) as u8).min(a_byte);
        let b_byte = ((b255 * cover + 0.5) as u8).min(a_byte);
        if bgra {
            [b_byte, g_byte, r_byte, a_byte]
        } else {
            [r_byte, g_byte, b_byte, a_byte]
        }
    };
    let part = radius.fract();
    let blur = sigma > 0.01;
    let mut out = vec![0; pixels.len() * 4];
    let dst = out.as_chunks_mut::<4>().0;
    let planes = if radius <= 0. {
        Vec::new()
    } else {
        spread(pixels, columns, radius, shrink)
    };
    let alpha = |v: u8| if shrink { 255 - v } else { v };
    if !blur && part == 0. {
        let table: [_; 256] = from_fn(|i| color(i as f32));
        if let Some(plane) = planes.first() {
            for (pixel, &v) in dst.iter_mut().zip(plane) {
                *pixel = table[alpha(v) as usize];
            }
        } else {
            for (pixel, source) in dst.iter_mut().zip(pixels) {
                *pixel = table[source[3] as usize];
            }
        }
        return out;
    }
    let mut plane: Vec<f32> = if planes.is_empty() {
        pixels.iter().map(|pixel| f32::from(pixel[3])).collect()
    } else if part == 0. {
        planes[0].iter().map(|&v| f32::from(alpha(v))).collect()
    } else {
        let mixed = planes[0]
            .iter()
            .zip(planes.last().unwrap())
            .map(|(&near, &far)| {
                let v = f32::from(near) * (1. - part) + f32::from(far) * part;
                if shrink { 255. - v } else { v }
            });
        if !blur {
            for (pixel, v) in dst.iter_mut().zip(mixed) {
                *pixel = color(v);
            }
            return out;
        }
        mixed.collect()
    };
    drop(planes);
    soften(&mut plane, columns, sigma, dst, color);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soften_matches_reference_within_one_step() {
        fn ref_add(sums: &mut [f32], row: &[f32], share: f32) {
            for (sum, v) in sums.iter_mut().zip(row) {
                *sum += v * share;
            }
        }

        fn ref_soften(
            plane: &mut [f32],
            columns: usize,
            sigma: f32,
            out: &mut [[u8; 4]],
            color: impl Fn(f32) -> [u8; 4],
        ) {
            let reach = (TAILS * sigma).ceil() as usize;
            let mut weights: Vec<_> = (0..=2 * reach)
                .map(|i| (-0.5 * ((i as f32 - reach as f32) / sigma).powi(2)).exp())
                .collect();
            let inv_total = 1. / weights.iter().sum::<f32>();
            for weight in &mut weights {
                *weight *= inv_total;
            }
            let mut sums = vec![0.; columns];
            let mut bounds = Vec::with_capacity(plane.len() / columns);
            for row in plane.chunks_exact_mut(columns) {
                let Some(first) = row.iter().position(|&v| v != 0.) else {
                    bounds.push(0..0);
                    continue;
                };
                let end = row.iter().rposition(|&v| v != 0.).unwrap() + 1;
                let range = first.saturating_sub(reach)..(end + reach).min(columns);
                sums[range.clone()].fill(0.);
                for (i, &share) in weights.iter().enumerate() {
                    let start = first.max(i.saturating_sub(reach));
                    let skip = start + reach - i;
                    if start < end && skip < columns {
                        ref_add(&mut sums[skip..], &row[start..end], share);
                    }
                }
                row[range.clone()].copy_from_slice(&sums[range.clone()]);
                bounds.push(range);
            }
            for (y, pixels) in out.chunks_exact_mut(columns).enumerate() {
                sums.fill(0.);
                let start = y.saturating_sub(reach);
                let end = (y + reach + 1).min(bounds.len());
                for (from, range) in (start..end).zip(&bounds[start..end]) {
                    if !range.is_empty() {
                        let row = &plane[from * columns..];
                        ref_add(
                            &mut sums[range.clone()],
                            &row[range.clone()],
                            weights[from + reach - y],
                        );
                    }
                }
                for (pixel, &alpha) in pixels.iter_mut().zip(&sums) {
                    *pixel = color(alpha);
                }
            }
        }

        let color = |alpha: f32| {
            let cover = (alpha / 255.).clamp(0., 1.);
            let a = (cover * 255. + 0.5) as u8;
            [a, a, a, a]
        };
        for &(w, h) in &[(41, 41), (63, 35), (80, 96)] {
            let mut base = vec![0.0f32; w * h];
            for y in 0..h {
                for x in 0..w {
                    let dx = x as f32 - w as f32 * 0.5;
                    let dy = y as f32 - h as f32 * 0.5;
                    if dx * dx + dy * dy <= (w.min(h) as f32 * 0.25).powi(2) {
                        base[y * w + x] = 255.;
                    }
                }
            }
            for &sigma in &[1., 4., 12.] {
                let mut ref_plane = base.clone();
                let mut opt_plane = base.clone();
                let mut ref_out = vec![[0u8; 4]; w * h];
                let mut opt_out = vec![[0u8; 4]; w * h];
                ref_soften(&mut ref_plane, w, sigma, &mut ref_out, color);
                soften(&mut opt_plane, w, sigma, &mut opt_out, color);
                let max_diff = ref_out
                    .iter()
                    .zip(&opt_out)
                    .flat_map(|(a, b)| (0..4).map(move |i| a[i].abs_diff(b[i])))
                    .max()
                    .unwrap_or(0);
                assert!(max_diff <= 1, "{w}x{h} sigma={sigma} max_diff={max_diff}");
            }
        }
    }
}
