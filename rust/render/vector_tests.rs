use super::*;
use loom_render::{
    bindings::{Content, Instance, Prepared},
    vector::{VectorClip, VectorDrawing, VectorLimits, VectorNode, VectorPaint, VectorPicture},
};

struct Artwork(VectorPicture<'static>);

impl Bindings for Artwork {
    fn vector_source(&self, _: &DisplayLayer) -> Option<(&[VectorPicture<'_>], Trust)> {
        Some((std::slice::from_ref(&self.0), Trust::App))
    }
}

fn vector_image(presenter: &mut Presenter, artwork: &Artwork, revision: Revision) -> std::sync::Arc<gpui::RenderImage> {
    let frame = Frame { x: 0., y: 0., width: 8., height: 8. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let surface = Surface { width: 8., height: 8., scale: 1., effects: true };
    presenter.update(surface, revision, RuntimeFrame { display: &display, resources: artwork }).unwrap();
    let [item] = presenter.scene.as_ref().unwrap().items() else { panic!("expected one composited vector") };
    let Shape::Image(draw) = &item.shape else { panic!("expected a vector picture") };
    draw.data.clone()
}

fn vector_pixels(source: VectorPicture<'static>) -> Vec<u8> {
    let revision = Revision { session: 1, resources: 1, display: 1 };
    vector_image(&mut Presenter::default(), &Artwork(source), revision).as_bytes(0).unwrap().to_vec()
}

fn overlapping_fills() -> VectorPicture<'static> {
    let group = |opacity| VectorNode { is_group: true, end: 4, opacity, ..Default::default() };
    let fill = |end, point_start, color, fill_opacity| VectorNode {
        end, verb_count: 5, point_start, fill: VectorPaint::Color(color), fill_opacity, ..Default::default()
    };
    let mut source = VectorPicture {
        view_box: [0., 0., 8., 8.],
        verbs: vec![0, 1, 1, 1, 4].into(),
        nodes: vec![group(0.6), group(0.7), fill(3, 0, 0xff0000ff, 1.), fill(4, 8, 0x0000ffff, 0.8)].into(),
        ..Default::default()
    };
    for p in [0., 0., 6., 0., 6., 8., 0., 8., 2., 0., 8., 0., 8., 8., 2., 8.] {
        source.points.push(p);
    }
    source
}

#[test]
fn vector_picture_reuses_pixels_until_the_resource_changes_in_place() {
    let mut presenter = Presenter::default();
    let mut art = Artwork(overlapping_fills());
    let mut revision = Revision { session: 1, display: 1, resources: 1 };
    let first = vector_image(&mut presenter, &art, revision);
    revision.display += 1;
    let same = vector_image(&mut presenter, &art, revision);
    assert!(std::sync::Arc::ptr_eq(&first, &same));
    let address = art.0.nodes.as_ptr();
    art.0.nodes.to_mut()[2].fill = VectorPaint::Color(0x00ff00ff);
    assert_eq!(art.0.nodes.as_ptr(), address);
    revision.resources += 1;
    let changed = vector_image(&mut presenter, &art, revision);
    assert_eq!(&first.as_bytes(0).unwrap()[..4], &[0, 0, 107, 107]);
    assert_eq!(&changed.as_bytes(0).unwrap()[..4], &[0, 107, 0, 107]);
}

#[test]
fn vector_picture_fades_the_overlap_once_per_group() {
    let pixels = vector_pixels(overlapping_fills());
    assert_eq!(&pixels[0..4], &[0, 0, 107, 107]);
    assert_eq!(&pixels[16..20], &[86, 0, 22, 107]);
    assert_eq!(&pixels[28..32], &[86, 0, 0, 86]);
}

#[test]
fn vector_picture_clips_a_filled_path_before_painting_its_sibling() {
    let mut source = VectorPicture {
        view_box: [0., 0., 8., 8.],
        verbs: vec![0, 1, 1, 4, 0, 1, 1, 1, 4, 0, 1, 1, 1, 4].into(),
        nodes: vec![
            VectorNode { end: 1, verb_count: 4, clip: 0, ..Default::default() },
            VectorNode { end: 2, verb_count: 4, transform: 0, ..Default::default() },
        ].into(),
        clips: vec![VectorClip { start: 0, end: 1, transform: -1, is_user_space: true }].into(),
        clip_nodes: vec![VectorNode {
            end: 1, verb_start: 4, verb_count: 10, point_start: 6, is_even_odd: true, ..Default::default()
        }].into(),
        ..Default::default()
    };
    for p in [0., 0., 8., 0., 0., 8., 0., 0., 8., 0., 8., 8., 0., 8., 2., 2., 6., 2., 6., 6., 2., 6.] {
        source.points.push(p);
    }
    for p in [0.25, 0., 0., 0.25, 3., 3.] {
        source.transforms.push(p);
    }
    let pixels = vector_pixels(source);
    let alpha = |x: usize, y: usize| pixels[4 * (y * 8 + x) + 3];
    assert_eq!([alpha(1, 1), alpha(2, 2), alpha(3, 3), alpha(6, 6)], [255, 0, 255, 0]);
}

#[test]
fn vector_picture_applies_blur_and_drop_shadow_effects_with_margin() {
    use loom_render::vector::{VectorEffect, VectorShadow};

    let mut source = VectorPicture {
        view_box: [0., 0., 16., 16.],
        verbs: vec![0, 1, 1, 1, 4].into(),
        nodes: vec![
            VectorNode { is_group: true, end: 2, effect: 0, ..Default::default() },
            VectorNode {
                end: 2,
                verb_count: 5,
                fill: VectorPaint::Color(0xff0000ff),
                ..Default::default()
            },
        ]
        .into(),
        effects: vec![VectorEffect {
            blur: 0.,
            is_linear: false,
            draws_source: true,
            shadows: vec![VectorShadow {
                dx: 4.,
                dy: 0.,
                blur: 0.,
                color: 0x0000ffff,
                ..Default::default()
            }],
        }]
        .into(),
        ..Default::default()
    };
    for p in [2., 4., 6., 4., 6., 12., 2., 12.] {
        source.points.push(p);
    }
    let frame = Frame { x: 0., y: 0., width: 16., height: 16. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let surface = Surface { width: 16., height: 16., scale: 1., effects: true };
    let mut presenter = Presenter::default();
    let revision = Revision { session: 10, resources: 1, display: 1 };
    presenter.update(surface, revision, RuntimeFrame { display: &display, resources: &Artwork(source) }).unwrap();
    let [item] = presenter.scene.as_ref().unwrap().items() else { panic!("expected one composited vector") };
    let Shape::Image(draw) = &item.shape else { panic!("expected a vector picture") };
    let size = draw.data.size(0);
    let w = size.width.0 as usize;
    let margin = (w - 16) / 2;
    let bytes = draw.data.as_bytes(0).unwrap();
    let at = |x: usize, y: usize| {
        let off = 4 * ((y + margin) * w + (x + margin));
        [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]
    };
    assert_eq!(at(4, 8), [0, 0, 255, 255]);
    assert_eq!(at(8, 8), [255, 0, 0, 255]);
    assert_eq!(at(13, 8), [0, 0, 0, 0]);
}

#[test]
fn vector_picture_renders_radial_and_tinted_alpha_gradients() {
    use loom_render::vector::VectorGradient;

    let mut source = VectorPicture {
        view_box: [0., 0., 17., 17.],
        verbs: vec![0, 1, 1, 1, 4].into(),
        nodes: vec![VectorNode {
            end: 1,
            verb_count: 5,
            fill: VectorPaint::Gradient(0),
            ..Default::default()
        }]
        .into(),
        gradients: vec![VectorGradient {
            is_radial: true,
            is_user_space: false,
            spread: 0,
            transform: -1,
            coordinates: [0.5, 0.5, 0.5, 0.5, 0.5, 0.],
            stops: vec![(0., 0xff0000ff), (1., 0x0000ff80)],
        }]
        .into(),
        ..Default::default()
    };
    for p in [0., 0., 17., 0., 17., 17., 0., 17.] {
        source.points.push(p);
    }
    let frame = Frame { x: 0., y: 0., width: 17., height: 17. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let surface = Surface { width: 17., height: 17., scale: 1., effects: true };
    let mut presenter = Presenter::default();
    presenter
        .update(surface, Revision { session: 11, resources: 1, display: 1 }, RuntimeFrame { display: &display, resources: &Artwork(source.clone()) })
        .unwrap();
    let [item] = presenter.scene.as_ref().unwrap().items() else { panic!("expected radial gradient image") };
    let Shape::Image(draw) = &item.shape else { panic!("expected image") };
    let bytes = draw.data.as_bytes(0).unwrap();
    let center = &bytes[4 * (8 * 17 + 8)..][..4];
    let corner = &bytes[0..4];
    assert!(center[2] > 240 && center[3] == 255, "center={center:?}");
    assert!(corner[0] > 100 && corner[3] < 160, "corner={corner:?}");

    display.ops[0] = Op::Vector { frame, picture: 0, color: [1.; 4], tint: Some([0., 1., 0., 1.]) };
    presenter
        .update(surface, Revision { session: 11, resources: 1, display: 2 }, RuntimeFrame { display: &display, resources: &Artwork(source) })
        .unwrap();
    let [item] = presenter.scene.as_ref().unwrap().items() else { panic!("expected tinted gradient image") };
    let Shape::Image(draw) = &item.shape else { panic!("expected image") };
    let tinted = draw.data.as_bytes(0).unwrap();
    assert_eq!(&tinted[4 * (8 * 17 + 8)..][..4], &[0, 255, 0, 255]);
    assert!(tinted[1] > 100 && tinted[1] < 160 && tinted[2] == 0, "tinted corner={:?}", &tinted[0..4]);
}

#[test]
fn vector_picture_strokes_non_uniform_and_trimmed_paths() {
    let mut source = VectorPicture {
        view_box: [0., 0., 20., 20.],
        verbs: vec![0, 1].into(),
        nodes: vec![VectorNode {
            end: 1,
            verb_count: 2,
            fill: VectorPaint::None,
            stroke: VectorPaint::Color(0xff0000ff),
            stroke_width: 2.,
            transform: 0,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    for p in [2., 10., 2., 18.] {
        source.points.push(p);
    }
    for p in [4., 0., 0., 1., 0., 0.] {
        source.transforms.push(p);
    }
    let frame = Frame { x: 0., y: 0., width: 20., height: 20. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let surface = Surface { width: 20., height: 20., scale: 1., effects: true };
    let mut presenter = Presenter::default();
    presenter
        .update(surface, Revision { session: 12, resources: 1, display: 1 }, RuntimeFrame { display: &display, resources: &Artwork(source) })
        .unwrap();
    let [item] = presenter.scene.as_ref().unwrap().items() else { panic!("expected stroked picture") };
    let Shape::Image(draw) = &item.shape else { panic!("expected image") };
    let bytes = draw.data.as_bytes(0).unwrap();
    let lit = (0..20).filter(|&x| bytes[4 * (14 * 20 + x) + 3] == 255).count();
    assert_eq!(lit, 8);
}

#[test]
fn vector_picture_clips_object_bounding_box_and_skips_empty_clip() {
    let mut source = VectorPicture {
        view_box: [0., 0., 16., 16.],
        verbs: vec![0, 1, 1, 1, 4, 0, 1, 1, 4].into(),
        nodes: vec![
            VectorNode {
                end: 1,
                verb_count: 5,
                fill: VectorPaint::Color(0xff0000ff),
                clip: 0,
                ..Default::default()
            },
            VectorNode {
                end: 2,
                verb_count: 5,
                fill: VectorPaint::Color(0x00ff00ff),
                clip: 1,
                ..Default::default()
            },
        ]
        .into(),
        clips: vec![
            VectorClip { start: 0, end: 1, transform: -1, is_user_space: false },
            VectorClip { start: 1, end: 1, transform: -1, is_user_space: false },
        ]
        .into(),
        clip_nodes: vec![VectorNode {
            end: 1,
            verb_start: 5,
            verb_count: 4,
            point_start: 8,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    for p in [4., 4., 12., 4., 12., 12., 4., 12., 0., 0., 1., 0., 0., 1.] {
        source.points.push(p);
    }
    let frame = Frame { x: 0., y: 0., width: 16., height: 16. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let mut capture = Capture::open(16., 16., 1.).unwrap();
    let img = capture
        .render(Revision { session: 13, resources: 1, display: 1 }, RuntimeFrame { display: &display, resources: &Artwork(source) })
        .unwrap()
        .unwrap();
    assert_eq!(img.get_pixel(5, 5).0, [255, 0, 0, 255]);
    assert_eq!(img.get_pixel(11, 11).0, [0, 0, 0, 255]);
}

#[test]
fn vector_picture_renders_under_rotated_transform_without_error() {
    use loom_render::vector::VectorGradient;

    let mut source = VectorPicture {
        view_box: [0., 0., 12., 12.],
        verbs: vec![0, 1, 1, 1, 4].into(),
        nodes: vec![VectorNode {
            end: 1,
            verb_count: 5,
            fill: VectorPaint::Gradient(0),
            ..Default::default()
        }]
        .into(),
        gradients: vec![VectorGradient {
            is_radial: true,
            is_user_space: false,
            spread: 2,
            transform: -1,
            coordinates: [0.5, 0.5, 0.5, 0.5, 0.5, 0.],
            stops: vec![(0., 0xff0000ff), (1., 0x0000ffff)],
        }]
        .into(),
        ..Default::default()
    };
    for p in [0., 0., 12., 0., 12., 12., 0., 12.] {
        source.points.push(p);
    }
    let frame = Frame { x: 6., y: 6., width: 12., height: 12. };
    let whole = Frame { x: 0., y: 0., width: 24., height: 24. };
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let rot = Affine {
        a: c,
        b: c,
        c: -c,
        d: c,
        tx: 12. - 12. * c + 12. * c,
        ty: 12. - 12. * c - 12. * c,
    };
    let mut display = Display::default();
    display.layers.push(DisplayLayer {
        instance: 0,
        element: 0,
        frame,
        clip: whole,
        opacity: 1.,
        ops: 0,
    });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let mut local = Stage::default();
    crate::desktop::stage::swap(&mut local);
    crate::desktop::stage::begin(rect(0., 0., 24., 24.), 1.);
    let mut batch = Batch::new(DisplayList::default(), false);
    runtime_batch::layers(
        &mut batch,
        RuntimeFrame { display: &display, resources: &Artwork(source) },
        TableRange { start: 0, count: 1 },
        1.,
        Some(rot),
    )
    .unwrap();
    let scene = crate::desktop::stage::end();
    crate::desktop::stage::swap(&mut local);
    let [item] = scene.items() else { panic!("expected rotated vector picture") };
    let Shape::Image(draw) = &item.shape else { panic!("expected image") };
    let size = draw.data.size(0);
    let w = size.width.0 as usize;
    let h = size.height.0 as usize;
    let bytes = draw.data.as_bytes(0).unwrap();
    let center = &bytes[4 * ((h / 2) * w + (w / 2))..][..4];
    assert!(center[2] > 200 && center[3] == 255, "rotated center={center:?}");
    assert_eq!(bytes[3], 0);
}

#[test]
fn vector_picture_fades_fill_and_stroke_together_as_one_group() {
    let mut source = VectorPicture {
        view_box: [0., 0., 16., 16.],
        verbs: vec![0, 1, 1, 1, 4].into(),
        nodes: vec![VectorNode {
            end: 1,
            verb_count: 5,
            opacity: 0.5,
            fill: VectorPaint::Color(0xff0000ff),
            stroke: VectorPaint::Color(0xff0000ff),
            stroke_width: 4.,
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    };
    for p in [4., 4., 12., 4., 12., 12., 4., 12.] {
        source.points.push(p);
    }
    let frame = Frame { x: 0., y: 0., width: 16., height: 16. };
    let mut display = Display::default();
    display.layers.push(DisplayLayer { instance: 0, element: 0, frame, clip: frame, opacity: 1., ops: 0 });
    display.ops.push(Op::Vector { frame, picture: 0, color: [1.; 4], tint: None });
    let surface = Surface { width: 16., height: 16., scale: 1., effects: true };
    let mut presenter = Presenter::default();
    presenter
        .update(surface, Revision { session: 14, resources: 1, display: 1 }, RuntimeFrame { display: &display, resources: &Artwork(source) })
        .unwrap();
    let [item] = presenter.scene.as_ref().unwrap().items() else { panic!("expected composited fill+stroke picture") };
    let Shape::Image(draw) = &item.shape else { panic!("expected image") };
    let bytes = draw.data.as_bytes(0).unwrap();
    let inside = &bytes[4 * (8 * 16 + 8)..][..4];
    let edge = &bytes[4 * (4 * 16 + 8)..][..4];
    assert_eq!(inside, edge);
    assert!((i32::from(inside[3]) - 128).abs() <= 1);
}

#[test]
#[ignore = "requires Swift vector captures from proof/vectors"]
fn swift_vectors_match_rust() {
    let _guard = media::tests::exclusive();
    let dir = PathBuf::from(std::env::var_os("LOOM_SWIFT_RENDER_SHOTS").unwrap());
    let frame = Frame {
        x: 8.,
        y: 6.,
        width: 80.,
        height: 60.,
    };
    let full = Frame {
        x: 0.,
        y: 0.,
        width: 96.,
        height: 72.,
    };
    let mut display = Display::default();
    let current = [51. / 255., 153. / 255., 68. / 255., 1.];
    display.layers.push(DisplayLayer {
        element: 0,
        instance: 0,
        clip: full,
        frame: full,
        opacity: 1.,
        ops: 0,
    });
    display.ops.push(Op::Fill {
        frame: full,
        color: [38. / 255., 51. / 255., 68. / 255., 1.],
        radius: 0.,
        ellipse: false,
    });
    display.ops.push(Op::Vector {
        frame,
        picture: 0,
        color: current,
        tint: None,
    });
    let instances = [Instance {
        content: Content::Vector {
            picture: 0,
            drawing: 0,
        },
        ..Default::default()
    }];
    let mut differences = Vec::new();
    for scale in [1., 1.5, 2.] {
        let mut capture = Capture::open(96., 72., scale).unwrap();
        for index in 0..12 {
            let bytes = std::fs::read(dir.join(format!("vector-{index}.bin"))).unwrap();
            let vector = VectorPicture::decode(&bytes, &VectorLimits::APP).unwrap();
            let drawing = VectorDrawing::new(&vector, frame, current, None, Trust::App).unwrap();
            let prepared = Prepared {
                instances: &instances,
                drawings: &[drawing.list()],
                ..Default::default()
            };
            let input = RuntimeFrame {
                display: &display,
                resources: &prepared,
            };
            let revision = Revision {
                session: index + 1,
                display: 0,
                resources: 0,
            };
            let candidate = capture.render(revision, input).unwrap().unwrap();
            let name = format!("vectors-{index}-{scale}.png");
            let expected = image::open(dir.join(&name)).unwrap().into_rgba8();
            assert_eq!(candidate.dimensions(), expected.dimensions());
            let different = candidate
                .pixels()
                .zip(expected.pixels())
                .filter(|(a, b)| a != b)
                .count();
            if different != 0 {
                differences.push((name, different));
            }
        }
    }
    assert!(differences.is_empty(), "{differences:?}");
}
