type F4 = [f32; 4];
type U4 = [u32; 4];
type B4 = [bool; 4];
type Rgb4 = [F4; 3];

const UNIT: [f32; 256] = {
    let mut table = [0.0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = i as f32 / 255.0;
        i += 1;
    }
    table
};

#[inline(always)]
fn add(a: F4, b: F4) -> F4 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline(always)]
fn sub(a: F4, b: F4) -> F4 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]]
}

#[inline(always)]
fn mul(a: F4, b: F4) -> F4 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2], a[3] * b[3]]
}

#[inline(always)]
fn div(a: F4, b: F4) -> F4 {
    [a[0] / b[0], a[1] / b[1], a[2] / b[2], a[3] / b[3]]
}

#[inline(always)]
fn min4(a: F4, b: F4) -> F4 {
    [
        if b[0] < a[0] { b[0] } else { a[0] },
        if b[1] < a[1] { b[1] } else { a[1] },
        if b[2] < a[2] { b[2] } else { a[2] },
        if b[3] < a[3] { b[3] } else { a[3] },
    ]
}

#[inline(always)]
fn max4(a: F4, b: F4) -> F4 {
    [
        if b[0] > a[0] { b[0] } else { a[0] },
        if b[1] > a[1] { b[1] } else { a[1] },
        if b[2] > a[2] { b[2] } else { a[2] },
        if b[3] > a[3] { b[3] } else { a[3] },
    ]
}

#[inline(always)]
fn sqrt4(a: F4) -> F4 {
    [a[0].sqrt(), a[1].sqrt(), a[2].sqrt(), a[3].sqrt()]
}

#[inline(always)]
fn eq4(a: F4, b: F4) -> B4 {
    [a[0] == b[0], a[1] == b[1], a[2] == b[2], a[3] == b[3]]
}

#[inline(always)]
fn lt4(a: F4, b: F4) -> B4 {
    [a[0] < b[0], a[1] < b[1], a[2] < b[2], a[3] < b[3]]
}

#[inline(always)]
fn le4(a: F4, b: F4) -> B4 {
    [a[0] <= b[0], a[1] <= b[1], a[2] <= b[2], a[3] <= b[3]]
}

#[inline(always)]
fn gt4(a: F4, b: F4) -> B4 {
    [a[0] > b[0], a[1] > b[1], a[2] > b[2], a[3] > b[3]]
}

#[inline(always)]
fn ge4(a: F4, b: F4) -> B4 {
    [a[0] >= b[0], a[1] >= b[1], a[2] >= b[2], a[3] >= b[3]]
}

#[inline(always)]
fn and4(a: B4, b: B4) -> B4 {
    [a[0] & b[0], a[1] & b[1], a[2] & b[2], a[3] & b[3]]
}

#[inline(always)]
fn select(mask: B4, yes: F4, no: F4) -> F4 {
    [
        if mask[0] { yes[0] } else { no[0] },
        if mask[1] { yes[1] } else { no[1] },
        if mask[2] { yes[2] } else { no[2] },
        if mask[3] { yes[3] } else { no[3] },
    ]
}

#[inline(always)]
fn select_u4(mask: B4, yes: U4, no: U4) -> U4 {
    [
        if mask[0] { yes[0] } else { no[0] },
        if mask[1] { yes[1] } else { no[1] },
        if mask[2] { yes[2] } else { no[2] },
        if mask[3] { yes[3] } else { no[3] },
    ]
}

#[inline(always)]
fn floats(v: U4) -> F4 {
    [
        (v[0] as i32) as f32,
        (v[1] as i32) as f32,
        (v[2] as i32) as f32,
        (v[3] as i32) as f32,
    ]
}

#[inline(always)]
fn unit4(v: F4) -> F4 {
    min4(max4(v, [0.0; 4]), [1.0; 4])
}

#[inline(always)]
fn round_byte(v: F4) -> U4 {
    let shifted = add(v, [0.5; 4]);
    let bias = [8_388_608.0; 4];
    let near = add(shifted, bias);
    let whole = select(gt4(sub(near, bias), shifted), sub(near, [1.0; 4]), near);
    [
        whole[0].to_bits() & 255,
        whole[1].to_bits() & 255,
        whole[2].to_bits() & 255,
        whole[3].to_bits() & 255,
    ]
}

