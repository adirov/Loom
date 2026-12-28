use std::ops::Range;

pub(crate) const MAX_TURNED_SIDE: f32 = 4096.;
pub(crate) const SOURCE_SIDE: u32 = 512;
const MAX_STACKED: usize = u16::MAX as usize / 255;

pub(crate) fn source_side(side: f32) -> u32 {
    (side as u32).clamp(SOURCE_SIDE, MAX_TURNED_SIDE as u32).next_power_of_two()
}

pub(crate) fn scaled_by_alpha(pixel: [u8; 4]) -> [u8; 4] {
    const LOW: u32 = 0x00ff_00ff;
    let word = u32::from_le_bytes(pixel);
    let alpha = word >> 24;
    let scaled = |pair: u32| {
        let pair = pair * alpha + 0x007f_007f;
        (pair + 0x0001_0001 + (pair >> 8 & LOW)) >> 8 & LOW
    };
    let (red_blue, green) = (scaled(word & LOW), scaled(word >> 8 & 0xff));
    (red_blue | green << 8 | alpha << 24).to_le_bytes()
}

#[inline(always)]
pub(crate) fn recip(count: u32) -> u64 {
    if count > 0 && count < 4096 { (1u64 << 32).div_ceil(u64::from(count)) } else { 0 }
}

#[inline(always)]
pub(crate) fn rounded_mean(total: u32, count: u32, mul: u64) -> u8 {
    let n = total + count / 2;
    if mul != 0 { ((u64::from(n) * mul) >> 32) as u8 } else { (n / count.max(1)) as u8 }
}

fn flush_stack(stack: &[[u16; 4]], columns: &[Range<usize>], sums: &mut [[u32; 4]]) {
    for (column, sum) in columns.iter().zip(sums) {
        for channels in &stack[column.clone()] {
            sum[0] += u32::from(channels[0]);
            sum[1] += u32::from(channels[1]);
            sum[2] += u32::from(channels[2]);
            sum[3] += u32::from(channels[3]);
        }
    }
}

pub(crate) fn reduce_pixels<'a, const PREMULTIPLIED: bool>(
    most: u32,
    size: (u32, u32),
    source: impl Fn(usize) -> &'a [[u8; 4]],
) -> (u32, u32, Vec<u8>) {
    let shrink =
        |side: u32| ((u64::from(side) * u64::from(most) / u64::from(size.0.max(size.1).max(most))) as u32).max(1);
    let (width, height) = (shrink(size.0), shrink(size.1));
    let span = |index: u32, count: u32, side: u32| {
        let at = |i: u32| (u64::from(i) * u64::from(side) / u64::from(count)) as usize;
        at(index)..at(index + 1)
    };
    let across = size.0 as usize;
    let columns: Vec<_> = (0..width).map(|x| span(x, width, size.0)).collect();
    let col_base = (size.0 / width) as usize;
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    let mut stack = vec![[0_u16; 4]; across];
    let mut sums = vec![[0_u32; 4]; width as usize];
    for y in 0..height {
        let rows = span(y, height, size.1);
        sums.fill([0; 4]);
        let mut stacked = 0usize;
        if across > 0 {
            for row in rows.clone().map(&source) {
                let is_plain = PREMULTIPLIED || row.iter().all(|pixel| pixel[3] == 255);
                if is_plain {
                    if stacked == MAX_STACKED {
                        flush_stack(&stack, &columns, &mut sums);
                        stacked = 0;
                    }
                    let channels = stack.as_flattened_mut().iter_mut().zip(row.as_flattened());
                    if stacked == 0 {
                        channels.for_each(|(total, channel)| *total = u16::from(*channel));
                    } else {
                        channels.for_each(|(total, channel)| *total += u16::from(*channel));
                    }
                    stacked += 1;
                } else {
                    for (column, sum) in columns.iter().zip(&mut sums) {
                        let mut local = [0_u32; 4];
                        for pixel in &row[column.clone()] {
                            let scaled = scaled_by_alpha(*pixel);
                            local[0] += u32::from(scaled[0]);
                            local[1] += u32::from(scaled[1]);
                            local[2] += u32::from(scaled[2]);
                            local[3] += u32::from(scaled[3]);
                        }
                        sum[0] += local[0];
                        sum[1] += local[1];
                        sum[2] += local[2];
                        sum[3] += local[3];
                    }
                }
            }
        }
        if stacked > 0 {
            flush_stack(&stack, &columns, &mut sums);
        }
        let row_len = rows.len() as u32;
        let c0 = row_len * col_base as u32;
        let c1 = row_len * (col_base + 1) as u32;
        let m0 = recip(c0);
        let m1 = recip(c1);
        for (sum, column) in sums.iter().zip(&columns) {
            let (count, mul) = if column.len() == col_base { (c0, m0) } else { (c1, m1) };
            out.extend(sum.map(|total| rounded_mean(total, count, mul)));
        }
    }
    (width, height, out)
}
