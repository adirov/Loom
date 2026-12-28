use super::{Fill, LoomSpeck, Scene, Shape, Surface};
use gpui::{Bounds, Pixels, point, px};
use std::ops::ControlFlow::{self, Break, Continue};

#[cfg(test)]
thread_local! {
    static PAINTED_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    None,
    Full,
    Pixels {
        left: u32,
        top: u32,
        right: u32,
        bottom: u32,
    },
}

fn differing<'a, T: PartialEq>(before: &'a [T], after: &'a [T]) -> (&'a [T], &'a [T]) {
    let prefix = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let before = &before[prefix..];
    let after = &after[prefix..];
    let suffix = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (
        &before[..before.len() - suffix],
        &after[..after.len() - suffix],
    )
}

fn has_unmeasured_shape(old: &Scene, new: &Scene) -> bool {
    old.items().iter().chain(new.items()).any(|item| {
        !matches!(
            item.shape,
            Shape::Specks(..)
                | Shape::Quad(..)
                | Shape::Shadow(..)
                | Shape::Path(..)
                | Shape::Image(..)
                | Shape::Text(..)
        )
    })
}

fn visit_specks(
    lists: &[&[LoomSpeck]],
    clip: Bounds<Pixels>,
    scale: f32,
    include: &mut impl FnMut(Bounds<Pixels>, Bounds<Pixels>) -> ControlFlow<()>,
    painted: &mut impl FnMut(Bounds<Pixels>) -> Bounds<Pixels>,
) -> ControlFlow<()> {
    if clip.is_empty() {
        return Continue(());
    }
    let clip_left = f32::from(clip.left());
    let clip_top = f32::from(clip.top());
    let clip_right = f32::from(clip.right());
    let clip_bottom = f32::from(clip.bottom());
    let pad = 1.01 / scale;
    let out_left = clip_left - pad;
    let out_top = clip_top - pad;
    let out_right = clip_right + pad;
    let out_bottom = clip_bottom + pad;
    let min_thin = 0.5 / scale;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &specks in lists {
        for speck in specks {
            let x0 = speck.x;
            let y0 = speck.y;
            let w = speck.w;
            let h = speck.h;
            let x1 = x0 + w;
            let y1 = y0 + h;
            if x0 >= clip_left
                && x1 <= clip_right
                && y0 >= clip_top
                && y1 <= clip_bottom
                && w >= min_thin
                && h >= min_thin
            {
                if x0 < min_x {
                    min_x = x0;
                }
                if y0 < min_y {
                    min_y = y0;
                }
                if x1 > max_x {
                    max_x = x1;
                }
                if y1 > max_y {
                    max_y = y1;
                }
            } else if !(x1 <= out_left
                || x0 >= out_right
                || y1 <= out_top
                || y0 >= out_bottom)
            {
                include(painted(speck.bounds()), clip)?;
            }
        }
    }
    if min_x < max_x && min_y < max_y {
        let bounds = Bounds::from_corners(
            point(
                px((min_x * scale).floor() / scale),
                px((min_y * scale).floor() / scale),
            ),
            point(
                px((max_x * scale).ceil() / scale),
                px((max_y * scale).ceil() / scale),
            ),
        );
        include(bounds, clip)?;
    }
    Continue(())
}