#[inline(always)]
fn unpack_rgb(colors: U4) -> Rgb4 {
    [
        floats([
            colors[0] >> 24,
            colors[1] >> 24,
            colors[2] >> 24,
            colors[3] >> 24,
        ]),
        floats([
            (colors[0] >> 16) & 255,
            (colors[1] >> 16) & 255,
            (colors[2] >> 16) & 255,
            (colors[3] >> 16) & 255,
        ]),
        floats([
            (colors[0] >> 8) & 255,
            (colors[1] >> 8) & 255,
            (colors[2] >> 8) & 255,
            (colors[3] >> 8) & 255,
        ]),
    ]
}

#[inline(always)]
fn unpack_unit_rgb(colors: U4) -> Rgb4 {
    let b0 = colors[0].to_be_bytes();
    let b1 = colors[1].to_be_bytes();
    let b2 = colors[2].to_be_bytes();
    let b3 = colors[3].to_be_bytes();
    [
        [
            UNIT[b0[0] as usize],
            UNIT[b1[0] as usize],
            UNIT[b2[0] as usize],
            UNIT[b3[0] as usize],
        ],
        [
            UNIT[b0[1] as usize],
            UNIT[b1[1] as usize],
            UNIT[b2[1] as usize],
            UNIT[b3[1] as usize],
        ],
        [
            UNIT[b0[2] as usize],
            UNIT[b1[2] as usize],
            UNIT[b2[2] as usize],
            UNIT[b3[2] as usize],
        ],
    ]
}

#[inline(always)]
fn unpack_alpha_unit(colors: U4) -> F4 {
    [
        UNIT[(colors[0] & 255) as usize],
        UNIT[(colors[1] & 255) as usize],
        UNIT[(colors[2] & 255) as usize],
        UNIT[(colors[3] & 255) as usize],
    ]
}

#[inline(always)]
fn pack_channels(r: U4, g: U4, b: U4, a: U4) -> U4 {
    [
        (r[0] << 24) | (g[0] << 16) | (b[0] << 8) | a[0],
        (r[1] << 24) | (g[1] << 16) | (b[1] << 8) | a[1],
        (r[2] << 24) | (g[2] << 16) | (b[2] << 8) | a[2],
        (r[3] << 24) | (g[3] << 16) | (b[3] << 8) | a[3],
    ]
}

#[inline(always)]
fn extremes(c: Rgb4) -> (F4, F4) {
    (min4(min4(c[0], c[1]), c[2]), max4(max4(c[0], c[1]), c[2]))
}

#[inline(always)]
fn luminosity([r, g, b]: Rgb4) -> F4 {
    add(add(mul([0.3; 4], r), mul([0.59; 4], g)), mul([0.11; 4], b))
}

#[inline(always)]
fn saturation(c: Rgb4) -> F4 {
    let (lo, hi) = extremes(c);
    sub(hi, lo)
}

#[inline(always)]
fn saturate(c: Rgb4, value: F4) -> Rgb4 {
    let (lo, hi) = extremes(c);
    let range = sub(hi, lo);
    let mask = gt4(range, [0.0; 4]);
    let safe = select(mask, range, [1.0; 4]);
    let apply = |v| select(mask, div(mul(sub(v, lo), value), safe), [0.0; 4]);
    [apply(c[0]), apply(c[1]), apply(c[2])]
}

#[inline(always)]
fn illuminate(c: Rgb4, value: F4) -> Rgb4 {
    let shift = sub(value, luminosity(c));
    let mut rgb = [add(c[0], shift), add(c[1], shift), add(c[2], shift)];
    let (lo, hi) = extremes(rgb);
    let lo_mask = and4(lt4(lo, [0.0; 4]), gt4(value, lo));
    let lo_denom = select(lo_mask, sub(value, lo), [1.0; 4]);
    let lo_factor = div(value, lo_denom);
    rgb = [
        select(lo_mask, add(value, mul(sub(rgb[0], value), lo_factor)), rgb[0]),
        select(lo_mask, add(value, mul(sub(rgb[1], value), lo_factor)), rgb[1]),
        select(lo_mask, add(value, mul(sub(rgb[2], value), lo_factor)), rgb[2]),
    ];
    let hi_mask = and4(gt4(hi, [1.0; 4]), gt4(hi, value));
    let hi_denom = select(hi_mask, sub(hi, value), [1.0; 4]);
    let hi_factor = div(sub([1.0; 4], value), hi_denom);
    [
        select(hi_mask, add(value, mul(sub(rgb[0], value), hi_factor)), rgb[0]),
        select(hi_mask, add(value, mul(sub(rgb[1], value), hi_factor)), rgb[1]),
        select(hi_mask, add(value, mul(sub(rgb[2], value), hi_factor)), rgb[2]),
    ]
}

