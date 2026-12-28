#![forbid(unsafe_code)]
use loom_render::{Frame, geometry::Affine, placement::Placement, runtime::Size};
use std::fmt::Write;

const MODES: [&str; 22] = [
    "fit",
    "aspect",
    "fill",
    "aspectFill",
    "stretch",
    "resize",
    "center",
    "original",
    "aspectFit",
    "slice 0",
    "nine 4 -3 4 3",
    "slice 0 3 0 3",
    "slice -2 3",
    "slice -8",
    "slice 4 6 8",
    "slice 3 2 4 4",
    "nine 3,2,4,4",
    "slice 14 2",
    "slice 8",
    "slice 60 70",
    "nine 14 5 1 9",
    "slice 0 0 12 4",
];

#[test]
fn names_and_missing_insets() {
    for (name, other) in [
        ("fit", "aspect"),
        ("aspectFill", "fill"),
        ("resize", "stretch"),
        ("slice -2 3", "slice 0 3 0 3"),
        ("nine 4 -3 4 3", "nine 4 0 4 3"),
        ("slice 3 2 4 4", "nine 3,2,4,4"),
        ("slice -8", "slice"),
        ("slice 4 6 8", "slice 0"),
    ] {
        assert_eq!(Placement::parse(name), Placement::parse(other))
    }
    for invalid in [
        "original",
        "aspectFit",
        "viewport",
        "viewport 10 2 5",
        "viewport 0 0 0 1",
        "viewport 1 2 NaN 3",
        "viewport 1 2 3 4 5",
    ] {
        assert_eq!(Placement::parse(invalid), None)
    }
}

#[test]
fn viewport_attachment_preserves_the_visible_part_in_a_mirrored_or_dragged_row() {
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 60.,
        height: 120.,
    };
    let attachment = Placement::parse("viewport 0,0 60 200").unwrap();
    for (x, y) in [(0., 0.), (9., -25.), (-18., -5.)] {
        for mirror in [false, true] {
            let place = Affine {
                a: if mirror { -1. } else { 1. },
                tx: if mirror { x + 60. } else { x },
                ty: y,
                ..Affine::IDENTITY
            };
            let mut parts = vec![];
            attachment
                .parts(
                    Size::default(),
                    frame,
                    place,
                    1.,
                    Some(Affine::IDENTITY),
                    |target, picture| parts.push((target, picture)),
                )
                .unwrap();
            assert_eq!(
                parts,
                [(
                    frame,
                    Frame {
                        x: -x,
                        y: -y,
                        width: 60.,
                        height: 200.
                    }
                )]
            );
        }
    }
    attachment
        .parts(
            Size::default(),
            frame,
            Affine::IDENTITY,
            1.,
            None,
            |t, p| assert_eq!((t, p), (frame, frame)),
        )
        .unwrap();
}

#[test]
fn every_slice_edge_matches_the_swift_placement_table() {
    let file = std::env::var_os("LOOM_PLACEMENT_BITS").map(|p| std::fs::read_to_string(p).unwrap());
    let mut lines = file.as_deref().map(str::lines);
    let mut summary = 0u64;
    for i in 0usize..2048 {
        let mode = Placement::parse(MODES[i % MODES.len()]).unwrap_or_default();
        let frame = Frame {
            x: (i % 13) as f64 / 3.,
            y: (i % 23) as f64 / 7.,
            width: (i % 55) as f64 + 0.75,
            height: (i % 61) as f64 + 0.25,
        };
        let size = Size {
            width: (i % 43) as f64,
            height: (i % 37) as f64,
        };
        let mut row = String::new();
        mode.parts(
            size,
            frame,
            Affine::IDENTITY,
            [1., 1.5, 2., 3.][i % 4],
            None,
            |target, picture| {
                for f in [target, picture] {
                    for n in [f.x, f.y, f.width, f.height] {
                        if !row.is_empty() {
                            row.push(' ')
                        }
                        write!(row, "{:x}", n.to_bits()).unwrap();
                    }
                }
            },
        )
        .unwrap();
        if let Some(lines) = &mut lines {
            assert_eq!(row, lines.next().unwrap(), "index {i}")
        }
        for b in row.bytes().chain([10]) {
            summary = summary.rotate_left(7).wrapping_add(u64::from(b));
        }
    }
    assert!(lines.is_none_or(|mut lines| lines.next().is_none()));
    assert_eq!(summary, 6_203_516_265_603_671_994);
}

