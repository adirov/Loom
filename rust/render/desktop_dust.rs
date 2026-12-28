use super::{
    Batch, BoxShape, Error, Frame, LoomSpeck, Quad, flush_specks, placement, rect, solids, stage,
};
use loom_render::word_dust::{self, MAX_SPECKS, SIDE, specks, visible_words};
#[cfg(test)]
use loom_render::word_dust::{MAX_STREAMS, Random, area, twinkle};
use loom_render::{
    geometry::{Affine, Edges},
    runtime::{Display, Rgba, Speck, packed},
};

#[allow(clippy::too_many_arguments)]
fn emit_identity_inside(
    word: Frame,
    stream: u64,
    rate: f64,
    time: f64,
    rgb: u32,
    color_a: f64,
    opacity: f64,
    dots: &mut Vec<LoomSpeck>,
) -> Result<usize, Error> {
    word_dust::emit_identity_inside(
        word,
        stream,
        rate,
        time,
        rgb,
        color_a,
        opacity,
        dots,
        |x, y, color| LoomSpeck {
            x: x as f32,
            y: y as f32,
            w: ((x + SIDE) - x) as f32,
            h: ((y + SIDE) - y) as f32,
            color,
        },
    )
}

fn avoids_corners(batch: &Batch<'_>, area: Frame, scale: f64) -> bool {
    if batch.depth == 0 {
        return true;
    }
    let edges = Edges::frame(area).device(scale, false);
    let padded = Edges {
        left: edges.left - 1.,
        top: edges.top - 1.,
        right: edges.right + 1.,
        bottom: edges.bottom + 1.,
    };
    batch.clips[..batch.depth].iter().all(|clip| {
        let shared = padded.intersect(clip.rect);
        !shared.positive() || !clip.reaches(shared)
    })
}

pub(super) fn paint(
    batch: &mut Batch<'_>,
    display: &Display,
    words: &[Frame],
    transform: Affine,
    color: Rgba,
    opacity: f64,
) -> Result<(), Error> {
    if words.is_empty() {
        return Ok(());
    }
    let (size, _) = display.surface().ok_or(Error::Surface)?;
    let time = display.drawing().map_or(0., |scene| scene.dust_time());
    let is_identity = transform == Affine::IDENTITY;
    let (visible, total, rate) = visible_words(words, transform, size);
    let straight = is_identity
        || (transform.b == 0.
            && transform.c == 0.
            && transform.a > 0.
            && transform.d > 0.);
    let (scale, visible_clip) = stage(|s| (f64::from(s.scale), s.visible_clip(None)));
    let mut dots = if straight && visible_clip.is_some() {
        let mut pooled = stage(|s| s.take_specks());
        if pooled.capacity() == 0 {
            pooled.reserve(((total * rate * 0.75) as usize).min(MAX_SPECKS));
        }
        pooled
    } else {
        Vec::new()
    };
    let rgb = u32::from_be_bytes([color[0], color[1], color[2], 0.].map(|v| (v * 255.).round() as u8));
    let color_a = color[3];
    let result = (|| {
        for (index, word) in visible.enumerate() {
            let word_bounds = if is_identity { word } else { transform.bounds(word) };
            let fast = straight && avoids_corners(batch, word_bounds, scale);
            if !fast {
                flush_specks(&mut dots);
            }
            if fast {
                let Some(area) = visible_clip else {
                    let mut count = 0usize;
                    specks(word, index as u64 + 1, rate, time, |_, _, _| {
                        count += 1;
                        Ok(())
                    })?;
                    batch.spend(count)?;
                    continue;
                };
                let [wx, wy, ww, wh] = placement(word_bounds);
                let inside_clip = wx > f32::from(area.left()) + 1.
                    && wx + ww < f32::from(area.right()) - 1.
                    && wy > f32::from(area.top()) + 1.
                    && wy + wh < f32::from(area.bottom()) - 1.;
                let births = (word.width - 4.) * (word.height - 4.) * rate;
                let max_count = ((time * births).floor() as i64)
                    .saturating_sub(((time - 1.) * births).floor() as i64)
                    .max(0) as usize;
                let checked = batch.remaining >= max_count;
                if is_identity && inside_clip && checked {
                    let emitted = emit_identity_inside(
                        word,
                        index as u64 + 1,
                        rate,
                        time,
                        rgb,
                        color_a,
                        opacity,
                        &mut dots,
                    )?;
                    batch.remaining -= emitted;
                    continue;
                }
                let mut emitted = 0usize;
                specks(word, index as u64 + 1, rate, time, |x, y, alpha| {
                    if checked {
                        emitted += 1;
                    } else {
                        batch.spend(1)?;
                    }
                    let ink = rgb | u32::from((color_a * (alpha * opacity) * 255.).round() as u8);
                    let (px, py, pw, ph) = if is_identity {
                        (
                            x as f32,
                            y as f32,
                            ((x + SIDE) - x) as f32,
                            ((y + SIDE) - y) as f32,
                        )
                    } else {
                        let lx = transform.a * x + transform.tx;
                        let ty = transform.d * y + transform.ty;
                        let rx = transform.a * (x + SIDE) + transform.tx;
                        let by = transform.d * (y + SIDE) + transform.ty;
                        (lx as f32, ty as f32, (rx - lx) as f32, (by - ty) as f32)
                    };
                    if inside_clip || rect(px, py, pw, ph).intersects(&area) {
                        dots.push(LoomSpeck {
                            x: px,
                            y: py,
                            w: pw,
                            h: ph,
                            color: ink,
                        });
                    }
                    Ok(())
                })?;
                if checked {
                    batch.remaining -= emitted;
                }
            } else {
                specks(word, index as u64 + 1, rate, time, |x, y, alpha| {
                    batch.spend(1)?;
                    let ink = rgb | u32::from((color_a * (alpha * opacity) * 255.).round() as u8);
                    batch.exact_quad(
                        Quad {
                            shape: BoxShape {
                                frame: Frame {
                                    x,
                                    y,
                                    width: SIDE,
                                    height: SIDE,
                                },
                                ..Default::default()
                            },
                            color: ink,
                            ..Default::default()
                        },
                        transform,
                        1.,
                    )
                })?;
            }
        }
        flush_specks(&mut dots);
        Ok(())
    })();
    stage(|s| s.return_specks(dots));
    result
}