fn visit_changes(
    old: &Scene,
    new: &Scene,
    surface: Surface,
    mut visit: impl FnMut(Bounds<Pixels>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    if !old.cycles_alike(new) || !old.parts_alike(new) {
        return Break(());
    }
    let mut include = |bounds: Bounds<Pixels>, clip| {
        let bounds = bounds.intersect(&clip);
        if bounds.is_empty() {
            Continue(())
        } else {
            visit(bounds)
        }
    };
    let mut painted = |bounds| {
        #[cfg(test)]
        PAINTED_CALLS.set(PAINTED_CALLS.get() + 1);
        super::super::as_painted(bounds, surface.scale)
    };
    if old.stops() != new.stops() {
        for (scene, other) in [(old, new), (new, old)] {
            for item in scene.items() {
                let (Shape::Quad(_, _, fill, ..) | Shape::Path(_, fill)) = &item.shape else {
                    continue;
                };
                let Fill::Gradient { start, len, .. } = *fill else {
                    continue;
                };
                let range = start as usize..start as usize + len as usize;
                if scene.stops().get(range.clone()) == other.stops().get(range) {
                    continue;
                }
                match &item.shape {
                    Shape::Quad(bounds, ..) => include(painted(*bounds), item.clip),
                    Shape::Path(outline, _) => include(outline.area, item.clip),
                    _ => unreachable!(),
                }?
            }
        }
    }
    let (before, after) = differing(old.items(), new.items());
    if let ([a], [b]) = (before, after)
        && a.clip == b.clip
        && let (Shape::Specks(old), Shape::Specks(new)) = (&a.shape, &b.shape)
    {
        let (old, new) = differing(old, new);
        visit_specks(&[old, new], a.clip, surface.scale, &mut include, &mut painted)?;
    } else {
        for item in before.iter().chain(after) {
            match &item.shape {
                Shape::Quad(bounds, ..) => include(painted(*bounds), item.clip)?,
                Shape::Image(draw) => include(draw.bounds, item.clip)?,
                Shape::Shadow(..) | Shape::Path(..) | Shape::Text(..) => {
                    match super::super::layer::drawn(item) {
                        Some(b) => include(b, item.clip)?,
                        None => return Break(()),
                    }
                }
                Shape::Specks(values) => {
                    visit_specks(&[values], item.clip, surface.scale, &mut include, &mut painted)?;
                }
                _ => return Break(()),
            }
        }
    }
    Continue(())
}

#[cfg(feature = "capture")]
pub(super) fn any(old: &Scene, new: &Scene, surface: Surface) -> Damage {
    if old == new {
        return Damage::None;
    }
    if visit_changes(old, new, surface, |_| Break(())).is_break() || has_unmeasured_shape(old, new) {
        return Damage::Full;
    }
    Damage::None
}

pub(super) fn changed(old: &Scene, new: &Scene, surface: Surface) -> Damage {
    #[cfg(test)]
    super::DAMAGE_CHECKS.set(super::DAMAGE_CHECKS.get() + 1);
    if old == new {
        return Damage::None;
    }
    if has_unmeasured_shape(old, new) {
        return Damage::Full;
    }
    let mut region: Option<Bounds<Pixels>> = None;
    if visit_changes(old, new, surface, |bounds| {
        region = Some(region.map_or(bounds, |r| r.union(&bounds)));
        Continue(())
    }).is_break() {
        return Damage::Full;
    }
    let Some(region) = region else {
        return Damage::None;
    };
    let device = |point| f64::from(f32::from(point)) * f64::from(surface.scale);
    let low = |point| (device(point).floor() - 1.).max(0.) as u32;
    let high = |point, size: f32| {
        (device(point).ceil() + 1.).min(f64::from((size * surface.scale).ceil())) as u32
    };
    Damage::Pixels {
        left: low(region.left()),
        top: low(region.top()),
        right: high(region.right(), surface.width),
        bottom: high(region.bottom(), surface.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::{Frame as StageFrame, Item, as_painted, rect};
    use gpui::CornerCurve;
    use std::rc::Rc;

    struct Rng(u64);

    impl Rng {
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn f32(&mut self) -> f32 {
            (self.next_u64() >> 40) as f32 / ((1u32 << 24) as f32)
        }

        fn range(&mut self, low: f32, high: f32) -> f32 {
            low + self.f32() * (high - low)
        }
    }

    fn speck_item(specks: Vec<LoomSpeck>, clip: Bounds<Pixels>) -> Item {
        Item {
            clip,
            shape: Shape::Specks(specks),
            curve: CornerCurve::Circular,
        }
    }

    fn scene_with(items: Vec<Item>) -> Scene {
        Scene {
            frame: Some(Rc::new(StageFrame {
                items,
                ..Default::default()
            })),
            cursor: 0,
            time: 0.,
            parts: Vec::new(),
        }
    }

    fn reference_visit(
        old: &Scene,
        new: &Scene,
        surface: Surface,
        mut visit: impl FnMut(Bounds<Pixels>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let mut include = |bounds: Bounds<Pixels>, clip| {
            let bounds = bounds.intersect(&clip);
            if bounds.is_empty() {
                Continue(())
            } else {
                visit(bounds)
            }
        };
        let (before, after) = differing(old.items(), new.items());
        if let ([a], [b]) = (before, after)
            && a.clip == b.clip
            && let (Shape::Specks(old), Shape::Specks(new)) = (&a.shape, &b.shape)
        {
            let (old, new) = differing(old, new);
            for speck in old.iter().chain(new) {
                include(as_painted(speck.bounds(), surface.scale), a.clip)?;
            }
        } else {
            for item in before.iter().chain(after) {
                if let Shape::Specks(values) = &item.shape {
                    for speck in values {
                        include(as_painted(speck.bounds(), surface.scale), item.clip)?;
                    }
                }
            }
        }
        Continue(())
    }

    fn reference_changed(old: &Scene, new: &Scene, surface: Surface) -> Damage {
        if old == new {
            return Damage::None;
        }
        let mut region: Option<Bounds<Pixels>> = None;
        let _ = reference_visit(old, new, surface, |bounds| {
            region = Some(region.map_or(bounds, |r| r.union(&bounds)));
            Continue(())
        });
        let Some(region) = region else {
            return Damage::None;
        };
        let device = |point| f64::from(f32::from(point)) * f64::from(surface.scale);
        let low = |point| (device(point).floor() - 1.).max(0.) as u32;
        let high = |point, size: f32| {
            (device(point).ceil() + 1.).min(f64::from((size * surface.scale).ceil())) as u32
        };
        Damage::Pixels {
            left: low(region.left()),
            top: low(region.top()),
            right: high(region.right(), surface.width),
            bottom: high(region.bottom(), surface.height),
        }
    }

    #[cfg(feature = "capture")]
    fn reference_any(old: &Scene, new: &Scene, surface: Surface) -> Damage {
        if old == new {
            return Damage::None;
        }
        if reference_visit(old, new, surface, |_| Break(())).is_break() {
            Damage::Full
        } else {
            Damage::None
        }
    }

    fn assert_matches_reference(old: &Scene, new: &Scene, surface: Surface, label: &str) {
        let got = changed(old, new, surface);
        let want = reference_changed(old, new, surface);
        #[cfg(feature = "capture")]
        assert_eq!(
            any(old, new, surface),
            reference_any(old, new, surface),
            "{label}: any mismatch"
        );
        match (got, want) {
            (Damage::None, Damage::None) => {}
            (
                Damage::Pixels {
                    left: gl,
                    top: gt,
                    right: gr,
                    bottom: gb,
                },
                Damage::Pixels {
                    left: wl,
                    top: wt,
                    right: wr,
                    bottom: wb,
                },
            ) => {
                assert!(
                    wl.saturating_sub(gl) <= 2 && gl <= wl + 1,
                    "{label}: left got={gl} want={wl} got={got:?} want={want:?}"
                );
                assert!(
                    wt.saturating_sub(gt) <= 2 && gt <= wt + 1,
                    "{label}: top got={gt} want={wt} got={got:?} want={want:?}"
                );
                assert!(
                    gr.saturating_sub(wr) <= 2 && gr + 1 >= wr,
                    "{label}: right got={gr} want={wr} got={got:?} want={want:?}"
                );
                assert!(
                    gb.saturating_sub(wb) <= 2 && gb + 1 >= wb,
                    "{label}: bottom got={gb} want={wb} got={got:?} want={want:?}"
                );
                let max_w = (surface.width * surface.scale).ceil() as u32;
                let max_h = (surface.height * surface.scale).ceil() as u32;
                let _ = reference_visit(old, new, surface, |bounds| {
                    let pl = (f64::from(f32::from(bounds.left())) * f64::from(surface.scale))
                        .floor()
                        .max(0.) as u32;
                    let pt = (f64::from(f32::from(bounds.top())) * f64::from(surface.scale))
                        .floor()
                        .max(0.) as u32;
                    let pr = (f64::from(f32::from(bounds.right())) * f64::from(surface.scale))
                        .ceil()
                        .max(0.)
                        .min(f64::from(max_w)) as u32;
                    let pb = (f64::from(f32::from(bounds.bottom())) * f64::from(surface.scale))
                        .ceil()
                        .max(0.)
                        .min(f64::from(max_h)) as u32;
                    assert!(
                        gl <= pl && gt <= pt && gr >= pr && gb >= pb,
                        "{label}: speck [{pl},{pt},{pr},{pb}] outside {got:?}"
                    );
                    Continue(())
                });
            }
            _ => panic!("{label}: got={got:?} want={want:?}"),
        }
    }

    fn random_speck(rng: &mut Rng, scale: f32, spread: Bounds<Pixels>) -> LoomSpeck {
        let x0 = f32::from(spread.left());
        let y0 = f32::from(spread.top());
        let x1 = f32::from(spread.right());
        let y1 = f32::from(spread.bottom());
        let kind = rng.next_u64() % 5;
        let (w, h) = match kind {
            0 => (rng.range(0.49 / scale, 0.99 / scale), rng.range(0.49 / scale, 0.99 / scale)),
            1 => (0.5 / scale, 0.5 / scale),
            2 => (rng.range(0.0, 0.49 / scale), rng.range(0.49 / scale, 2.0)),
            3 => (10. / 9., 10. / 9.),
            _ => (rng.range(0.5, 4.0), rng.range(0.5, 4.0)),
        };
        let x = if rng.next_u64() % 4 == 0 {
            let cell = rng.range(x0 * scale, x1 * scale).floor();
            let offset = if rng.next_u64() % 2 == 0 {
                0.5 + rng.range(-0.05, 0.05)
            } else {
                rng.range(-0.05, 0.05)
            };
            (cell + offset) / scale
        } else {
            rng.range(x0, x1)
        };
        let y = rng.range(y0, y1);
        LoomSpeck {
            x,
            y,
            w,
            h,
            color: (rng.next_u64() as u32) | 0xff,
        }
    }

    #[test]
    fn speck_damage_contains_every_painted_speck_and_stays_within_two_device_pixels() {
        let mut rng = Rng(0x5eed_1234_9876_abcd);
        for scale in [1., 1.25, 1.5, 2.] {
            let surface = Surface {
                width: 200.,
                height: 160.,
                scale,
                effects: false,
            };
            let full = rect(0., 0., 200., 160.);
            let clips = [
                full,
                rect(24., 18., 80., 64.),
                rect(23.4, 17.6, 81.2, 63.3),
                rect(50., 40., 0.5, 30.),
            ];
            let spread = rect(-10., -10., 220., 180.);
            for (ci, clip) in clips.into_iter().enumerate() {
                for trial in 0..40 {
                    let n_old = (rng.next_u64() % 64) as usize;
                    let n_new = (rng.next_u64() % 64) as usize;
                    let old_specks: Vec<_> = (0..n_old)
                        .map(|_| random_speck(&mut rng, scale, spread))
                        .collect();
                    let new_specks: Vec<_> = (0..n_new)
                        .map(|_| random_speck(&mut rng, scale, spread))
                        .collect();
                    let old = scene_with(vec![speck_item(old_specks, clip)]);
                    let new = scene_with(vec![speck_item(new_specks, clip)]);
                    assert_matches_reference(
                        &old,
                        &new,
                        surface,
                        &format!("single scale={scale} clip={ci} trial={trial}"),
                    );
                }
                for trial in 0..20 {
                    let make_items = |rng: &mut Rng| {
                        let batches = 1 + (rng.next_u64() % 4) as usize;
                        (0..batches)
                            .map(|b| {
                                let count = (rng.next_u64() % 32) as usize;
                                let list = (0..count)
                                    .map(|_| random_speck(rng, scale, spread))
                                    .collect();
                                let item_clip = if b % 2 == 0 { clip } else { full };
                                speck_item(list, item_clip)
                            })
                            .collect()
                    };
                    let old = scene_with(make_items(&mut rng));
                    let new = scene_with(make_items(&mut rng));
                    assert_matches_reference(
                        &old,
                        &new,
                        surface,
                        &format!("multi scale={scale} clip={ci} trial={trial}"),
                    );
                }
            }
        }
    }

    #[test]
    fn speck_damage_handles_empty_single_and_different_lengths() {
        for scale in [1., 1.25, 1.5, 2.] {
            let surface = Surface {
                width: 120.,
                height: 90.,
                scale,
                effects: false,
            };
            let full = rect(0., 0., 120., 90.);
            let clip = rect(20., 20., 60., 40.);
            let empty = scene_with(vec![speck_item(Vec::new(), full)]);
            assert_matches_reference(&empty, &empty, surface, &format!("empty {scale}"));

            let thin_left = LoomSpeck {
                x: 9.55 / scale,
                y: 12.55 / scale,
                w: 0.5 / scale,
                h: 0.5 / scale,
                color: 0xffffffff,
            };
            let thin_right = LoomSpeck {
                x: 40. / scale,
                y: 30. / scale,
                w: 0.5 / scale,
                h: 0.5 / scale,
                color: 0xffffffff,
            };
            let one_a = scene_with(vec![speck_item(vec![thin_left], full)]);
            let one_b = scene_with(vec![speck_item(vec![thin_right], full)]);
            assert_matches_reference(&empty, &one_a, surface, &format!("empty->one {scale}"));
            assert_matches_reference(&one_a, &empty, surface, &format!("one->empty {scale}"));
            assert_matches_reference(&one_a, &one_b, surface, &format!("one->one {scale}"));

            let combined = scene_with(vec![speck_item(vec![thin_left, thin_right], full)]);
            assert_matches_reference(&one_a, &combined, surface, &format!("diff-len {scale}"));

            let left_outside = LoomSpeck {
                x: 2.,
                y: 30.,
                w: 3.,
                h: 3.,
                color: 0xffffffff,
            };
            let right_outside = LoomSpeck {
                x: 95.,
                y: 30.,
                w: 3.,
                h: 3.,
                color: 0xffffffff,
            };
            let outside_a = scene_with(vec![speck_item(vec![left_outside, right_outside], clip)]);
            let outside_b = scene_with(vec![speck_item(
                vec![
                    LoomSpeck { x: 4., ..left_outside },
                    LoomSpeck { x: 98., ..right_outside },
                ],
                clip,
            )]);
            assert_eq!(changed(&outside_a, &outside_b, surface), Damage::None);
            #[cfg(feature = "capture")]
            assert_eq!(any(&outside_a, &outside_b, surface), Damage::None);

            let mut shared_old: Vec<_> = (0..16)
                .map(|i| LoomSpeck {
                    x: 10. + i as f32 * 5.,
                    y: 25.,
                    w: 1.2,
                    h: 1.2,
                    color: 0xffffffff,
                })
                .collect();
            let mut shared_new = shared_old.clone();
            shared_new[7].x += 3.;
            shared_old.push(thin_right);
            assert_matches_reference(
                &scene_with(vec![speck_item(shared_old, full)]),
                &scene_with(vec![speck_item(shared_new, full)]),
                surface,
                &format!("prefix-diff-len {scale}"),
            );
        }
    }

    #[test]
    fn speck_damage_avoids_per_speck_as_painted() {
        let surface = Surface {
            width: 300.,
            height: 200.,
            scale: 1.5,
            effects: false,
        };
        let clip = rect(0., 0., 300., 200.);
        let make = |shift: f32| -> Vec<LoomSpeck> {
            (0..256)
                .map(|i| LoomSpeck {
                    x: 10. + (i % 32) as f32 * 6. + shift,
                    y: 10. + (i / 32) as f32 * 12. + shift,
                    w: 10. / 9.,
                    h: 10. / 9.,
                    color: 0xffffffff,
                })
                .collect()
        };

        let single_old = scene_with(vec![speck_item(make(0.), clip)]);
        let single_new = scene_with(vec![speck_item(make(1.5), clip)]);
        PAINTED_CALLS.set(0);
        assert!(matches!(
            changed(&single_old, &single_new, surface),
            Damage::Pixels { .. }
        ));
        assert!(
            PAINTED_CALLS.get() <= 2,
            "single batch called as_painted {} times",
            PAINTED_CALLS.get()
        );

        let multi_old = scene_with(vec![
            speck_item(make(0.), clip),
            speck_item(make(2.), clip),
        ]);
        let multi_new = scene_with(vec![
            speck_item(make(1.5), clip),
            speck_item(make(3.5), clip),
        ]);
        PAINTED_CALLS.set(0);
        assert!(matches!(
            changed(&multi_old, &multi_new, surface),
            Damage::Pixels { .. }
        ));
        assert!(
            PAINTED_CALLS.get() <= 4,
            "multi batch called as_painted {} times",
            PAINTED_CALLS.get()
        );
    }
}
