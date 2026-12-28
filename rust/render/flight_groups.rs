use super::super::TableRange;
use super::{Affine, Batch, Error, RuntimeFrame, host, plain_layers};
use loom_render::runtime::FlightGroup;

pub(super) fn paint(
    batch: &mut Batch<'_>,
    frame: RuntimeFrame<'_>,
    range: TableRange,
    alpha: f64,
    parent: Option<Affine>,
) -> Result<(), Error> {
    let groups = frame.display.flight_groups();
    if groups.is_empty() {
        return plain_layers(batch, frame, range, alpha, parent);
    }
    let count = range.start.checked_add(range.count).ok_or(Error::Index)?;
    let mut emit = |a, b, opacity, transform| {
        plain_layers(
            batch,
            frame,
            TableRange {
                start: a,
                count: b - a,
            },
            opacity,
            transform,
        )
    };
    draw(
        groups,
        0..groups.len(),
        range.start..count,
        alpha,
        parent,
        &mut emit,
    )
}

fn draw(
    groups: &[FlightGroup],
    indices: std::ops::Range<usize>,
    range: std::ops::Range<u32>,
    alpha: f64,
    parent: Option<Affine>,
    emit: &mut impl FnMut(u32, u32, f64, Option<Affine>) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut index = indices.start;
    let mut from = range.start;
    while index < indices.end && from < range.end {
        let group = groups[index];
        if group.start >= range.end {
            break;
        }
        let last = range.end.min(group.start + group.count);
        if from < group.start {
            emit(from, group.start, alpha, parent)?;
        }
        let first = from.max(group.start);
        if first < last && group.opacity > 0.001 {
            let t = group.transform;
            let local = Affine {
                a: t.a,
                b: t.b,
                c: t.c,
                d: t.d,
                tx: t.tx,
                ty: t.ty,
            };
            let transform = if local == Affine::IDENTITY {
                parent
            } else {
                Some(parent.map_or(local, |p| local.then(p)))
            };
            if group.blur > 0. {
                host::soft::loom_blur_begin();
            }
            let result = draw(
                groups,
                index + 1..group.next,
                first..last,
                alpha * group.opacity,
                transform,
                emit,
            );
            if group.blur > 0. {
                host::soft::loom_blur_end(group.blur as f32);
            }
            result?;
        }
        from = from.max(last);
        index = group.next;
    }
    if from < range.end {
        emit(from, range.end, alpha, parent)?;
    }
    Ok(())
}

impl Batch<'_> {
    pub(crate) fn direct_translation(
        &self,
        transform: Affine,
        children: &[super::Command],
        opacity: f64,
    ) -> bool {
        let translation = |t: Affine| t.a == 1. && t.b == 0. && t.c == 0. && t.d == 1.;
        if opacity != 1. || !translation(transform) {
            return false;
        }
        let scale = super::stage(|stage| f64::from(stage.scale));
        let aligned = (transform.tx * scale).fract() == 0. && (transform.ty * scale).fract() == 0.;
        children.iter().all(|c| match c {
            super::Command::Quad(_) | super::Command::Shadow(_) => aligned,
            super::Command::Path(_) => true,
            super::Command::Group { layer, .. } => match self.list.layers.get(*layer as usize) {
                Some(super::super::Layer::Transform(t) | super::super::Layer::Place(t)) => translation(*t),
                Some(super::super::Layer::Clip(_)) => aligned,
                _ => false,
            },
            _ => false,
        })
    }
}

#[cfg(all(test, feature = "capture"))]
#[path = "translation_tests.rs"]
mod translation_tests;
