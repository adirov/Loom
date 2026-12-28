use super::{Fill, Scene, Shape, Surface};
use gpui::{Bounds, Pixels};
use std::ops::ControlFlow::{self, Break, Continue};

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
    let painted = |bounds| super::super::as_painted(bounds, surface.scale);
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
        for speck in old.iter().chain(new) {
            include(painted(speck.bounds()), a.clip)?;
        }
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
                    for speck in values {
                        include(painted(speck.bounds()), item.clip)?;
                    }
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