#[inline(always)]
fn hard_light(b: F4, s: F4) -> F4 {
    let lo = mul(mul([2.0; 4], b), s);
    let hi = sub([1.0; 4], mul(mul([2.0; 4], sub([1.0; 4], b)), sub([1.0; 4], s)));
    select(le4(s, [0.5; 4]), lo, hi)
}

#[inline(always)]
fn channel<const MODE: u16>(b: F4, s: F4) -> F4 {
    match MODE {
        1 => mul(b, s),
        2 => sub(add(b, s), mul(b, s)),
        3 => hard_light(s, b),
        4 => min4(b, s),
        5 => max4(b, s),
        6 => {
            let s_one = eq4(s, [1.0; 4]);
            let denom = select(s_one, [1.0; 4], sub([1.0; 4], s));
            let out = min4(div(b, denom), [1.0; 4]);
            let out = select(s_one, [1.0; 4], out);
            select(eq4(b, [0.0; 4]), [0.0; 4], out)
        }
        7 => {
            let s_zero = eq4(s, [0.0; 4]);
            let denom = select(s_zero, [1.0; 4], s);
            let out = sub([1.0; 4], min4(div(sub([1.0; 4], b), denom), [1.0; 4]));
            let out = select(s_zero, [0.0; 4], out);
            select(eq4(b, [1.0; 4]), [1.0; 4], out)
        }
        8 => hard_light(b, s),
        9 => {
            let poly = mul(add(mul(sub(mul([16.0; 4], b), [12.0; 4]), b), [4.0; 4]), b);
            let d = select(le4(b, [0.25; 4]), poly, sqrt4(b));
            let lo = sub(b, mul(mul(sub([1.0; 4], mul([2.0; 4], s)), b), sub([1.0; 4], b)));
            let hi = add(b, mul(sub(mul([2.0; 4], s), [1.0; 4]), sub(d, b)));
            select(le4(s, [0.5; 4]), lo, hi)
        }
        10 => max4(sub(b, s), sub(s, b)),
        11 => sub(add(b, s), mul(mul([2.0; 4], b), s)),
        16 => min4(add(b, s), [1.0; 4]),
        17 => max4(sub(b, s), [0.0; 4]),
        18 => {
            let denom = select(eq4(s, [0.0; 4]), [1.0; 4], s);
            let out = select(ge4(b, s), [1.0; 4], div(b, denom));
            select(eq4(b, [0.0; 4]), [0.0; 4], out)
        }
        _ => s,
    }
}

#[inline(always)]
fn mix4<const MODE: u16>(b: Rgb4, s: Rgb4) -> Rgb4 {
    match MODE {
        12 => illuminate(saturate(s, saturation(b)), luminosity(b)),
        13 => illuminate(saturate(b, saturation(s)), luminosity(b)),
        14 => illuminate(s, luminosity(b)),
        15 => illuminate(b, luminosity(s)),
        _ => [
            channel::<MODE>(b[0], s[0]),
            channel::<MODE>(b[1], s[1]),
            channel::<MODE>(b[2], s[2]),
        ],
    }
}

#[inline(always)]
fn source_alpha(c: U4, opacity: f32) -> F4 {
    if opacity == 1.0 {
        unpack_alpha_unit(c)
    } else {
        let ca = floats([c[0] & 255, c[1] & 255, c[2] & 255, c[3] & 255]);
        div(mul(ca, [opacity; 4]), [255.0; 4])
    }
}

