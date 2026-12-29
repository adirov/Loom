use loom_glass::{Inputs, Number, Recipe, Size, Style, Tint};

const N: usize = Number::ALL.len();
pub(crate) const INPUTS: usize = N + 17;
pub(crate) const SCENE: usize = INPUTS + 53;

fn write_inputs(inputs: &Inputs, out: &mut [f64]) {
    let (numbers, mask) = inputs.numbers.packed();
    out[..N].copy_from_slice(numbers);
    out[N] = f64::from_bits(mask[0]);
    out[N + 1] = f64::from_bits(mask[1]);
    let colors = inputs.colors;
    let mut flags = 0u8;
    for (i, color) in [colors.shadow, colors.face, colors.bleed]
        .into_iter()
        .enumerate()
    {
        if let Some(c) = color {
            flags |= 1 << i;
            out[N + 3 + i * 4..N + 7 + i * 4].copy_from_slice(&[c.r, c.g, c.b, c.a]);
        }
    }
    if let Some(d) = inputs.shadow_offset {
        flags |= 8;
        out[N + 15..N + 17].copy_from_slice(&[d.x, d.y]);
    }
    out[N + 2] = flags.into();
}

fn write_tint(tint: &Tint, out: &mut [f64]) {
    out[..20].copy_from_slice(&tint.matrix);
    out[20] = tint.clamp;
    out[21] = tint.fill_offset;
    out[22..25].copy_from_slice(&tint.alphas);
}

pub(crate) fn write(input: &[f64], out: &mut [f64]) -> bool {
    match input {
        [_] if out.len() == N => {
            for (value, &key) in out.iter_mut().zip(Number::ALL) {
                *value = key.server_default();
            }
            true
        }
        [dark, clear, key, color @ ..] if color.len() <= 4 && out.len() == 20 => {
            out.copy_from_slice(&loom_glass::tint_rule::matrix(
                color, *dark != 0., *clear != 0., *key != 0.,
            ));
            true
        }
        [dark, alpha] if out.len() == 25 => {
            write_tint(&Recipe::system_blue_tint(*dark != 0., *alpha), out);
            true
        }
        [
            dark,
            clear,
            key,
            subdued,
            interacting,
            has_lift,
            lift,
            scale,
            rest @ ..,
        ] => {
            let recipe = Recipe {
                dark: *dark != 0.,
                style: if *clear == 0. {
                    Style::Regular
                } else {
                    Style::Clear
                },
                key_window: *key != 0.,
                subdued: *subdued != 0.,
                interacting: *interacting != 0.,
                elevation: (*has_lift != 0.).then_some(*lift),
                ..Recipe::default()
            };
            match rest {
                [m] if out.len() == INPUTS => {
                    write_inputs(&recipe.inputs(*m, *scale), out);
                    true
                }
                [layer, offset, sizes @ ..] if out.len() == SCENE && sizes.len() % 2 == 0 => {
                    let frames = sizes
                        .chunks_exact(2)
                        .map(|size| Size::new(size[0], size[1]));
                    let (scene, ovalization) = recipe.prepare(*scale, *layer, frames);
                    write_inputs(&scene.inputs, out);
                    let Some(rim) = scene.rim else { return false };
                    let v = &mut out[INPUTS..];
                    v[0] = scene.margin_width;
                    v[1] = scene.backdrop_scale;
                    v[2] = ovalization;
                    v[3] = rim.key_spread;
                    v[4] = rim.fill_spread;
                    v[5] = rim.opacity;
                    v[6..26].copy_from_slice(&rim.matrix);
                    v[26] = Recipe::fill_offset(*offset, *scale);
                    if let Some(fill) = scene.content_fill {
                        v[27] = 1.;
                        write_tint(&fill, &mut v[28..]);
                    }
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}
