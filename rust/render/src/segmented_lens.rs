use super::*;
use loom_glass::{
    Point,
    builder::Mask,
    lens::SegmentedLens,
    segmented::Segmented,
    segments::{SegmentSize, SegmentedLayout},
};
use loom_runtime::{controls::widgets::SegmentSelection, display::SegmentTitles};

pub struct Coverage {
    pub pixels: Vec<u8>,
    pub bounds: [i32; 4],
}

pub fn has_segment_size(titles: &SegmentTitles) -> bool {
    titles
        .glass
        .as_deref()
        .and_then(SegmentSize::from_name)
        .is_some()
}

#[allow(clippy::too_many_arguments)]
pub fn segment_program(
    titles: &SegmentTitles,
    frame: Frame,
    viewport: Frame,
    scale: f64,
    zoom: f64,
    dark: bool,
    active: bool,
    label: impl FnMut(&str, f32, [f32; 2], bool, bool) -> Option<(f32, Option<Coverage>)>,
) -> Option<Vec<u8>> {
    segment_program_with_slots(titles, frame, viewport, (scale, zoom), dark, active, label).map(|(bytes, _)| bytes)
}

pub fn segment_program_with_slots(
    titles: &SegmentTitles,
    frame: Frame,
    viewport: Frame,
    (scale, zoom): (f64, f64),
    dark: bool,
    active: bool,
    mut label: impl FnMut(&str, f32, [f32; 2], bool, bool) -> Option<(f32, Option<Coverage>)>,
) -> Option<(Vec<u8>, impl Iterator<Item = Frame>)> {
    let size = SegmentSize::from_name(titles.glass.as_deref()?)?;
    let selected = SegmentSelection::nearest_index(titles.value, titles.labels.len())?;
    let canvas = Size::new(viewport.width / zoom, viewport.height / zoom);
    if !scale.is_finite()
        || scale <= 0.
        || !zoom.is_finite()
        || zoom <= 1e-3
        || ![viewport.width, viewport.height]
            .into_iter()
            .all(|v| v.is_finite() && v >= 1. && v * scale <= 32768.)
        || ![canvas.width, canvas.height]
            .into_iter()
            .all(|v| v.is_finite() && v >= 1.)
        || !loom_glass::sdf::usable(&[
            frame.x,
            frame.y,
            frame.x + frame.width,
            frame.y + frame.height,
        ])
    {
        return None;
    }
    let font = SegmentedLayout::FONT_SIZE as f32;
    let mut advances = Vec::with_capacity(titles.labels.len());
    for text in &titles.labels {
        let advance = label(text, font, [0., 0.], false, false)?.0;
        if !advance.is_finite() || advance < 0. {
            return None;
        }
        advances.push(f64::from(advance));
    }
    let layout = SegmentedLayout::new(&advances, size);
    let left = ((frame.width - layout.control_size.width) / 2.).round();
    let top = ((frame.height - layout.control_size.height) / 2.).round();
    let origin = Point::new(frame.x + left, frame.y + top);
    let state = SegmentedLens::new(layout.clone(), selected).state(0.);
    let control = Segmented {
        layout,
        state,
        dark,
        key: active,
        origin,
    };
    let (plan, _) = control.plan(canvas, scale, zoom, 2.2)?;
    let mut builder = Builder::new(ProgramFrame::window(plan.root_pixels));
    let mut masks = Vec::with_capacity(titles.labels.len());
    for (i, text) in titles.labels.iter().enumerate() {
        let rect = control.layout.label_text_box(i);
        let point = [
            (origin.x + rect.x + 1.) as f32,
            (origin.y + rect.y + 10.75) as f32,
        ];
        let coverage = label(text, font, point, dark, true)?.1;
        let Some(Coverage {
            pixels,
            bounds: [x, y, w, h],
        }) = coverage
        else {
            masks.push(None);
            continue;
        };
        if w < 1 || h < 1 || (w as usize).checked_mul(h as usize)? != pixels.len() {
            return None;
        }
        masks.push(Some(Mask {
            coverage: pixels,
            width: w.into(),
            height: h.into(),
            rect: Rect::new(
                f64::from(x) / scale,
                f64::from(y) / scale,
                f64::from(w) / scale,
                f64::from(h) / scale,
            ),
        }));
    }
    if !builder.segmented(&control, &plan, &masks) {
        return None;
    }
    let mut bytes = Vec::new();
    if !builder.finish()?.encode_into(&mut bytes) {
        return None;
    }
    let slots = control.layout.pill_frames.into_iter().map(move |pill| Frame {
        x: left + pill.x,
        y: top + pill.y,
        width: pill.width,
        height: pill.height,
    });
    Some((bytes, slots))
}

#[test]
fn segmented_lens_needs_a_known_size_and_complete_mask_rows() {
    let viewport = Frame {
        x: 0.,
        y: 0.,
        width: 400.,
        height: 700.,
    };
    let frame = Frame {
        x: 130.,
        y: 280.,
        width: 300.,
        height: 40.,
    };
    let run = |name: &str, scale, zoom, count| {
        let titles = SegmentTitles {
            labels: vec!["One".into(), "Two".into(), "Three".into()],
            glass: Some(name.into()),
            ..Default::default()
        };
        segment_program(
            &titles,
            frame,
            viewport,
            scale,
            zoom,
            false,
            true,
            |_, font, _, _, read| {
                assert_eq!(font, 13.);
                Some((
                    40.,
                    read.then(|| Coverage {
                        pixels: vec![255; count],
                        bounds: [0, 0, 2, 2],
                    }),
                ))
            },
        )
    };
    assert!(run("xl", 1., 1., 4).is_some());
    assert!(run("regular", 2., 1., 4).is_some());
    assert!(run("unknown", 1., 1., 4).is_none());
    assert!(run("xl", f64::INFINITY, 1., 4).is_none());
    assert!(run("xl", 1., 0., 4).is_none());
    assert!(run("xl", 2., 1., 3).is_none());
}