#[inline(always)]
fn div255_u4(x: U4) -> U4 {
    [
        ((x[0] + 128) + ((x[0] + 128) >> 8)) >> 8,
        ((x[1] + 128) + ((x[1] + 128) >> 8)) >> 8,
        ((x[2] + 128) + ((x[2] + 128) >> 8)) >> 8,
        ((x[3] + 128) + ((x[3] + 128) >> 8)) >> 8,
    ]
}

#[inline(always)]
fn hard_light_u4(b: U4, s: U4) -> U4 {
    let lane = |b: u32, s: u32| {
        if s <= 127 {
            let x = 2 * b * s + 128;
            (x + (x >> 8)) >> 8
        } else {
            let x = 2 * (255 - b) * (255 - s) + 128;
            255 - ((x + (x >> 8)) >> 8)
        }
    };
    [
        lane(b[0], s[0]),
        lane(b[1], s[1]),
        lane(b[2], s[2]),
        lane(b[3], s[3]),
    ]
}

#[inline(always)]
fn channel_u4<const MODE: u16>(b: U4, s: U4) -> U4 {
    match MODE {
        1 => div255_u4([b[0] * s[0], b[1] * s[1], b[2] * s[2], b[3] * s[3]]),
        2 => {
            let p = div255_u4([b[0] * s[0], b[1] * s[1], b[2] * s[2], b[3] * s[3]]);
            [
                b[0] + s[0] - p[0],
                b[1] + s[1] - p[1],
                b[2] + s[2] - p[2],
                b[3] + s[3] - p[3],
            ]
        }
        3 => hard_light_u4(s, b),
        4 => [
            b[0].min(s[0]),
            b[1].min(s[1]),
            b[2].min(s[2]),
            b[3].min(s[3]),
        ],
        5 => [
            b[0].max(s[0]),
            b[1].max(s[1]),
            b[2].max(s[2]),
            b[3].max(s[3]),
        ],
        8 => hard_light_u4(b, s),
        10 => [
            b[0].abs_diff(s[0]),
            b[1].abs_diff(s[1]),
            b[2].abs_diff(s[2]),
            b[3].abs_diff(s[3]),
        ],
        11 => [
            b[0] + s[0] - (2 * b[0] * s[0] + 127) / 255,
            b[1] + s[1] - (2 * b[1] * s[1] + 127) / 255,
            b[2] + s[2] - (2 * b[2] * s[2] + 127) / 255,
            b[3] + s[3] - (2 * b[3] * s[3] + 127) / 255,
        ],
        16 => [
            (b[0] + s[0]).min(255),
            (b[1] + s[1]).min(255),
            (b[2] + s[2]).min(255),
            (b[3] + s[3]).min(255),
        ],
        17 => [
            b[0].saturating_sub(s[0]),
            b[1].saturating_sub(s[1]),
            b[2].saturating_sub(s[2]),
            b[3].saturating_sub(s[3]),
        ],
        _ => s,
    }
}

#[inline(always)]
fn unpack_u4_rgb(colors: U4) -> [U4; 3] {
    [
        [
            colors[0] >> 24,
            colors[1] >> 24,
            colors[2] >> 24,
            colors[3] >> 24,
        ],
        [
            (colors[0] >> 16) & 255,
            (colors[1] >> 16) & 255,
            (colors[2] >> 16) & 255,
            (colors[3] >> 16) & 255,
        ],
        [
            (colors[0] >> 8) & 255,
            (colors[1] >> 8) & 255,
            (colors[2] >> 8) & 255,
            (colors[3] >> 8) & 255,
        ],
    ]
}