#[test]
fn a_session_image_resolves_content_mode_sampling_and_clipped_corners() {
    use loom_render::{page_paint::PagePaint, runtime::Op};
    use loom_runtime::{
        binary::DecodeProfile,
        document::decode,
        layout::{
            engine::TextAnswer,
            page::{TextHost, TextItem},
            tree::Kind,
        },
        model::{Property, PropertyValue, SlotId, TableRange, Trust, Value},
        session::{Input, Session},
    };
    struct Host;
    impl TextHost for Host {
        fn image(&mut self, _: &str) -> Size {
            Size {
                width: 24.,
                height: 16.,
            }
        }
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer {
                size: Size {
                    width: 40.,
                    height: 16.,
                },
                reusable: true,
            }
        }
    }
    let mut doc = decode(
        include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb"),
        DecodeProfile::Bundled,
    )
    .unwrap();
    let node = doc
        .tree
        .nodes
        .iter_mut()
        .find(|n| n.kind == Kind::Text as u8)
        .unwrap();
    node.kind = Kind::Image as u8;
    let properties = [
        (10, PropertyValue::Constant(Value::Int(56))),
        (11, PropertyValue::Constant(Value::Int(40))),
        (19, PropertyValue::Constant(Value::Int(32))),
        (29, PropertyValue::Binding(SlotId(0))),
        (126, PropertyValue::Binding(SlotId(1))),
        (251, PropertyValue::Binding(SlotId(2))),
        (281, PropertyValue::Constant(Value::Bool(true))),
    ];
    node.properties = TableRange {
        start: doc.tree.properties.len() as u32,
        count: properties.len() as u32,
    };
    doc.tree.properties.extend(
        properties
            .into_iter()
            .map(|(key, value)| Property { key, value }),
    );
    let session = Session::open_with_host(
        doc,
        Trust::App,
        &[
            (SlotId(0), Input::Text("avatar:42")),
            (SlotId(1), Input::Text("fill")),
            (SlotId(2), Input::Text("nearest")),
        ],
        &[],
    )
    .unwrap();
    let size = Size {
        width: 320.,
        height: 500.,
    };
    use loom_render::{
        bindings::{PageScene, Prepared},
        list::{Error, Revision},
        page_images::{ImageAsset, PageImages},
    };
    use loom_runtime::page::{Page, Surface};
    impl loom_runtime::access::AccessHost for Host {}
    let surface = Surface {
        viewport: size,
        ..Default::default()
    };
    let mut page = Page::open(session, surface, &mut Host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let layout = snapshot.layout;
    let display = snapshot.display;
    let inputs = PagePaint::new(snapshot.session);
    let (layer, op) = display
        .layers
        .iter()
        .enumerate()
        .find_map(|(i, l)| {
            display
                .ops(i)
                .iter()
                .find(|op| matches!(op, Op::Picture { .. }))
                .map(|op| (l, *op))
        })
        .unwrap();
    let mut empty = loom_render::runtime::Display::default();
    empty.layers.extend_from_slice(&display.layers);
    empty.ops.extend_from_slice(&display.ops);
    for op in &mut empty.ops {
        if let Op::Picture { frame, .. } = op {
            frame.width = 0.;
        }
    }
    let empty_snapshot = loom_runtime::page::Snapshot {
        display: &empty,
        ..snapshot
    };
    let mut empty_images = PageImages::default();
    empty_images
        .prepare(&empty_snapshot, Affine::IDENTITY, |_| {
            panic!("requested empty image")
        })
        .unwrap();
    assert!(
        empty_images
            .drawing(layer, Revision::from(&empty_snapshot))
            .unwrap()
            .commands
            .is_empty()
    );
    let image = inputs.image(layout, layer, op).unwrap();
    assert_eq!(image.name, "avatar:42");
    assert_eq!(image.shape.radii, [20.; 4]);
    assert_eq!(image.placement, Placement::Fill);
    assert_eq!(image.sampling, loom_render::sampling::Sampling::Nearest);
    assert!(image.grayscale && !image.original_colors);
    let mut images = PageImages::default();
    let rev = Revision::from(&snapshot);
    assert!(
        images
            .prepare(&snapshot, Affine::IDENTITY, |request| {
                assert_eq!(request.name, "avatar:42");
                Ok(Some(ImageAsset {
                    handle: 19,
                    size: Size {
                        width: 24.,
                        height: 16.,
                    },
                    tint: Some(0xaabbccff),
                    time: 0.,
                    grows: 1.,
                    viewport: None,
                }))
            })
            .unwrap()
    );
    let scene = PageScene::new(
        &snapshot,
        Prepared {
            image_rows: Some((&images, rev)),
            ..Default::default()
        },
    );
    let placed = scene
        .frame()
        .resources
        .placed_picture(layer)
        .unwrap()
        .unwrap();
    assert_eq!(placed.pictures.len(), 1);
    let picture = placed.pictures[0];
    assert_eq!(picture.handle, 19);
    assert_eq!(picture.shape.radii, [20.; 4]);
    assert_eq!(picture.image.width, 60.);
    assert_eq!(picture.tint, Some(0xaabbccff));
    assert!(
        !images
            .prepare(&snapshot, Affine::IDENTITY, |_| panic!(
                "looked up an unchanged avatar"
            ))
            .unwrap()
    );
    let layer = *layer;
    let next = page
        .step(
            &[],
            &[],
            Surface {
                resources: 1,
                ..surface
            },
            &mut Host,
        )
        .unwrap();
    let scene = PageScene::new(
        &next,
        Prepared {
            image_rows: Some((&images, rev)),
            ..Default::default()
        },
    );
    assert!(matches!(
        scene.frame().resources.placed_picture(&layer),
        Err(Error::Resource)
    ));
    assert_eq!(
        images.prepare(&next, Affine::IDENTITY, |_| Err(Error::Resource)),
        Err(Error::Resource)
    );
    assert!(images.drawing(&layer, rev).is_err());
    assert!(
        images
            .prepare(&next, Affine::IDENTITY, |_| Ok(None))
            .unwrap()
    );
    assert!(
        images
            .drawing(&layer, Revision::from(&next))
            .unwrap()
            .commands
            .is_empty()
    );
}

