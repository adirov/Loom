use super::{Words, geometry};
use crate::{DONE, LoomBridgeAnswer, keep};
use loom_glass::{
    Rect, Size,
    field_passes::{self, FieldImage, FieldPass, FieldPasses, FieldSoften, FieldUnion},
    plan::GroupLayout,
    sdf::{self, Step},
};

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(crate) struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl From<Rect> for Bounds {
    fn from(r: Rect) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

impl From<Bounds> for Rect {
    fn from(r: Bounds) -> Self {
        Self::new(r.x, r.y, r.width, r.height)
    }
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Margin {
    x: f64,
    margin: f64,
}

pub(crate) fn margin(dark: bool, index: usize) -> Margin {
    let table = if dark {
        &sdf::DARK_MARGIN_TABLE[..]
    } else {
        &sdf::MARGIN_TABLE[..]
    };
    let (x, margin) = table.get(index).copied().unwrap_or_default();
    Margin { x, margin }
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Pixels {
    width: usize,
    height: usize,
}

pub(crate) fn pixels(width: f64, height: f64, scale: f64) -> Pixels {
    let (width, height) = sdf::pixel_size(width, height, scale).unwrap_or_default();
    Pixels { width, height }
}

pub(crate) fn path(words: &[u64]) -> Option<Vec<Step>> {
    let mut reader = Words { words, pixels: &[] };
    let steps = geometry::path(&mut reader)?;
    reader.words.is_empty().then_some(steps)
}

pub(crate) fn exact(steps: &[Step], width: i64, height: i64) -> bool {
    field_passes::exact_segments(steps, width, height).is_some()
}

pub(crate) struct Segments(pub(crate) Vec<f32>);

pub(crate) fn segments(words: &[u64], tolerance: f64, limit: usize) -> LoomBridgeAnswer {
    keep(
        |v: &Segments| v.0.len(),
        || {
            if limit > isize::MAX as usize / (4 * size_of::<f32>()) {
                return None;
            }
            sdf::segments(&path(words)?, tolerance, limit).map(Segments)
        },
    )
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(crate) struct Stage {
    jump: i64,
    parameters: [f32; 3],
    kind: u8,
    source: u8,
    target: u8,
}

fn image(id: FieldImage) -> u8 {
    match id {
        FieldImage::Distance => 0,
        FieldImage::Seeds => 1,
        FieldImage::SpareSeeds => 2,
        FieldImage::Across => 3,
        FieldImage::Blurred => 4,
    }
}

pub(crate) fn schedule(
    words: &[u64],
    width: i64,
    height: i64,
    out: &mut [Stage],
) -> Option<LoomBridgeAnswer> {
    let plan = FieldPasses::new(&path(words)?, width, height);
    if out.len() < plan.images.len() + plan.passes.len() {
        return None;
    }
    let mut slots = out.iter_mut();
    for &id in plan.images {
        *slots.next()? = Stage {
            kind: 1,
            target: image(id),
            ..Stage::default()
        };
    }
    let mut exact = None;
    for pass in plan.passes {
        let stage = slots.next()?;
        *stage = match pass {
            FieldPass::Exact(values) => {
                exact = Some(Segments(values));
                Stage {
                    kind: 2,
                    ..Stage::default()
                }
            }
            FieldPass::Edges { into } => Stage {
                kind: 3,
                target: image(into),
                ..Stage::default()
            },
            FieldPass::Jump { jump, from, into } => Stage {
                kind: 4,
                jump,
                source: image(from),
                target: image(into),
                ..Stage::default()
            },
            FieldPass::Nearest { from } => Stage {
                kind: 5,
                source: image(from),
                ..Stage::default()
            },
            FieldPass::Blur {
                parameters,
                from,
                into,
            } => Stage {
                kind: 6,
                parameters,
                source: image(from),
                target: image(into),
                ..Stage::default()
            },
            FieldPass::Gradients => Stage {
                kind: 7,
                ..Stage::default()
            },
        };
    }
    Some(match exact {
        Some(values) => keep(|v: &Segments| v.0.len(), || Some(values)),
        None => LoomBridgeAnswer::empty(DONE),
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Blur {
    sigma: f32,
    stride: f32,
}

pub(crate) fn blur(blur: f64, scale: f64) -> Blur {
    FieldSoften::new(blur, scale).map_or_else(Blur::default, |v| Blur {
        sigma: v.sigma,
        stride: v.stride,
    })
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Layout {
    rect: Bounds,
    clamp: f64,
}

pub(crate) fn layout(
    boxes: &[Bounds],
    spacing: f64,
    dark: bool,
    out: &mut [Bounds],
) -> Option<Layout> {
    if boxes.len() != out.len() {
        return None;
    }
    let boxes: Vec<_> = boxes.iter().copied().map(Rect::from).collect();
    let group = GroupLayout::new(&boxes, spacing, dark);
    for (dst, rect) in out.iter_mut().zip(group.rects) {
        *dst = rect.into();
    }
    Some(Layout {
        rect: group.rect.into(),
        clamp: group.clamp,
    })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Member {
    rect: Bounds,
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Part {
    width: usize,
    height: usize,
    from: usize,
    into: usize,
    parameters: [f32; 4],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Union {
    width: usize,
    height: usize,
    depth: f64,
}

pub(crate) fn union(
    members: &[Member],
    rect: Bounds,
    smoothness: f64,
    clamp: f64,
    scale: f64,
    parts: &mut [Part],
) -> Option<Union> {
    if parts.len() != members.len() {
        return None;
    }
    let members: Vec<_> = members
        .iter()
        .map(|m| (m.rect.into(), Size::new(m.width, m.height)))
        .collect();
    let union = FieldUnion::new(&members, rect.into(), smoothness, clamp, scale)?;
    for (dst, p) in parts.iter_mut().zip(union.parts) {
        *dst = Part {
            width: p.width,
            height: p.height,
            from: p.from,
            into: p.into,
            parameters: p.parameters,
        };
    }
    Some(Union {
        width: union.width,
        height: union.height,
        depth: union.depth,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{REFUSED, find, free};

    fn triangle() -> Vec<u64> {
        vec![
            4,
            0,
            0,
            0,
            1,
            4f64.to_bits(),
            0,
            1,
            4f64.to_bits(),
            3f64.to_bits(),
            4,
        ]
    }

    #[test]
    fn exact_field_keeps_only_the_closed_segments_until_read() {
        let path = triangle();
        let mut stages = [Stage::default(); 7];
        let answer = schedule(&path, 64, 48, &mut stages).unwrap();
        assert_eq!(answer.state, DONE);
        assert_eq!(answer.length, 12);
        assert_eq!(stages.map(|s| s.kind), [1, 1, 1, 2, 6, 6, 7]);
        assert_eq!(stages[4].parameters, [1., 0., 3.2]);
        assert_eq!(stages[5].parameters, [0., 1., 3.2]);
        let values = [0., 0., 4., 0., 4., 0., 4., 3., 4., 3., 0., 0.];
        assert_eq!(find::<Segments>(answer.id).unwrap().0, values);
        assert!(free(answer.id));
        assert!(find::<Segments>(answer.id).is_none());
        let direct = segments(&path, 0.02, 2048);
        assert_eq!(find::<Segments>(direct.id).unwrap().0, values);
        assert!(free(direct.id));
    }

    #[test]
    fn rejected_buffers_and_bad_paths_do_not_produce_a_partial_plan() {
        let mut data = triangle();
        let mut stages = [Stage::default(); 7];
        assert!(schedule(&data, 64, 48, &mut stages[..6]).is_none());
        for n in 0..data.len() {
            assert!(schedule(&data[..n], 64, 48, &mut stages).is_none());
        }
        assert_eq!(segments(&data, 0.02, 2).state, REFUSED);
        assert_eq!(segments(&data, 0.02, usize::MAX).state, REFUSED);
        data.push(0);
        assert!(path(&data).is_none());
        data.pop();
        data[1] = 5;
        assert!(path(&data).is_none());
        assert!(stages.iter().all(|s| s.kind == 0));
    }

    #[test]
    fn flood_switches_images_at_each_jump_and_leaves_no_handle() {
        let mut stages = [Stage::default(); 74];
        let answer = schedule(&[0], 9, 6, &mut stages).unwrap();
        assert_eq!((answer.state, answer.id, answer.length), (DONE, 0, 0));
        let jumps: Vec<_> = stages
            .iter()
            .filter(|s| s.kind == 4)
            .map(|s| (s.jump, s.source, s.target))
            .collect();
        assert_eq!(jumps, [(8, 1, 2), (4, 2, 1), (2, 1, 2), (1, 2, 1)]);
        assert_eq!((stages[10].kind, stages[10].source), (5, 1));
        assert!(schedule(&[0], i64::MAX, 1, &mut stages).is_some());
        assert_eq!(stages[72].kind, 7);
    }

    #[test]
    fn grouped_rects_and_union_use_each_members_shape_and_origin() {
        let boxes = [
            Rect::new(0., 0., 80., 40.).into(),
            Rect::new(85., 10., 50., 30.).into(),
        ];
        let mut rects = [Bounds::default(); 2];
        assert!(layout(&boxes, 16., false, &mut rects[..1]).is_none());
        let group = layout(&boxes, 16., false, &mut rects).unwrap();
        assert_eq!(group.clamp, 20.);
        assert_eq!(Rect::from(group.rect), Rect::new(-16., -16., 167., 72.));
        let members = std::array::from_fn::<_, 2, _>(|i| Member {
            rect: rects[i],
            width: boxes[i].width,
            height: boxes[i].height,
        });
        let mut parts = [Part {
            width: 0,
            height: 0,
            from: 0,
            into: 0,
            parameters: [0.; 4],
        }; 2];
        assert!(union(&members, group.rect, 16., group.clamp, 2., &mut parts[..1]).is_none());
        let plan = union(&members, group.rect, 16., group.clamp, 2., &mut parts).unwrap();
        assert_eq!((plan.width, plan.height, plan.depth), (334, 144, 15.));
        assert_eq!(parts[1].parameters, [170., 0., 16., 20.]);
        assert_eq!(parts.map(|p| (p.from, p.into)), [(0, 1), (1, 0)]);
    }
}