#[inline(always)]
fn blend_quad<const MODE: u16>(c: U4, p: U4, opacity: f32) -> U4 {
    if (c[0] | c[1] | c[2] | c[3]) & 255 == 0 {
        return p;
    }
    let keep_pixel = [
        (c[0] & 255) == 0,
        (c[1] & 255) == 0,
        (c[2] & 255) == 0,
        (c[3] & 255) == 0,
    ];
    let binary_alpha = ((((c[0] & 255) + 1)
        | ((c[1] & 255) + 1)
        | ((c[2] & 255) + 1)
        | ((c[3] & 255) + 1))
        & 254)
        == 0;
    if MODE == 0 && opacity == 1.0 && binary_alpha {
        return select_u4(keep_pixel, p, c);
    }
    if (p[0] | p[1] | p[2] | p[3]) == 0 {
        if opacity == 1.0 {
            return select_u4(keep_pixel, [0; 4], c);
        }
        let sa = source_alpha(c, opacity);
        let a = round_byte(min4(mul(sa, [255.0; 4]), [255.0; 4]));
        let tinted = [
            (c[0] & 0xFFFF_FF00) | a[0],
            (c[1] & 0xFFFF_FF00) | a[1],
            (c[2] & 0xFFFF_FF00) | a[2],
            (c[3] & 0xFFFF_FF00) | a[3],
        ];
        return select_u4(keep_pixel, [0; 4], select_u4(eq4(sa, [0.0; 4]), [0; 4], tinted));
    }
    let pa_and = p[0] & p[1] & p[2] & p[3] & 255;
    if pa_and == 255 && opacity == 1.0 {
        if MODE == 0 {
            let a = [c[0] & 255, c[1] & 255, c[2] & 255, c[3] & 255];
            let inv = [255 - a[0], 255 - a[1], 255 - a[2], 255 - a[3]];
            let [sr, sg, sb] = unpack_u4_rgb(c);
            let [br, bg, bb] = unpack_u4_rgb(p);
            let mix = |sc: U4, bc: U4| {
                div255_u4([
                    sc[0] * a[0] + bc[0] * inv[0],
                    sc[1] * a[1] + bc[1] * inv[1],
                    sc[2] * a[2] + bc[2] * inv[2],
                    sc[3] * a[3] + bc[3] * inv[3],
                ])
            };
            return pack_channels(mix(sr, br), mix(sg, bg), mix(sb, bb), [255; 4]);
        }
        if binary_alpha && matches!(MODE, 1 | 2 | 3 | 4 | 5 | 8 | 10 | 11 | 16 | 17) {
            let [sr, sg, sb] = unpack_u4_rgb(c);
            let [br, bg, bb] = unpack_u4_rgb(p);
            let blended = pack_channels(
                channel_u4::<MODE>(br, sr),
                channel_u4::<MODE>(bg, sg),
                channel_u4::<MODE>(bb, sb),
                [255; 4],
            );
            return select_u4(keep_pixel, p, blended);
        }
        if binary_alpha {
            let s = unpack_unit_rgb(c);
            let b = unpack_unit_rgb(p);
            let m = mix4::<MODE>(b, s);
            let blended = pack_channels(
                round_byte(mul(unit4(m[0]), [255.0; 4])),
                round_byte(mul(unit4(m[1]), [255.0; 4])),
                round_byte(mul(unit4(m[2]), [255.0; 4])),
                [255; 4],
            );
            return select_u4(keep_pixel, p, blended);
        }
    }
    let sa = source_alpha(c, opacity);
    let uncovered = sub([1.0; 4], sa);
    let (r, g, b, a, zero_alpha) = if MODE == 0 {
        let [sr, sg, sb] = unpack_rgb(c);
        let [br, bg, bb] = unpack_rgb(p);
        if pa_and == 255 {
            let mix_c = |sc, bc| round_byte(min4(add(mul(sc, sa), mul(bc, uncovered)), [255.0; 4]));
            (mix_c(sr, br), mix_c(sg, bg), mix_c(sb, bb), [255; 4], [false; 4])
        } else {
            let ba = unpack_alpha_unit(p);
            let alpha = add(sa, mul(ba, uncovered));
            let zero_alpha = eq4(alpha, [0.0; 4]);
            let divisor = select(zero_alpha, [1.0; 4], alpha);
            let mix_c = |sc, bc| {
                let v = div(add(mul(sc, sa), mul(mul(bc, ba), uncovered)), divisor);
                round_byte(min4(v, [255.0; 4]))
            };
            let a = round_byte(min4(mul(alpha, [255.0; 4]), [255.0; 4]));
            (mix_c(sr, br), mix_c(sg, bg), mix_c(sb, bb), a, zero_alpha)
        }
    } else {
        let s = unpack_unit_rgb(c);
        let b = unpack_unit_rgb(p);
        let m = mix4::<MODE>(b, s);
        let (out, a, zero_alpha) = if pa_and == 255 {
            (
                [
                    add(mul(m[0], sa), mul(b[0], uncovered)),
                    add(mul(m[1], sa), mul(b[1], uncovered)),
                    add(mul(m[2], sa), mul(b[2], uncovered)),
                ],
                [255; 4],
                [false; 4],
            )
        } else {
            let ba = unpack_alpha_unit(p);
            let alpha = add(sa, mul(ba, uncovered));
            let zero_alpha = eq4(alpha, [0.0; 4]);
            let divisor = select(zero_alpha, [1.0; 4], alpha);
            let own = div(mul(sa, sub([1.0; 4], ba)), divisor);
            let both = div(mul(sa, ba), divisor);
            let behind = div(mul(ba, uncovered), divisor);
            (
                [
                    add(add(mul(s[0], own), mul(m[0], both)), mul(b[0], behind)),
                    add(add(mul(s[1], own), mul(m[1], both)), mul(b[1], behind)),
                    add(add(mul(s[2], own), mul(m[2], both)), mul(b[2], behind)),
                ],
                round_byte(min4(mul(alpha, [255.0; 4]), [255.0; 4])),
                zero_alpha,
            )
        };
        (
            round_byte(mul(unit4(out[0]), [255.0; 4])),
            round_byte(mul(unit4(out[1]), [255.0; 4])),
            round_byte(mul(unit4(out[2]), [255.0; 4])),
            a,
            zero_alpha,
        )
    };
    let blended = pack_channels(r, g, b, a);
    select_u4(keep_pixel, p, select_u4(zero_alpha, [0; 4], blended))
}