#[test]
fn media_sampling_reads_property_and_binds_on_prepared() {
    use loom_render::{
        bindings::{PageScene, Prepared},
        page_paint::PagePaint,
        runtime::{AccessHost, Page, PageSurface, Size},
        sampling::Sampling,
        text::{TextAnswer, TextHost, TextItem},
    };
    use loom_runtime::model::Trust;

    struct Host;
    impl AccessHost for Host {}
    impl TextHost for Host {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            panic!("unexpected text")
        }
        fn image(&mut self, _: &str) -> Size {
            Size {
                width: 2.,
                height: 1.,
            }
        }
    }

    let source = r#"
VStack {
    Media("two").contentMode("stretch").frame(width: 64, height: 32).sampling("nearest")
    Media("two").contentMode("stretch").frame(width: 64, height: 32).sampling("trilinear")
    Media("two").contentMode("stretch").frame(width: 64, height: 32)
}
"#;
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    let surface = PageSurface {
        viewport: Size {
            width: 80.,
            height: 120.,
        },
        ..Default::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let paint = PagePaint::new(snapshot.session);
    let places = paint
        .media_places(snapshot.layout, snapshot.display, true)
        .unwrap();
    assert_eq!(places.len(), 3);
    let modes: Vec<_> = places
        .iter()
        .map(|place| (place.layer.instance, paint.sampling(&place.layer).unwrap()))
        .collect();
    assert_eq!(modes[0].1, Sampling::Nearest);
    assert_eq!(modes[1].1, Sampling::Trilinear);
    assert_eq!(modes[2].1, Sampling::Linear);

    let mut non_linear: Vec<_> = modes
        .iter()
        .copied()
        .filter(|&(_, mode)| mode != Sampling::Linear)
        .collect();
    non_linear.sort_unstable_by_key(|s| s.0);
    let scene = PageScene::new(
        &snapshot,
        Prepared {
            hosted_samplings: &non_linear,
            ..Default::default()
        },
    );
    let resources = scene.frame().resources;
    assert_eq!(resources.hosted_sampling(modes[0].0), Sampling::Nearest);
    assert_eq!(resources.hosted_sampling(modes[1].0), Sampling::Trilinear);
    assert_eq!(resources.hosted_sampling(modes[2].0), Sampling::Linear);
}
