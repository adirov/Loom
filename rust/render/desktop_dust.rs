use super::{Batch, Error, Frame, LoomSpeck, flush_specks, placement, rect, stage};
use loom_render::word_dust::{self, MAX_SPECKS, SIDE, area, specks, visible_words};
#[cfg(test)]
use loom_render::word_dust::{MAX_STREAMS, Random, twinkle};
use loom_render::{
    geometry::{Affine, Edges},
    runtime::{Display, Rgba, Speck, packed},
};

#[allow(clippy::too_many_arguments)]
#[inline(always)]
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
    let mut dots = if straight && batch.blend.is_none() && visible_clip.is_some() {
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
            let fast = straight && batch.blend.is_none() && avoids_corners(batch, word_bounds, scale);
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
                let births = area(word) * rate;
                let last = (time * births).floor() as i64;
                let first = ((time - 1.) * births).floor() as i64;
                if first >= last {
                    continue;
                }
                if last.saturating_sub(first) > MAX_SPECKS as i64 {
                    return Err(Error::Limit);
                }
                let max_count = (last - first) as usize;
                batch.plain_quads(transform, 1., max_count, |quads| {
                    let checked = quads.remaining() >= max_count;
                    let mut emitted = 0usize;
                    specks(word, index as u64 + 1, rate, time, |x, y, alpha| {
                        if checked {
                            emitted += 1;
                        } else {
                            quads.spend(1)?;
                        }
                        let ink = rgb | u32::from((color_a * (alpha * opacity) * 255.).round() as u8);
                        quads.push(
                            Frame {
                                x,
                                y,
                                width: SIDE,
                                height: SIDE,
                            },
                            ink,
                        )
                    })?;
                    if checked {
                        quads.spend(emitted)?;
                    }
                    Ok(())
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
    batch.spend(specks.len())?;
    batch.plain_quads(transform, 1., specks.len(), |quads| {
        for speck in specks {
            let frame = Frame {
                x: speck.x,
                y: speck.y,
                width: speck.side,
                height: speck.side,
            };
            let color = packed([1.; 4], (speck.alpha * opacity).clamp(0., 1.));
            quads.push(frame, color)?;
        }
        Ok(())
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

    #[derive(Debug, PartialEq, Eq)]
    enum FlatOp {
        Quad {
            clip: [u32; 4],
            bounds: [u32; 4],
            radii: [u32; 4],
            fill: [u32; 4],
            border: [u32; 4],
            border_color: [u32; 4],
            smooth: bool,
        },
        Path {
            clip: [u32; 4],
            key: u64,
            bounds: [u32; 4],
            fill: [u32; 4],
        },
    }

    fn bounds_bits(b: gpui::Bounds<gpui::Pixels>) -> [u32; 4] {
        [
            f32::from(b.origin.x).to_bits(),
            f32::from(b.origin.y).to_bits(),
            f32::from(b.size.width).to_bits(),
            f32::from(b.size.height).to_bits(),
        ]
    }

    fn corners_bits(c: gpui::Corners<gpui::Pixels>) -> [u32; 4] {
        [
            f32::from(c.top_left).to_bits(),
            f32::from(c.top_right).to_bits(),
            f32::from(c.bottom_right).to_bits(),
            f32::from(c.bottom_left).to_bits(),
        ]
    }

    fn edges_bits(e: gpui::Edges<gpui::Pixels>) -> [u32; 4] {
        [
            f32::from(e.top).to_bits(),
            f32::from(e.right).to_bits(),
            f32::from(e.bottom).to_bits(),
            f32::from(e.left).to_bits(),
        ]
    }

    fn hsla_bits(c: gpui::Hsla) -> [u32; 4] {
        [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()]
    }

    fn flatten(scene: &super::super::Scene) -> Vec<FlatOp> {
        let mut out = Vec::new();
        for item in scene.items() {
            let clip = bounds_bits(item.clip);
            let smooth = item.curve == gpui::CornerCurve::Continuous;
            match &item.shape {
                super::super::Shape::Quad(bounds, radii, super::super::Fill::Solid(fill), border, border_color) => {
                    out.push(FlatOp::Quad {
                        clip,
                        bounds: bounds_bits(*bounds),
                        radii: corners_bits(*radii),
                        fill: hsla_bits(*fill),
                        border: edges_bits(*border),
                        border_color: hsla_bits(*border_color),
                        smooth,
                    });
                }
                super::super::Shape::Specks(specks) => {
                    let zero_radii = corners_bits(gpui::Corners::default());
                    let zero_border = edges_bits(gpui::Edges::default());
                    let zero_color = hsla_bits(gpui::rgba(0).into());
                    for speck in specks {
                        let color: gpui::Hsla = gpui::rgba(speck.color).into();
                        if color.a <= 0. {
                            continue;
                        }
                        out.push(FlatOp::Quad {
                            clip,
                            bounds: bounds_bits(speck.bounds()),
                            radii: zero_radii,
                            fill: hsla_bits(color),
                            border: zero_border,
                            border_color: zero_color,
                            smooth,
                        });
                    }
                }
                super::super::Shape::Path(outline, super::super::Fill::Solid(fill)) => {
                    out.push(FlatOp::Path {
                        clip,
                        key: outline.key,
                        bounds: bounds_bits(outline.bounds),
                        fill: hsla_bits(*fill),
                    });
                }
                _ => panic!("unexpected shape in dust display list"),
            }
        }
        out
    }

    fn old_paint(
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
        let visible = words.iter().copied().filter(|word| {
            let r = if is_identity { *word } else { transform.bounds(*word) };
            word.width > 4.
                && word.height > 4.
                && r.x < size.width
                && r.y < size.height
                && r.x + r.width > 0.
                && r.y + r.height > 0.
        });
        let total: f64 = visible.clone().map(area).sum();
        let rate = (6000. / total.max(1.)).min(0.35);
        let rgb = u32::from_be_bytes([color[0], color[1], color[2], 0.].map(|v| (v * 255.).round() as u8));
        let color_a = color[3];
        for (index, word) in visible.enumerate() {
            specks(word, index as u64 + 1, rate, time, |x, y, alpha| {
                batch.spend(1)?;
                let ink = rgb | u32::from((color_a * (alpha * opacity) * 255.).round() as u8);
                batch.exact_quad(
                    super::super::Quad {
                        shape: super::super::BoxShape {
                            frame: Frame { x, y, width: SIDE, height: SIDE },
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
        Ok(())
    }

    fn old_media(
        batch: &mut Batch<'_>,
        specks: &[Speck],
        transform: Affine,
        opacity: f64,
    ) -> Result<(), Error> {
        if opacity <= 0. || specks.is_empty() {
            return Ok(());
        }
        batch.spend(specks.len())?;
        for speck in specks {
            let frame = Frame { x: speck.x, y: speck.y, width: speck.side, height: speck.side };
            let color = packed([1.; 4], (speck.alpha * opacity).clamp(0., 1.));
            let quad = super::super::Quad {
                shape: super::super::BoxShape { frame, ..Default::default() },
                color,
                ..Default::default()
            };
            batch.exact_quad(quad, transform, 1.)?;
        }
        Ok(())
    }

    fn make_display(width: f64, height: f64) -> Display {
        let mut display = Display::default();
        let mut layout = loom_render::runtime::PageLayout::default();
        layout.display(
            loom_render::runtime::Size { width, height },
            loom_render::runtime::Grid::default(),
            &mut display,
        );
        display
    }

    fn sample_media_specks() -> Vec<Speck> {
        let mut out = Vec::new();
        let mut rng = Random::new(7, 1);
        for _ in 0..400 {
            let x = 2. + rng.unit() * 194.;
            let y = 2. + rng.unit() * 114.;
            let alpha = 0.25 + rng.unit() * 0.75;
            out.push(Speck { x, y, side: SIDE, alpha });
        }
        out
    }

    fn run_on_stage(
        scale: f32,
        rect_clip: Option<Frame>,
        round_clips: &[super::super::BoxShape],
        f: impl FnOnce(&mut Batch<'_>) -> Result<(), Error>,
    ) -> (super::super::Scene, usize) {
        let mut local = super::super::Stage::default();
        super::super::super::swap(&mut local);
        super::super::super::begin(rect(0., 0., 400., 200.), scale);
        let mut batch = Batch::new(super::super::DisplayList::default(), false);
        if let Some(c) = rect_clip {
            let [x, y, w, h] = placement(c);
            super::super::super::loom_clip_push(x, y, w, h);
        }
        let scale_f64 = f64::from(scale);
        for &shape in round_clips {
            let rr = loom_render::clip::RoundedRect::pixels(shape, scale_f64);
            let pts = rr.points(scale_f64);
            let [x, y, w, h] = placement(pts.frame);
            super::super::super::loom_clip_push(x, y, w, h);
            batch.clips[batch.depth] = rr;
            batch.depth += 1;
        }
        let _ = super::super::cut::take_cut_calls();
        f(&mut batch).unwrap();
        let cuts = super::super::cut::take_cut_calls();
        for _ in round_clips {
            batch.depth -= 1;
            super::super::super::loom_clip_pop();
        }
        if rect_clip.is_some() {
            super::super::super::loom_clip_pop();
        }
        let scene = super::super::super::end();
        super::super::super::swap(&mut local);
        (scene, cuts)
    }

    #[test]
    fn dust_display_list_matches_old_way_across_clips() {
        let display = make_display(400., 200.);
        let word = [Frame { x: 10., y: 10., width: 240., height: 24. }];
        let color = [0.2, 0.4, 0.8, 0.9];
        let media_specks = sample_media_specks();
        let rounded = super::super::BoxShape {
            frame: Frame { x: 0., y: 0., width: 280., height: 50. },
            radii: [16.; 4],
            smooth: false,
        };
        let rounded_media = super::super::BoxShape {
            frame: Frame { x: 0., y: 0., width: 200., height: 120. },
            radii: [18.; 4],
            smooth: false,
        };
        let inner_rounded = super::super::BoxShape {
            frame: Frame { x: 8., y: 6., width: 200., height: 42. },
            radii: [12.; 4],
            smooth: false,
        };
        let angle = 0.45f64;
        let (s, c) = angle.sin_cos();
        let turned = Affine { a: c, b: s, c: -s, d: c, tx: 40., ty: 10. };
        let partial = Some(Frame { x: 40., y: 12., width: 120., height: 30. });
        let empty_zero = Some(Frame { x: 10., y: 10., width: 0., height: 20. });
        let empty_far = Some(Frame { x: 350., y: 150., width: 20., height: 20. });

        for scale in [1.0f32, 1.25, 2.0] {
            let cases: &[(&str, Affine, Option<Frame>, &[super::super::BoxShape])] = &[
                ("rounded", Affine::IDENTITY, None, &[rounded]),
                ("nested_rounded", Affine::IDENTITY, None, &[rounded, inner_rounded]),
                ("partial_rounded", Affine::IDENTITY, partial, &[rounded]),
                ("turned", turned, None, &[rounded]),
                ("turned_partial", turned, partial, &[]),
                ("empty_zero", Affine::IDENTITY, empty_zero, &[rounded]),
                ("empty_far", Affine::IDENTITY, empty_far, &[rounded]),
                ("empty_turned", turned, empty_zero, &[]),
            ];
            for &(name, t, clip, rounds) in cases {
                let (new_scene, _) = run_on_stage(scale, clip, rounds, |b| {
                    paint(b, &display, &word, t, color, 0.85)
                });
                let (old_scene, _) = run_on_stage(scale, clip, rounds, |b| {
                    old_paint(b, &display, &word, t, color, 0.85)
                });
                let new_flat = flatten(&new_scene);
                let old_flat = flatten(&old_scene);
                assert_eq!(new_flat, old_flat, "paint {name} scale={scale}");
                if !name.starts_with("empty") {
                    assert!(!new_flat.is_empty(), "paint {name} scale={scale} empty");
                } else {
                    assert!(new_flat.is_empty(), "paint {name} scale={scale} not empty");
                }
            }

            let media_cases: &[(&str, Affine, Option<Frame>, &[super::super::BoxShape])] = &[
                ("rounded", Affine::IDENTITY, None, &[rounded_media]),
                ("partial_rounded", Affine::IDENTITY, partial, &[rounded_media]),
                ("turned", turned, None, &[rounded_media]),
                ("empty_zero", Affine::IDENTITY, empty_zero, &[rounded_media]),
                ("empty_far", Affine::IDENTITY, empty_far, &[rounded_media]),
                ("empty_turned", turned, empty_zero, &[]),
            ];
            for &(name, t, clip, rounds) in media_cases {
                let (new_scene, _) = run_on_stage(scale, clip, rounds, |b| {
                    media(b, &media_specks, t, 0.8)
                });
                let (old_scene, _) = run_on_stage(scale, clip, rounds, |b| {
                    old_media(b, &media_specks, t, 0.8)
                });
                let new_flat = flatten(&new_scene);
                let old_flat = flatten(&old_scene);
                assert_eq!(new_flat, old_flat, "media {name} scale={scale}");
                if !name.starts_with("empty") {
                    assert!(!new_flat.is_empty(), "media {name} scale={scale} empty");
                } else {
                    assert!(new_flat.is_empty(), "media {name} scale={scale} not empty");
                }
            }
        }
    }

    #[test]
    fn rounded_dust_avoids_per_speck_cuts_and_quad_items() {
        let display = make_display(400., 200.);
        let word = [Frame { x: 10., y: 10., width: 240., height: 24. }];
        let color = [0.2, 0.4, 0.8, 0.9];
        let rounded = super::super::BoxShape {
            frame: Frame { x: 0., y: 0., width: 280., height: 50. },
            radii: [16.; 4],
            smooth: false,
        };
        let (old_scene, old_cuts) = run_on_stage(1.0, None, &[rounded], |b| {
            old_paint(b, &display, &word, Affine::IDENTITY, color, 0.85)
        });
        let (new_scene, new_cuts) = run_on_stage(1.0, None, &[rounded], |b| {
            paint(b, &display, &word, Affine::IDENTITY, color, 0.85)
        });
        assert_eq!(flatten(&new_scene), flatten(&old_scene));
        assert!(old_cuts > 500, "old_cuts={old_cuts}");
        assert!(new_cuts * 5 < old_cuts, "new_cuts={new_cuts} old_cuts={old_cuts}");
        assert!(
            new_scene.items().len() * 5 < old_scene.items().len(),
            "new_items={} old_items={}",
            new_scene.items().len(),
            old_scene.items().len()
        );

        let empty = Some(Frame { x: 10., y: 10., width: 0., height: 20. });
        let (empty_scene, empty_cuts) = run_on_stage(1.0, empty, &[rounded], |b| {
            paint(b, &display, &word, Affine::IDENTITY, color, 0.85)
        });
        assert_eq!(empty_cuts, 0);
        assert!(empty_scene.items().is_empty());

        let media_specks = sample_media_specks();
        let rounded_media = super::super::BoxShape {
            frame: Frame { x: 0., y: 0., width: 200., height: 120. },
            radii: [18.; 4],
            smooth: false,
        };
        let (old_media_scene, old_media_cuts) = run_on_stage(1.0, None, &[rounded_media], |b| {
            old_media(b, &media_specks, Affine::IDENTITY, 0.8)
        });
        let (new_media_scene, new_media_cuts) = run_on_stage(1.0, None, &[rounded_media], |b| {
            media(b, &media_specks, Affine::IDENTITY, 0.8)
        });
        assert_eq!(flatten(&new_media_scene), flatten(&old_media_scene));
        assert!(old_media_cuts > 300, "old_media_cuts={old_media_cuts}");
        assert!(
            new_media_cuts * 5 < old_media_cuts,
            "new_media_cuts={new_media_cuts} old_media_cuts={old_media_cuts}"
        );
        assert!(
            new_media_scene.items().len() * 5 < old_media_scene.items().len(),
            "new_media_items={} old_media_items={}",
            new_media_scene.items().len(),
            old_media_scene.items().len()
        );
    }
}