pub(super) fn media(
    batch: &mut Batch<'_>,
    specks: &[Speck],
    transform: Affine,
    opacity: f64,
) -> Result<(), Error> {
    if opacity <= 0. || specks.is_empty() {
        return Ok(());
    }
    let straight = transform.b == 0.
        && transform.c == 0.
        && transform.a > 0.
        && transform.d > 0.;
    batch.spend(specks.len())?;
    let parts = specks.iter().map(|speck| {
        let frame = Frame { x: speck.x, y: speck.y, width: speck.side, height: speck.side };
        (frame, packed([1.; 4], (speck.alpha * opacity).clamp(0., 1.)))
    });
    if straight && batch.depth == 0 {
        let mut dots = parts.map(|(frame, ink)| (transform.bounds(frame), ink)).peekable();
        if dots.peek().is_some() {
            solids(None, dots);
        }
        return Ok(());
    }
    if straight {
        let (scale, visible_clip) = stage(|s| (f64::from(s.scale), s.visible_clip(None)));
        let mut dots = if visible_clip.is_some() {
            stage(|s| s.take_specks())
        } else {
            Vec::new()
        };
        let result = (|| {
            for (frame, color) in parts {
                let area = transform.bounds(frame);
                let edges = Edges::frame(area).device(scale, false);
                if !edges.positive() {
                    continue;
                }
                let is_cut = batch.clips[..batch.depth].iter().any(|clip| {
                    let shared = edges.intersect(clip.rect);
                    shared.positive() && clip.reaches(shared)
                });
                if !is_cut {
                    if let Some(clip) = visible_clip {
                        let [x, y, w, h] = placement(edges.points(scale));
                        if rect(x, y, w, h).intersects(&clip) {
                            dots.push(LoomSpeck { x, y, w, h, color });
                        }
                    }
                } else {
                    flush_specks(&mut dots);
                    let quad = Quad { shape: BoxShape { frame, ..Default::default() }, color, ..Default::default() };
                    batch.exact_quad(quad, transform, 1.)?;
                }
            }
            flush_specks(&mut dots);
            Ok(())
        })();
        stage(|s| s.return_specks(dots));
        return result;
    }
    parts.into_iter().try_for_each(|(frame, color)| {
        let quad = Quad { shape: BoxShape { frame, ..Default::default() }, color, ..Default::default() };
        batch.exact_quad(quad, transform, 1.)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(word: Frame, stream: u64, rate: f64, time: f64) -> Vec<(u64, u64, u64)> {
        let births = area(word) * rate;
        let last = (time * births).floor() as i64;
        let first = ((time - 1.) * births).floor() as i64;
        let mut out = Vec::new();
        for number in first + 1..=last {
            let mut random = Random::new(stream, number);
            let age = time - number as f64 / births;
            let left = word.x + 2. + random.unit() * (word.width - 4.);
            let top = word.y + 2. + random.unit() * (word.height - 4.);
            let angle = random.unit() * std::f64::consts::TAU;
            let travel = (random.unit() * 2. - 1.) * 10. * age;
            let alpha = (random.unit() + 0.5 + twinkle(age)).min(1.);
            if alpha <= 0. {
                continue;
            }
            let (sin, cos) = angle.sin_cos();
            let x = left + cos * travel - SIDE / 2.;
            let y = top + sin * travel - SIDE / 2.;
            if x >= word.x
                && y >= word.y
                && x + SIDE <= word.x + word.width
                && y + SIDE <= word.y + word.height
            {
                out.push((x.to_bits(), y.to_bits(), alpha.to_bits()));
            }
        }
        out
    }

    #[test]
    fn rolling_seed_cache_matches_reference_across_sliding_and_jumps() {
        let narrow = Frame { x: 12., y: 20., width: 44., height: 18. };
        let wide = Frame { x: 12., y: 20., width: 220., height: 22. };
        for (stream, word, time) in [
            (1, narrow, 0.0),
            (1, wide, 0.0),
            (1, wide, 1.0 / 60.0),
            (1, wide, 2.0 / 60.0),
            (1, narrow, 2.0 / 60.0),
            (1, wide, 15.7),
            (1, wide, 15.7 + 1.0 / 60.0),
            (2, wide, 0.0),
            (MAX_STREAMS as u64 + 5, wide, 0.5),
        ] {
            let mut got = Vec::new();
            specks(word, stream, 0.35, time, |x, y, a| {
                got.push((x.to_bits(), y.to_bits(), a.to_bits()));
                Ok(())
            })
            .unwrap();
            assert_eq!(got, reference(word, stream, 0.35, time));
        }
    }

    #[test]
    fn cached_dust_cloud_matches_reference_across_shifts_and_times() {
        let base = Frame { x: 18., y: 40., width: 96., height: 18. };
        let shifted = Frame { x: 18., y: 212., width: 96., height: 18. };
        let rgb = 0x11223300u32;
        for (word, time) in [(base, 0.0), (base, 0.0), (shifted, 0.0), (shifted, 0.25)] {
            let mut dots = Vec::new();
            emit_identity_inside(word, 1, 0.35, time, rgb, 1.0, 0.85, &mut dots).unwrap();
            let expected: Vec<_> = reference(word, 1, 0.35, time)
                .into_iter()
                .map(|(xb, yb, ab)| {
                    let x = f64::from_bits(xb);
                    let y = f64::from_bits(yb);
                    let alpha = f64::from_bits(ab);
                    let ink = rgb | u32::from((1.0 * (alpha * 0.85) * 255.).round() as u8);
                    (
                        (x as f32).to_bits(),
                        (y as f32).to_bits(),
                        (((x + SIDE) - x) as f32).to_bits(),
                        (((y + SIDE) - y) as f32).to_bits(),
                        ink,
                    )
                })
                .collect();
            let actual: Vec<_> = dots
                .into_iter()
                .map(|d| (d.x.to_bits(), d.y.to_bits(), d.w.to_bits(), d.h.to_bits(), d.color))
                .collect();
            assert_eq!(actual, expected);
        }
    }
}