#[inline(never)]
fn blend_one<const MODE: u16>(color: u32, pixel: u32, opacity: f32) -> u32 {
    blend_quad::<MODE>([color, 0, 0, 0], [pixel, 0, 0, 0], opacity)[0]
}

pub(super) fn lay(canvas: &mut [u32], picture: &[u32], opacity: f32, mode: u16) {
    match mode {
        0 => lay_with::<0>(canvas, picture, opacity),
        1 => lay_with::<1>(canvas, picture, opacity),
        2 => lay_with::<2>(canvas, picture, opacity),
        3 => lay_with::<3>(canvas, picture, opacity),
        4 => lay_with::<4>(canvas, picture, opacity),
        5 => lay_with::<5>(canvas, picture, opacity),
        6 => lay_with::<6>(canvas, picture, opacity),
        7 => lay_with::<7>(canvas, picture, opacity),
        8 => lay_with::<8>(canvas, picture, opacity),
        9 => lay_with::<9>(canvas, picture, opacity),
        10 => lay_with::<10>(canvas, picture, opacity),
        11 => lay_with::<11>(canvas, picture, opacity),
        12 => lay_with::<12>(canvas, picture, opacity),
        13 => lay_with::<13>(canvas, picture, opacity),
        14 => lay_with::<14>(canvas, picture, opacity),
        15 => lay_with::<15>(canvas, picture, opacity),
        16 => lay_with::<16>(canvas, picture, opacity),
        17 => lay_with::<17>(canvas, picture, opacity),
        18 => lay_with::<18>(canvas, picture, opacity),
        _ => lay_with::<19>(canvas, picture, opacity),
    }
}

fn lay_with<const MODE: u16>(canvas: &mut [u32], picture: &[u32], opacity: f32) {
    blend_slice::<MODE, u32>(canvas, picture, opacity, |&c| c);
}

#[inline(always)]
pub(super) fn blend_slice<const MODE: u16, T>(
    row: &mut [u32],
    source: &[T],
    opacity: f32,
    decode: impl Fn(&T) -> u32,
) {
    let length = row.len().min(source.len());
    let (dst_quads, dst_tail) = row[..length].as_chunks_mut::<4>();
    let (src_quads, src_tail) = source[..length].as_chunks::<4>();
    for (dst, src) in dst_quads.iter_mut().zip(src_quads) {
        let c = [
            decode(&src[0]),
            decode(&src[1]),
            decode(&src[2]),
            decode(&src[3]),
        ];
        *dst = blend_quad::<MODE>(c, *dst, opacity);
    }
    for (dst, src) in dst_tail.iter_mut().zip(src_tail) {
        *dst = blend_one::<MODE>(decode(src), *dst, opacity);
    }
}
