#![forbid(unsafe_code)]
use loom_render::{Frame, list::Error, runtime::*};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
    },
    model::Trust,
    session::Session,
};

struct Lines;
impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size {
                width: item.text.encode_utf16().count() as f64 * 8.,
                height: 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 16.,
            height: 16.,
        }
    }
}

#[test]
fn layout_display_is_borrowed_with_its_absolute_clips() {
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let mut session =
        Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut display = Display::default();
    let viewport = Size {
        width: 400.,
        height: 700.,
    };
    page.show(&mut session, &mut Lines, viewport).unwrap();
    page.display(viewport, Grid::default(), &mut display);
    let input = Input::from(&display);
    input.validate().unwrap();
    let Input::Runtime(frame) = input else {
        panic!()
    };
    assert!(std::ptr::eq(frame.display, &display));
    assert!(display.ops.iter().any(|op| matches!(op, Op::Text { .. })));
    let full = display.ops.len();
    page.display(
        Size {
            height: 1.,
            ..viewport
        },
        Grid::default(),
        &mut display,
    );
    Input::from(&display).validate().unwrap();
    assert!(display.ops.len() < full);
    assert!(display.layers.iter().all(|l| l.clip.height <= 1.));
}

#[test]
fn malformed_runtime_tables_are_refused_before_indexing() {
    let mut display = Display::default();
    let frame = Frame {
        width: 10.,
        height: 20.,
        ..Default::default()
    };
    let layer = DisplayLayer {
        element: 1,
        instance: 2,
        frame,
        clip: frame,
        opacity: 1.,
        ops: 0,
    };
    let op = Op::Fill {
        frame,
        color: [1., 0., 0.5, 0.5],
        radius: 0.,
        ellipse: true,
    };
    display.ops.push(op);
    assert_eq!(Input::from(&display).validate(), Err(Error::Index));
    display.layers.push(layer);
    display.layers.push(DisplayLayer {
        ops: u32::MAX,
        ..layer
    });
    assert_eq!(Input::from(&display).validate(), Err(Error::Index));
    display.layers[1].ops = 1;
    display.layers.push(layer);
    assert_eq!(Input::from(&display).validate(), Err(Error::Index));
    display.layers.pop();
    display.layers[0].opacity = f64::NAN;
    assert_eq!(Input::from(&display).validate(), Err(Error::Geometry));
    let rect = rectangle(op, 0.5).unwrap();
    assert_eq!(rect.shape.radii, [5.; 4]);
    assert_eq!(rect.color, 0xff008040);
}

#[test]
fn layer_pose_rotates_then_scales_about_the_absolute_center() {
    let frame = Frame {
        x: 5.,
        y: 6.,
        width: 20.,
        height: 12.,
    };
    assert_eq!(
        transform(frame, Pose::default()).unwrap(),
        loom_render::geometry::Affine::IDENTITY
    );
    let pose = Pose {
        offset: [4., -1.],
        scale: [2., 0.25, 1.5],
        rotation: 90.,
        flips: false,
    };
    let t = transform(frame, pose).unwrap();
    assert_eq!(t.apply(15., 12.), (19., 11.));
    assert_eq!(t.apply(16., 12.), (19., 14.));
    assert_eq!(t.apply(15., 16.), (17., 11.));
    assert_eq!(
        transform(
            frame,
            Pose {
                rotation: f64::NAN,
                ..pose
            }
        ),
        Err(Error::Geometry)
    );
}

#[test]
fn solid_batches_validate_every_layer_and_operation() {
    let mut display = Display::default();
    let frame = Frame {
        width: 10.,
        height: 12.,
        ..Default::default()
    };
    let layer = DisplayLayer {
        element: 1,
        instance: 2,
        frame,
        clip: frame,
        opacity: 1.,
        ops: 0,
    };
    let fill = |color| Op::Fill {
        frame,
        color,
        radius: 0.,
        ellipse: false,
    };
    display
        .layers
        .extend([layer, DisplayLayer { ops: 16, ..layer }]);
    display.ops.resize(32, fill([1.; 4]));
    let solid = |d: &Display| Input::from(d).validated_solid_clip();
    assert_eq!(solid(&display), Ok(Some(frame)));
    let picture = loom_render::list::Picture {
        handle: 1,
        time: 0.,
        shape: loom_render::list::BoxShape {
            frame,
            ..Default::default()
        },
        image: frame,
        tint: None,
        opacity: 1.,
        grows: 0.,
    };
    let binding = loom_render::bindings::Prepared {
        hosted_pictures: &[(layer.instance, picture)],
        ..Default::default()
    };
    let bound = RuntimeFrame {
        display: &display,
        resources: &binding,
    };
    assert_eq!(bound.hosted_picture(layer.instance).unwrap().handle, 1);
    assert!(bound.hosted_picture(layer.instance + 1).is_none());
    assert_eq!(Input::Runtime(bound).validated_solid_clip(), Ok(None));
    let exit = loom_render::bindings::Prepared {
        departing_pictures: &[picture],
        ..Default::default()
    };
    assert_eq!(Input::Runtime(RuntimeFrame {
        display: &display, resources: &exit,
    }).validated_solid_clip(), Ok(None));
    let before = loom_render::bindings::Prepared {
        departing_before: &[(layer.instance, picture)],
        ..Default::default()
    };
    assert_eq!(Input::Runtime(RuntimeFrame {
        display: &display, resources: &before,
    }).validated_solid_clip(), Ok(None));
    display.layers[1].clip.x = 1.;
    assert_eq!(solid(&display), Ok(None));
    display.layers[1].clip.x = 0.;
    display.layers[0].opacity = 0.4;
    assert_eq!(solid(&display), Ok(None));
    display.layers[0].opacity = 1.;
    display.ops[31] = fill([1., 1., 1., 0.75]);
    assert_eq!(solid(&display), Ok(None));
    display.ops[31] = fill([1., f64::NAN, 1., 1.]);
    assert_eq!(solid(&display), Err(Error::Geometry));
    display.layers[1].ops = 40;
    assert_eq!(solid(&display), Err(Error::Index));
}

#[test]
fn prepared_rows_are_borrowed_by_instance_and_failed_placement_is_atomic() {
    use loom_render::{
        TableRange,
        bindings::{Content, Instance as Binding, Prepared},
        text::*,
    };
    use loom_runtime::layout::text::{FirstLineIndent, LineGrid};
    let measured = [
        MeasuredLine {
            width: 30.,
            right_to_left: false,
        },
        MeasuredLine {
            width: 10.,
            right_to_left: true,
        },
    ];
    let flow = TextFlow::measure(
        &measured,
        LineGrid::field_line(15., 10.),
        50.,
        FirstLineIndent::new(0., 50., false),
        false,
    );
    let mut rows = vec![];
    let range = place_lines(&mut rows, 27, &flow, [3., 5.], TextAlignment::Start, true).unwrap();
    assert_eq!(range.start, 0);
    assert_eq!(range.count, 2);
    assert_eq!(
        place_lines(
            &mut rows,
            27,
            &flow,
            [f64::NAN, 5.],
            TextAlignment::Start,
            true
        ),
        Err(Error::Geometry)
    );
    assert_eq!(rows.len(), 2);
    let bindings = [
        Binding {
            content: Content::Text(TableRange {
                start: u32::MAX,
                count: 2,
            }),
            ..Default::default()
        },
        Binding {
            content: Content::Text(range),
            ..Default::default()
        },
    ];
    let table = Prepared {
        instances: &bindings,
        lines: &rows,
        ..Default::default()
    };
    let frame = Frame::default();
    let mut layer = DisplayLayer {
        element: 777,
        instance: 1,
        frame,
        clip: frame,
        opacity: 1.,
        ops: 0,
    };
    let placed = table.text(&layer, frame, [0.; 4], Align::Start).unwrap();
    assert_eq!(placed.as_ptr(), rows.as_ptr());
    assert_eq!(placed[0].block, 27);
    assert_eq!([placed[0].baseline, placed[1].baseline], [15., 30.]);
    assert_eq!(placed[1].line, 1);
    assert_eq!(table.picture(&layer, frame).unwrap_err(), Error::Resource);
    for index in [0, u32::MAX] {
        layer.instance = index;
        assert_eq!(
            table
                .text(&layer, frame, [0.; 4], Align::Start)
                .unwrap_err(),
            Error::Index
        );
    }
}

#[test]
fn directional_images_flip_about_the_center_only_in_right_to_left_layouts() {
    let frame = Frame {
        x: 10.,
        y: 4.,
        width: 40.,
        height: 20.,
    };
    for flips in [false, true] {
        for rtl in [false, true] {
            let pose = resolved_pose(
                Pose {
                    flips,
                    ..Pose::default()
                },
                rtl,
            );
            let t = transform(frame, pose).unwrap();
            assert_eq!(t.apply(30., 14.), (30., 14.));
            assert_eq!(t.apply(12., 7.), (if flips && rtl { 48. } else { 12. }, 7.));
        }
    }
}

#[test]
fn composed_ranges_consume_the_display_once_in_order() {
    use loom_render::{
        TableRange,
        list::{Command, DisplayList, Layer},
    };
    let mut d = Display::default();
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 20.,
        height: 20.,
    };
    for i in 0..3 {
        d.layers.push(DisplayLayer {
            element: i,
            instance: i,
            frame,
            clip: frame,
            opacity: 1.,
            ops: i,
        });
        d.ops.push(Op::Fill {
            frame,
            color: [1.; 4],
            radius: 0.,
            ellipse: false,
        });
    }
    let range = |start, count| Command::Layers(TableRange { start, count });
    let validate = |commands: &[Command]| {
        let list = DisplayList {
            commands,
            layers: &[Layer::Opacity(0.5)],
            ..Default::default()
        };
        RuntimeFrame {
            display: &d,
            resources: &(),
        }
        .compose(list)
        .validate()
    };
    let group = Command::Group {
        layer: 0,
        children: 1,
    };
    assert_eq!(validate(&[range(0, 1), group, range(1, 2)]), Ok(()));
    for commands in [
        [range(0, 1), range(2, 1)],
        [range(0, 2), range(1, 2)],
        [range(0, 1), range(1, 1)],
        [range(0, 0), range(0, 3)],
        [range(0, 2), range(2, u32::MAX)],
    ] {
        assert_eq!(validate(&commands), Err(Error::Index));
    }
    assert!(
        DisplayList {
            commands: &[range(0, 3)],
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn real_session_skips_all_idle_work_and_keeps_its_buffers() {
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let mut session =
        Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut cache = DisplayCache::new(9);
    let size = Size {
        width: 400.,
        height: 700.,
    };
    let grid = Grid::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    assert!(cache.refresh(&mut page, size, grid, 3).unwrap());
    let first = cache.revision();
    let ops = cache.display().ops.as_ptr();
    let layers = cache.display().layers.as_ptr();
    for _ in 0..10_000 {
        assert!(!cache.refresh(&mut page, size, grid, 3).unwrap());
        assert_eq!(cache.revision(), first);
        assert_eq!(cache.display().layers.as_ptr(), layers);
        assert_eq!(cache.display().ops.as_ptr(), ops);
    }
    assert!(cache.refresh(&mut page, size, grid, 4).unwrap());
    assert_eq!(cache.revision().display, first.display);
    assert_eq!(cache.revision().resources, 4);
    assert_eq!(cache.display().ops.as_ptr(), ops);
    assert!(
        cache
            .refresh(
                &mut page,
                size,
                Grid {
                    factor: 1.,
                    backing: 2.
                },
                4
            )
            .unwrap()
    );
    assert_eq!(cache.revision().display, first.display + 1);
    assert!(
        cache
            .refresh(&mut page, Size { height: 1., ..size }, grid, 4)
            .unwrap()
    );
    assert_eq!(cache.revision().display, first.display + 2);
    assert!(
        cache
            .frame(&page)
            .display
            .layers
            .iter()
            .all(|l| l.clip.height <= 1.)
    );
    assert!(matches!(
        cache.refresh(
            &mut page,
            size,
            Grid {
                factor: f64::NAN,
                backing: 1.
            },
            4
        ),
        Err(Error::Surface)
    ));
}

#[test]
fn display_preserves_mirrored_zero_and_directional_text_alignment() {
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let viewport = Size {
        width: 400.,
        height: 700.,
    };
    let capture = |rtl| {
        let mut session =
            Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.layout.right_to_left = rtl;
        page.show(&mut session, &mut Lines, viewport).unwrap();
        let mut display = Display::default();
        page.display(viewport, Grid::default(), &mut display);
        let root = page.root();
        let mut text = Vec::new();
        for (index, layer) in display.layers.iter().enumerate() {
            let offset = layer_pose(&page, layer).offset[0];
            if layer.element == root {
                assert_eq!(offset.to_bits(), 0f64.to_bits());
            }
            for op in display.ops(index) {
                if let Op::Text { align, .. } = op {
                    text.push((layer.instance, offset.to_bits(), *align));
                }
            }
        }
        text
    };
    let left = capture(false);
    let right = capture(true);
    assert!(left.iter().any(|&(i, x, a)| x == 0
        && a == Align::Start
        && right.contains(&(i, (-0f64).to_bits(), Align::End))));
}

#[test]
fn hosted_padding_insets_both_the_requested_size_and_the_current_placement() {
    use loom_render::{Kind, page_paint::PagePaint};
    use loom_runtime::layout::{box_model::Insets, style::LayoutStyle, tree::bit};

    let mut page = PageLayout::default();
    let tree = &mut page.layout.tree;
    let element = tree.create(Kind::Media, LayoutStyle {
        padding: Insets { leading: 4., top: 8., trailing: 6., bottom: 12. },
        ..Default::default()
    });
    tree.put(element, Frame { x: 1., y: 3., width: 90., height: 70. });
    let frame = Frame { x: 5., y: 10., width: 100., height: 95. };
    let layer = DisplayLayer { element, instance: 0, frame, clip: frame, opacity: 1., ops: 0 };
    let (shown, requested) = PagePaint::media_geometry(&page, &layer).unwrap();
    assert_eq!(shown, Frame { x: 9., y: 18., width: 90., height: 75. });
    assert_eq!(requested, Size { width: 80., height: 50. });
    page.layout.tree.nodes[element as usize].bits |= bit::RTL;
    let (rtl, size) = PagePaint::media_geometry(&page, &layer).unwrap();
    assert_eq!(rtl, Frame { x: 11., ..shown });
    assert_eq!(size, requested);
}

#[test]
fn hosted_resize_requests_the_destination_while_the_picture_is_moving() {
    use loom_render::page_paint::PagePaint;
    use loom_runtime::{display::Stage, model::SlotId, session::{Event, Input}};

    let hex = "4c4f4f4d060009000668656967687404726f7773056375727665086475726174696f6e066c696e656172056368696c640a746f704c656164696e6706726573697a650102030400010103a80a0002010100010003fc070101000001021700051d0005020a0003bc050b01002b0008000505049a9999999999d93f3000050600020003020005070a0003bc050b0003a80a0100010108000000070000";
    let data: Vec<u8> = (0..hex.len()).step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i+2], 16).unwrap())
        .collect();
    let doc = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 350., height: 660. };
    let mut display = Display::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    page.display_at(Stage::at(0.), size, Grid::default(), &mut display);
    session.step(&[Event::Set(SlotId(0), Input::Int(510))]).unwrap();
    page.show(&mut session, &mut Lines, size).unwrap();
    let paint = PagePaint::new(&session);
    for time in [0.2, 0.3, 0.7] {
        page.display_at(Stage::at(time), size, Grid::default(), &mut display);
        let (layer, _) = paint.presented_media(&page, &display).next().unwrap().unwrap();
        let (frame, requested) = PagePaint::media_geometry(&page, &layer).unwrap();
        assert_eq!(frame, layer.frame);
        assert_eq!(requested, Size { width: 350., height: 510. });
        if time == 0.3 {
            assert!(layer.frame.height > 510. && layer.frame.height < 660., "{:?}", layer.frame);
        }
    }
}

#[test]
fn entering_media_only_asks_for_visible_frames() {
    use loom_render::page_paint::PagePaint;
    use loom_runtime::{display::Stage, model::SlotId, session::{Event, Input}};

    let hex = "4c4f4f4d060008000776697369626c65056669727374056f74686572046e6f6e650574686972641467726f7740302e312f302e322f656173654f7574137374727563747572616c416e696d6174696f6e01010700010101000101010000061700031d0005020a0003300b000330001700041d0005030a0003300b00033033000504001700041d0005050a0003300b0003303300050600130000030001020f000126010001030200000104050000080004333333333333d33f00";
    let data: Vec<u8> = (0..hex.len()).step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i+2], 16).unwrap())
        .collect();
    let doc = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 100., height: 100. };
    let mut display = Display::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    page.display_at(Stage::at(0.), size, Grid::default(), &mut display);
    session.step(&[Event::Set(SlotId(0), Input::Bool(true))]).unwrap();
    page.show(&mut session, &mut Lines, size).unwrap();
    let source = PagePaint::new(&session);
    for (time, expected) in [(0., &["other"][..]), (0.1, &["first", "other", "third"][..]), (1., &["first", "other", "third"][..])] {
        page.display_at(Stage::at(time), size, Grid::default(), &mut display);
        let names: Vec<_> = source.presented_media(&page, &display)
            .map(|entry| entry.unwrap().1.source.to_string())
            .collect();
        assert_eq!(names, expected);
    }
}

#[test]
fn media_inside_an_invisible_stack_does_not_ask_the_host() {
    use loom_render::{TableRange, page_paint::PagePaint};
    use loom_runtime::{
        layout::tree::Kind,
        model::{Property, PropertyValue, Value},
    };
    for alpha in [0, 1] {
        let mut doc = decode(
            include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb"),
            DecodeProfile::Bundled,
        )
        .unwrap();
        let media = doc
            .tree
            .nodes
            .iter()
            .position(|n| n.kind == Kind::Text as u8)
            .unwrap();
        doc.tree.nodes[media].kind = Kind::Media as u8;
        for (node, props) in [
            (doc.root.0 as usize, vec![(22, Value::Int(alpha))]),
            (
                media,
                vec![
                    (10, Value::Int(60)),
                    (11, Value::Int(32)),
                    (29, Value::String(doc.title)),
                ],
            ),
        ] {
            doc.tree.nodes[node].properties = TableRange {
                start: doc.tree.properties.len() as u32,
                count: props.len() as u32,
            };
            for (key, v) in props {
                doc.tree.properties.push(Property {
                    key,
                    value: PropertyValue::Constant(v),
                });
            }
        }
        let mut session = Session::open(doc, Trust::App).unwrap();
        let mut page = PageLayout::default();
        let size = Size {
            width: 400.,
            height: 700.,
        };
        page.show(&mut session, &mut Lines, size).unwrap();
        let mut display = Display::default();
        page.display(size, Grid::default(), &mut display);
        let source = PagePaint::new(&session);
        let layer = display
            .layers
            .iter()
            .find(|l| source.media_slot(l).unwrap().is_some())
            .unwrap();
        assert_eq!(
            source.visible_media_slot(&page, layer).unwrap().is_some(),
            alpha == 1
        );
        page.display_at(loom_runtime::display::Stage::at(0.), size, Grid::default(), &mut display);
        let presented = source.presented_media(&page, &display).collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(presented.len(), alpha as usize);
    }
}

#[test]
fn presented_media_places_keep_group_transforms_and_opacity() {
    use loom_compiler::Options;
    use loom_render::{geometry::Affine, page_paint::PagePaint};
    use loom_runtime::display::Stage;

    let source = r#"
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Media("reaction:1").frame(width: 300, height: 300).offset(x: 251, y: 151)
    }.opacity(0.5)
    Media("reaction:2").frame(width: 300, height: 300).offset(x: -1, y: -51)
}.frame(width: 400, height: 700)
"#;
    let bytes = loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Default::default(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 400., height: 700. };
    let mut display = Display::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    page.display_at(Stage::at(0.), size, Grid::default(), &mut display);
    let paint = PagePaint::new(&session);
    let places = paint.presented_media_places(&page, &display).unwrap();
    assert_eq!(places.len(), 2);
    assert_eq!(places[0].slot.source, "reaction:1");
    assert_eq!(places[0].transform, Affine { tx: 251., ty: 151., ..Affine::IDENTITY });
    assert_eq!(places[0].opacity, 0.5);
    assert_eq!(places[1].slot.source, "reaction:2");
    assert_eq!(places[1].transform, Affine { tx: -1., ty: -51., ..Affine::IDENTITY });
    assert_eq!(places[1].opacity, 1.);
}

#[test]
fn session_media_resolves_child_pages_only_for_visible_slots() {
    use loom_render::{TableRange, page_paint::PagePaint};
    use loom_runtime::{
        layout::tree::Kind,
        model::{Property, PropertyValue, Value},
    };
    let mut doc = decode(
        include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb"),
        DecodeProfile::Bundled,
    )
    .unwrap();
    let title = doc.title;
    let node = doc
        .tree
        .nodes
        .iter_mut()
        .find(|n| n.kind == Kind::Text as u8)
        .unwrap();
    node.kind = Kind::Media as u8;
    node.properties = TableRange {
        start: doc.tree.properties.len() as u32,
        count: 5,
    };
    for (key, v) in [
        (10, Value::Int(60)),
        (11, Value::Int(32)),
        (29, Value::String(title)),
        (19, Value::Int(25)),
        (170, Value::Int(9)),
    ] {
        doc.tree.properties.push(Property {
            key,
            value: PropertyValue::Constant(v),
        });
    }
    let expected = doc.constants.string(title).unwrap().to_owned();
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size {
        width: 400.,
        height: 700.,
    };
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut display = Display::default();
    page.display(size, Grid::default(), &mut display);
    let source = PagePaint::new(&session);
    let empty = Display::default();
    let mut hosted = vec![];
    source
        .hosted_pages(&display, &mut hosted, |layer, slot| {
            assert_eq!(slot.source, expected);
            assert_eq!(slot.playback, Value::Int(9));
            assert_eq!(
                slot.identity,
                session.instances()[layer.instance as usize].identity
            );
            assert_eq!(source.image_name(layer)?, Some(expected.as_str()));
            assert_eq!(source.corners(&page, layer)?.radii, [16.; 4]);
            Ok(Some(RuntimeFrame {
                display: &empty,
                resources: &(),
            }))
        })
        .unwrap();
    assert_eq!(hosted.len(), 1);
    let bindings = loom_render::bindings::Prepared {
        page: Some(source),
        layout: Some(&page),
        hosted: &hosted,
        ..Default::default()
    };
    let input = RuntimeFrame {
        display: &display,
        resources: &bindings,
    };
    assert!(std::ptr::eq(
        input.hosted(hosted[0].instance).unwrap().display,
        &empty
    ));
    assert!(
        Input::Runtime(input)
            .validated_solid_clip()
            .unwrap()
            .is_none()
    );
    let mut invalid = display.layers[0];
    invalid.instance = u32::MAX;
    let failing = Display::default();
    let mut buffer = hosted.clone();
    let reader = PagePaint::new(&session);
    assert!(reader.media_slot(&invalid).is_err());
    reader
        .hosted_pages(&failing, &mut buffer, |_, _| unreachable!())
        .unwrap();
    assert!(buffer.is_empty());
}

impl loom_runtime::access::AccessHost for Lines {}

#[test]
fn page_snapshot_supplies_the_display_and_its_idle_revision() {
    use loom_render::bindings::{PageScene, Prepared};
    use loom_runtime::page::{Page, Surface};
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let surface = Surface {
        viewport: Size {
            width: 400.,
            height: 700.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    let scene = PageScene::new(&snapshot, Prepared::default());
    assert!(std::ptr::eq(scene.frame().display, snapshot.display));
    assert!(std::ptr::eq(
        scene.frame().resources.layout().unwrap(),
        snapshot.layout
    ));
    let original = scene.revision();
    let next = page.step(&[], &[], surface, &mut Lines).unwrap();
    let idle = PageScene::new(&next, Prepared::default());
    assert_eq!(idle.revision(), original);
    let changed = page
        .step(
            &[],
            &[],
            Surface {
                resources: 1,
                ..surface
            },
            &mut Lines,
        )
        .unwrap();
    let next = PageScene::new(&changed, Prepared::default()).revision();
    assert_eq!(next.session, original.session);
    assert_ne!(next.resources, original.resources);
}

#[test]
fn a_resizing_search_field_centers_the_prompt_in_its_layout_size() {
    use loom_render::{page_images::ImageAsset, page_text::PageText, search_field::SearchField};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r#"
state query = ""
SearchField("Find", text: $query).frame(width: 240, height: 30)
"#);
    let surface = Surface { viewport: Size { width: 240., height: 30. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut prompt = None;
    PageText::default().prepare_layers(&snapshot, |layer, _, request, output| {
        let moving = DisplayLayer {
            frame: Frame { x: 40., y: 8., width: 200., height: 20. },
            ..*layer
        };
        let search = SearchField::read(&snapshot, &moving, &request)?.unwrap();
        let icon = ImageAsset {
            handle: 1, size: Size { width: 16., height: 16. },
            tint: None, time: 0., grows: 1., viewport: None,
        };
        prompt = Some(search.paint([31., 16.], 1., &[Some(icon)], output)?);
        Ok(())
    }).unwrap();
    assert_eq!(prompt, Some([157., 15.]));
}

#[test]
fn quotes_do_not_pile_up_while_a_text_is_prepared_again_and_again() {
    use loom_render::{list::MAX_COMMANDS, page_text::{PageText, QuoteBox}, quote_bar::QuoteBar};
    use loom_runtime::page::{Page, Surface};
    let surface = Surface { viewport: Size { width: 200., height: 60. }, ..Surface::default() };
    let bytes = drawing_document(r#"Text("Quoted")"#);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut rows = PageText::default();
    for resources in 1..4 {
        let snapshot = page.step(&[], &[], Surface { resources, ..surface }, &mut Lines).unwrap();
        assert!(rows.prepare(&snapshot, |request, output| {
            let quote = QuoteBox { frame: request.inner, fill: [0.; 4], bar: QuoteBar::new([0.; 4], None, None), header: None };
            (0..MAX_COMMANDS / 2).try_for_each(|_| output.quote(quote))
        }).unwrap());
    }
}

#[test]
fn visible_text_uses_session_content_and_reuses_unchanged_shaping() {
    use loom_render::{
        bindings::{PageScene, Prepared},
        list::{Revision, TextLine},
        page_text::PageText,
    };
    use loom_runtime::page::{Page, Surface};
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v9.loomb");
    let surface = Surface {
        viewport: Size {
            width: 400.,
            height: 700.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut rows = PageText::default();
    let mut count = 0;
    assert!(
        rows.prepare(&snapshot, |r, out| {
            assert!(!r.properties.is_empty());
            assert!(r.inner.width > 0.);
            assert_eq!(r.origin(r.inner.height), [r.inner.x, r.inner.y]);
            let pos = r.origin(16.);
            out.spoiler(r.inner)?;
            out.background(loom_render::page_text::TextBackground {
                frame: r.inner, radius: 2., color: 0x123456ff,
                covers_text: false,
                block: None,
            })?;
            count += 1;
            out.line(TextLine {
                block: r.instance,
                line: 0,
                x: pos[0] as f32,
                baseline: pos[1] as f32 + 12.,
                scale: 1.,
                opacity: 1.,
                tint: None,
            })
        })
        .unwrap()
    );
    let revision = Revision::from(&snapshot);
    let scene = PageScene::new(
        &snapshot,
        Prepared {
            text_rows: Some((&rows, revision)),
            ..Prepared::default()
        },
    );
    let frame = scene.frame();
    let mut seen = 0;
    for (i, layer) in frame.display.layers.iter().enumerate() {
        for &op in frame.display.ops(i) {
            if let Op::Text {
                frame: rect,
                color,
                align,
            } = op
            {
                let runs = frame.resources.text(layer, rect, color, align).unwrap();
                assert_eq!(runs.len(), 1);
                let backgrounds = frame.resources.text_backgrounds(layer).unwrap();
                assert_eq!(backgrounds.len(), 1);
                assert_eq!(backgrounds[0].color, 0x123456ff);
                assert_eq!(frame.resources.text_spoilers(layer).unwrap(), &[backgrounds[0].frame]);
                assert_eq!(runs[0].block, layer.instance);
                assert!(frame.resources.attachments(layer).unwrap().is_empty());
                seen += 1;
            }
        }
    }
    assert!(count > 0);
    assert_eq!(count, seen);
    let idle = page.step(&[], &[], surface, &mut Lines).unwrap();
    assert!(
        !rows
            .prepare(&idle, |_, _| panic!("idle page reshaped text"))
            .unwrap()
    );
    let changed = page
        .step(
            &[],
            &[],
            Surface {
                resources: 1,
                ..surface
            },
            &mut Lines,
        )
        .unwrap();
    let invalid = PageScene::new(
        &changed,
        Prepared {
            text_rows: Some((&rows, revision)),
            ..Prepared::default()
        },
    );
    let layer = changed
        .display
        .layers
        .iter()
        .enumerate()
        .find(|(i, _)| {
            changed
                .display
                .ops(*i)
                .iter()
                .any(|v| matches!(v, Op::Text { .. }))
        })
        .unwrap()
        .1;
    assert!(matches!(
        invalid.frame().resources.attachments(layer),
        Err(Error::Resource)
    ));
    assert_eq!(
        rows.prepare(&changed, |_, _| Err(Error::Resource)),
        Err(Error::Resource)
    );
    assert!(rows.revision().is_none());
    assert!(matches!(rows.lines(layer), Err(Error::Resource)));
    assert!(rows.prepare(&changed, |_, _| Ok(())).unwrap());
    assert!(rows.lines(layer).unwrap().is_empty());
}

#[test]
fn an_idle_parent_observes_child_frames_assets_replacement_and_removal() {
    use loom_render::{bindings::HostedRevisions, list::Revision};
    let mut clock = HostedRevisions::default();
    let root = Revision {
        session: 1,
        display: 10,
        resources: 3,
    };
    let child = Revision {
        session: 2,
        display: 9,
        resources: 5,
    };
    let first = clock.apply(root, &[(21, child)]).unwrap();
    for _ in 0..10_000 {
        assert_eq!(clock.apply(root, &[(21, child)]).unwrap(), first);
    }
    let moved = Revision {
        display: 11,
        ..root
    };
    let own = clock.apply(moved, &[(21, child)]).unwrap();
    assert_eq!(own.resources, first.resources);
    assert_ne!(own.display, first.display);
    let child = Revision {
        display: 10,
        ..child
    };
    let scrolled = clock.apply(moved, &[(21, child)]).unwrap();
    assert_ne!(scrolled.resources, own.resources);
    let child = Revision {
        resources: 6,
        ..child
    };
    let avatar = clock.apply(moved, &[(21, child)]).unwrap();
    assert_ne!(avatar.resources, scrolled.resources);
    assert_eq!(
        clock.apply(moved, &[(21, child), (21, child)]),
        Err(Error::Index)
    );
    assert_eq!(clock.apply(moved, &[(21, child)]).unwrap(), avatar);
    let replaced = clock.apply(moved, &[(22, child)]).unwrap();
    assert_ne!(replaced.resources, avatar.resources);
    let removed = clock.apply(moved, &[]).unwrap();
    assert_ne!(replaced.resources, removed.resources);
}

#[test]
fn a_page_finds_a_way_over_its_grid_and_sees_the_furniture_move() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::{
        page::{Page, Surface},
        session::Event,
    };
    let document = drawing_document(
        r#"
import g3d
state route = 0
state start = []
state reachable = false
state closed = true
state free = []
state radius = 2
state missing = false
on ask() {
    let path = g3d.path("grid", [1, 5], [9, 5]) ?? []
    route = count(path)
    start = path[0]
    reachable = g3d.reachable("grid", [1, 5], [9, 5]) ?? false
    closed = g3d.reachable("grid", [1, 5], [5, 5]) ?? true
    free = g3d.nearestFree("grid", [5, 5]) ?? []
    missing = g3d.path("other", [1, 5], [9, 5]) == nil
}
on move() { radius = 0.5 }
Scene3D(shadows: false) {
    NavGrid("grid", size: [10, 10], blocked: [[5, 5, radius]])
}.frame(width: 64, height: 64)
"#,
    );
    let surface = Surface {
        viewport: Size { width: 64., height: 64. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
    let mut ask = |events: &[Event<'_>], now| {
        let frame = page.step(events, &[], Surface { now, ..surface }, &mut Lines).unwrap();
        scenes.prepare_frame(&frame, 1., true).unwrap();
        let (state, values) = (frame.session.state(), frame.session.values());
        let numbers = |value| {
            let loom_runtime::model::Value::List(id) = value else { panic!("{value:?}") };
            values.list(id).unwrap().iter().map(|&n| values.double(n).unwrap()).collect::<Vec<_>>()
        };
        let free = numbers(state[4]);
        let away = if free.is_empty() { -1. } else { (free[0] - 5.).hypot(free[1] - 5.) };
        let route = values.double(state[0]).unwrap();
        let flags = [2, 3, 6].map(|i| values.truth(state[i]).unwrap());
        (route, numbers(state[1]), flags, away)
    };
    let (route, start, flags, away) = ask(&[Event::Handler("ask", &[])], 1.);
    assert!(route > 2., "{route}");
    assert_eq!((start, flags), (vec![1., 5.], [true, false, true]));
    assert!(away > 1.9, "{away}");
    ask(&[Event::Handler("move", &[])], 2.);
    let (_, _, flags, near) = ask(&[Event::Handler("ask", &[])], 3.);
    assert_eq!(flags, [true, false, true]);
    assert!(near > 0.4 && near < 1.5, "{near}");
}

#[test]
fn primary_scene_answers_world_queries_and_ticks_before_the_next_layout() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let libraries = Libraries::standard();
    let source = r#"
import g3d
state x = 0
state elapsed = 0
state countTicks = 0
state destination = 0
state closest = 0
state unreachable = false
on tick(dt) {
    x = g3d.position("cube")[0]
    elapsed = g3d.time()
    countTicks += 1
    let path = g3d.navPath(0, 0, 0, 9, 0, 2)
    destination = path[count(path) - 1][0]
    closest = g3d.navNearest(9, 0, 2)[2]
    unreachable = g3d.navPath(0, 0, 0, nil, nil, nil) == nil
}
Scene3D(shadows: false) {
    Mesh(.box).position([2, 0, 0]).id("cube")
    Mesh(.box).size([6,1,6]).position([0,-0.5,0]).navmesh()
    Mesh(.box).size([2,1,6]).position([4,-0.5,0]).navmesh()
    Mesh(.box).size([6,1,6]).position([8,-0.5,0]).navmesh()
}.frame(width: 64, height: 64)
"#;
    let bytes = loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface {
        viewport: Size {
            width: 64.,
            height: 64.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes
        .prepare_frame(&page.snapshot().unwrap(), 1., true)
        .unwrap();
    assert_eq!(scenes.images().len(), 1);
    for (now, ticks, time) in [
        (0., 0., 0.),
        (1. / 120., 0., 0.),
        (1. / 60., 1., 0.0167),
        (1. / 60., 1., 0.0167),
        (2. / 60., 2., 0.0333),
    ] {
        let frame = page
            .step(&[], &[], Surface { now, ..surface }, &mut Lines)
            .unwrap();
        let state = frame.session.state();
        let number = |index: usize| frame.session.values().double(state[index]).unwrap();
        assert_eq!(number(2), ticks);
        if ticks > 0. {
            assert_eq!(number(3), 9.);
            assert_eq!(number(4), 2.);
            assert!(frame.session.values().truth(state[5]).unwrap());
        }
        assert_eq!(number(1), time);
        assert_eq!(number(0), if ticks == 0. { 0. } else { 2. });
        scenes.prepare_frame(&frame, 1., true).unwrap();
    }
}

#[test]
fn a_spinner_and_a_ring_turn_under_reduced_motion() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state n = 0
HStack { Spinner().frame(width: 32, height: 32) InfiniteProgress().frame(width: 32, height: 32) Text(str(n)) }
"##;
    let bytes = compiled(source);
    let shown = |reduces_motion| {
        let mut surface = Surface { viewport: Size { width: 200., height: 40. }, reduces_motion, now: 1.01, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        [1.05, 1.3, 1.7].map(|now| {
            surface.now = now;
            let view = page.step(&[Event::Set(SlotId(0), Input::Int((now * 100.) as i64))], &[], surface, &mut Room).unwrap();
            let scene = view.display.drawing().unwrap();
            let paths = (0..scene.paths.len()).filter_map(|path| scene.outline(path as u32)?.with_prefix(|_, points, _| format!("{points:?}")));
            (format!("{:?} {:?}", scene.commands, paths.collect::<Vec<_>>()), scene.next_wake())
        })
    };
    let still = shown(true);
    assert_eq!(still, shown(false));
    assert!(still[0].0 != still[1].0 && still[1].0 != still[2].0);
    assert!(still.iter().all(|(_, wake)| wake.is_some()));
}

#[test]
fn textured_panel_uses_its_own_bounds_and_draws_into_the_world() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::scene_pictures::{PanelTexture, ScenePictures};
    use loom_runtime::{
        display::{Display, Grid, Step},
        page::{Page, Surface},
    };
    let source = r##"Scene3D(camera: .ortho(size: 4, position: [0,0,10]), shadows: false) {
        Panel3D(.texture, width: 2, depth: .front) {
            VStack { Text("Inside") }.frame(width: 80, height: 32).background("#ff0000")
        }
    }.frame(width: 128, height: 128)"##;
    let bytes = loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface {
        viewport: Size {
            width: 128.,
            height: 128.,
        },
        ..Default::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut scenes = ScenePictures::default();
    let mut called = 0;
    scenes.prepare_panels(&snapshot, 1., true, |instance, backing| {
        called += 1;
        let panel = Display::panel(snapshot.layout, instance, Grid {factor:1.,backing}).unwrap();
        assert_eq!(panel.surface().unwrap().0, Size {width:80.,height:32.});
        let commands = &panel.drawing().unwrap().commands;
        assert!(commands.iter().any(|c| matches!(c.step, Step::Fill { shell, .. } if shell.frame.x == 0. && shell.frame.y == 0. && shell.frame.width == 80.)));
        assert!(commands.iter().any(|c| matches!(c.step, Step::Content(loom_runtime::display::Op::Text { .. }))));
        Ok(Some(PanelTexture::new(1,1,vec![255,0,0,255]).unwrap()))
    }).unwrap();
    assert_eq!(called, 1);
    let image = &scenes.images()[0];
    let center = 4 * (image.width * (image.height / 2) + image.width / 2);
    assert!(image.pixels[center] > 0);
    assert_eq!(&image.pixels[center + 1..center + 4], &[0, 0, 255]);
}

#[test]
fn a_panel_between_two_picture_sizes_ends_where_swift_ends_it() {
    use loom_render::scene_pictures::{PanelTexture, ScenePictures};
    use loom_runtime::{
        display::Grid,
        page::{Page, Surface},
    };
    let bytes = compiled(r##"Scene3D(camera: .perspective(fov: 40, position: [0, 0, 2.4], target: [0, 0, 0]), shadows: false) {
        Panel3D(.texture, width: 1.2) { Rect().fill("#0000ff").frame(width: 66, height: 66) }.material(.unlit)
    }.frame(width: 120, height: 100)"##);
    let row = |scale: f64, drawn: f64| {
        let side = drawn.ceil() as usize;
        let last = 1. - (side as f64 - drawn);
        let surface = Surface {
            viewport: Size { width: 120., height: 100. },
            grid: Grid { factor: 1., backing: scale },
            ..Default::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let mut scenes = ScenePictures::default();
        scenes.prepare_panels(&page.snapshot().unwrap(), scale, true, |_, _| {
            let cover = |at: usize| if at + 1 == side { last } else { 1. };
            let ink = |x: usize, y: usize| (cover(x) * cover(y) * 255.).round() as u8;
            let picture = (0..side * side).flat_map(|at| [0, 0, ink(at % side, at / side), ink(at % side, at / side)]);
            Ok(Some(PanelTexture::new(side, side, picture.collect()).unwrap()))
        }).unwrap();
        let image = &scenes.images()[0];
        let start = image.width * (image.height / 2);
        image.pixels.as_chunks::<4>().0[start..start + image.width].to_vec()
    };
    let changes = |scale: f64, drawn: f64| {
        let blue: Vec<_> = row(scale, drawn).iter().map(|pixel| pixel[2]).collect();
        (1..blue.len()).filter(|&x| blue[x] != blue[x - 1]).map(|x| (x, blue[x])).collect::<Vec<_>>()
    };
    assert_eq!(changes(1.25, 82.5), [(32, 255), (117, 180), (118, 0)]);
    assert_eq!(changes(1., 66.), [(25, 64), (26, 255), (94, 64), (95, 0)]);
    assert_eq!(changes(1.5, 99.), [(38, 128), (39, 255), (141, 128), (142, 0)]);
    assert_eq!(changes(1.25, 60.5), [(32, 255), (116, 193), (117, 128), (118, 0)]);
}

#[test]
#[allow(non_snake_case)]
fn testSectionsFollowTheVisibleItems() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_runtime::{display::Step, page::{Page, Surface}};
    let source = r##"
state items = [["id": 1, "count": 60, "color": "#3478F6"], ["id": 2, "count": 30, "color": "#FF9500"], ["id": 3, "count": 10, "color": "#34C759"], ["id": 4, "count": 0, "color": "#FF2D55"]]
state picked = ""
ZStack { PieChart(items, text: "1.2 GB").borderColor(.background).lineWidth(1).color(.text).tint(.white).frame(width: 300, height: 200).id("c").onChange { picked = newValue } }
"##;
    let libraries = Libraries::standard();
    for (count, expected) in [(60, vec!["60%", "30%", "10%"]), (5, vec![])] {
        let input = if count == 5 {
            source.replace(": 60,", ": 5,").replace(": 30,", ": 0,").replace(": 10,", ": 0,")
        } else {
            source.to_owned()
        };
        let bytes = loom_compiler::compile(
            &input,
            &Options {
                trust: loom_compiler::Trust::App,
                prelude: None,
                libraries: &libraries,
                resolver: None,
                source_id: None,
                lints: false,
                pixels: false,
            },
        ).unwrap().document.encoded().unwrap();
        let surface = Surface {
            viewport: Size { width: 300., height: 200. },
            reduces_motion: true,
            ..Surface::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let labels = scene.commands.iter().find_map(|cmd| cmd.pie_labels(snapshot.layout, scene)).unwrap();
        assert_eq!(labels.text, "1.2 GB");
        assert_eq!(labels.percentages.iter().map(|label| label.0.as_str()).collect::<Vec<_>>(), expected);
        let mut fills = Vec::new();
        let mut strokes = 0;
        for command in &scene.commands {
            if let Step::Path { frame, fill, stroke, .. } = &command.step {
                assert_eq!((frame.x, frame.y, frame.width, frame.height), (50., 0., 200., 200.));
                fills.extend(*fill);
                strokes += usize::from(stroke.is_some());
            }
        }
        let sections = if count == 5 { 1 } else { 3 };
        assert_eq!(strokes, sections * 3);
        assert_eq!(fills.len(), sections * 8);
        assert_ne!(fills.first(), fills.get(2));
    }
}

#[test]
fn a_row_that_scrolls_away_under_a_resting_pointer_hears_it() {
    use loom_runtime::controls::{Point, batch::{Input, TimedInput}, actions::Tap};
    use loom_runtime::page::{Page, Surface};
    let rows = |action: &str| compiled(&format!(r##"
state heard = ""
ScrollView {{ List(spacing: 0) {{ for i in range(40) key i {{
    Rect().fill("#204060").frame(height: 40).fillWidth(){action}
}} }} }}.fillWidth().fillHeight().id("list")
"##));
    let surface = Surface { viewport: Size { width: 200., height: 300. }, ..Surface::default() };
    let (rest, nowhere) = (Point { x: 100., y: 100. }, Point { x: 100., y: -50. });

    let bytes = rows("");
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let list = page.scroll_instance(Some("list")).unwrap();
    assert!(!page.hover_moves(rest, Some((list, 40.))).unwrap());

    let bytes = rows(r#".onHover { heard = heard + (hovering ? "+" : "-") + str(i) }"#);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    page.set_keeps_hovered(true);
    let send = |page: &mut Page<'_>, point, slide| {
        let input = TimedInput { time: 0., event: Input::HoverAction { point, slide } };
        page.step_inputs(&[], &[input], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
    };
    let heard = |page: &Page<'_>| {
        let session = page.snapshot().unwrap().session;
        session.values().text(session.state()[0]).unwrap()
    };
    assert!(!page.hover_moves(nowhere, None).unwrap());
    send(&mut page, Some(rest), None);
    let list = page.scroll_instance(Some("list")).unwrap();
    assert!(!page.hover_moves(rest, None).unwrap());
    assert!(!page.hover_moves(rest, Some((list, 10.))).unwrap());
    assert!(page.hover_moves(rest, Some((list, 40.))).unwrap());
    assert!(!page.hover_moves(rest, None).unwrap());
    send(&mut page, Some(rest), Some((list, 40.)));
    assert_eq!(heard(&page), "+2-2+3");
    assert!(!page.hover_moves(rest, Some((list, 40.))).unwrap());
    send(&mut page, None, None);
    assert_eq!(heard(&page), "+2-2+3-3");
}

#[test]
fn the_color_of_a_row_leaves_before_its_action() {
    use loom_runtime::controls::{Point, batch::{Change, Input, TimedInput}, actions::Tap};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r##"
Rect().background("#204060").frame(width: 200, height: 300).hoverColor("#ff0000").onHover { emit("hover", hovering) }
"##);
    let surface = Surface { viewport: Size { width: 200., height: 300. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let changes = |page: &mut Page<'_>, event| {
        page.step_inputs(&[], &[TimedInput { time: 0., event }], surface, &mut Room, |_, _, _| Tap::default()).unwrap().1.to_vec()
    };
    let point = Point { x: 100., y: 100. };
    let entered = changes(&mut page, Input::Hover { point, leave_local: None, content_changed: false });
    assert!(entered.iter().any(|change| matches!(change, Change::HoverColor(Some(_)))));
    let left = changes(&mut page, Input::LeaveLook);
    assert!(matches!(left[..], [Change::HoverColor(None)]), "{left:?}");
    assert!(changes(&mut page, Input::HoverAction { point: Some(point), slide: None }).is_empty());
    assert!(!changes(&mut page, Input::HoverAction { point: None, slide: None }).is_empty());
}

#[test]
fn a_hovered_row_that_the_host_removes_hears_it() {
    use loom_runtime::controls::{Point, batch::{Input, TimedInput}, actions::Tap};
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input as Value}, host::Effect};
    let bytes = compiled(r##"
state count = 40
ScrollView { List(spacing: 0) { for i in range(count) key i {
    Rect().fill("#204060").frame(height: 40).fillWidth().onHover { emit("hover", i, hovering) }
} } }.fillWidth().fillHeight()
"##);
    let surface = Surface { viewport: Size { width: 200., height: 300. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    page.set_keeps_hovered(true);
    let hover = |page: &mut Page<'_>, y| {
        let input = TimedInput { time: 0., event: Input::HoverAction { point: Some(Point { x: 100., y }), slide: None } };
        page.step_inputs(&[], &[input], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
        let session = page.snapshot().unwrap().session;
        session.effects().iter().filter(|effect| matches!(effect, Effect::Emit { .. })).count()
    };
    assert_eq!(hover(&mut page, 220.), 1);
    page.with_session(|session| session.step(&[Event::Set(SlotId(0), Value::Int(2))]).map(drop)).unwrap();
    page.step(&[], &[], surface, &mut Room).unwrap();
    assert_eq!(hover(&mut page, 20.), 2);
}

#[test]
fn the_total_of_a_pie_asks_for_frames_only_while_it_rolls() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = drawing_document(r##"
state label = "5.3 GB"
PieChart([["id": "a", "count": 1, "color": "#FF3B30"]], text: label).frame(width: 200, height: 200)
"##);
    let at = |now, reduces_motion| Surface { viewport: Size { width: 200., height: 200. }, now, reduces_motion, ..Surface::default() };
    for reduced in [false, true] {
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], at(1., reduced), &mut Lines).unwrap();
        let mut moves = |label: Option<&str>, now| {
            let events: Vec<_> = label.map(|label| Event::Set(SlotId(0), Input::Text(label))).into_iter().collect();
            page.step(&events, &[], at(now, reduced), &mut Lines).unwrap().moves_on
        };
        moves(None, 1.);
        assert!(!moves(None, 9.));
        assert_eq!(moves(Some("1.1 GB"), 10.), !reduced);
        assert_eq!(moves(None, 10.3), !reduced);
        assert_eq!(moves(Some("Empty"), 10.4), !reduced);
        assert_eq!(moves(None, 10.8), !reduced);
        assert!(!moves(None, 10.83));
        assert_eq!(moves(Some(""), 11.), !reduced);
        assert!(!moves(None, 11.43));
        assert!(!moves(Some(""), 12.));
    }
}

#[test]
fn pie_badges_distinguish_the_same_text_in_different_styles() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
    };
    let surface = Surface {
        viewport: Size { width: 300., height: 200. },
        reduces_motion: true,
        ..Surface::default()
    };
    let documents = ["", r#", "weight": "bold""#, r##", "color": "#FF3B30""##].map(|extra| {
        drawing_document(&format!(r##"
state items = [["id": "a", "count": 1, "color": "#FF3B30", "badge": ["33%  ", ["text": "1.2 GB"{extra}]]]]
PieChart(items, text: "").frame(width: 300, height: 200)
"##))
    });
    let pages = documents.each_ref().map(|bytes| {
        let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let event = Input::Hover { point: Point { x: 172., y: 160. }, leave_local: None, content_changed: false };
        page.step_inputs(
            &[], &[TimedInput { time: 0., event }], surface, &mut Lines, |_, _, _| Tap::default(),
        ).unwrap();
        page
    });
    let snapshots = pages.each_ref().map(|page| page.snapshot().unwrap());
    let [plain, bold, red] = snapshots.each_ref().map(|snapshot| {
        let scene = snapshot.display.drawing().unwrap();
        let labels = scene.commands.iter().find_map(|cmd| cmd.pie_labels(snapshot.layout, scene)).unwrap();
        assert_eq!(labels.bubbles[0].text, "33%  1.2 GB");
        labels.bubbles[0]
    });
    assert_ne!(plain, bold);
    assert_ne!(plain, red);
}

#[test]
fn pie_chart_hover_click_badge_and_particles_match_swift() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
    };
    let libraries = Libraries::standard();
    let compile = |source: &str| {
        loom_compiler::compile(
            source,
            &Options {
                trust: loom_compiler::Trust::App,
                prelude: None,
                libraries: &libraries,
                resolver: None,
                source_id: None,
                lints: false,
                pixels: false,
            },
        )
        .unwrap()
        .document
        .encoded()
        .unwrap()
    };
    let source = r##"
state items = [["id": "a", "count": 50, "color": "#FF3B30", "badge": "Photos", "particle": "star"], ["id": "b", "count": 30, "color": "#34C759", "badge": [["text": "30%", "weight": "medium"], "  ", ["text": "50 МБ", "weight": "bold", "size": 14, "color": "#34C759", "italic": true, "underline": true, "strike": true, "kern": 1.5]]], ["id": "c", "count": 20, "color": "#007AFF"]]
state picked = ""
ZStack { PieChart(items, text: "1.2 GB").borderColor(.background).lineWidth(1).color(.text).tint(.white).frame(width: 300, height: 200).id("c").onChange { picked = newValue } }
"##;
    let bytes = compile(source);
    let base = Surface {
        viewport: Size { width: 300., height: 200. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Lines).unwrap();
    for step in 1..=240 {
        let now = f64::from(step) / 60.;
        page.step(&[], &[], Surface { now, ..base }, &mut Lines).unwrap();
    }
    let angle_a = std::f64::consts::FRAC_PI_3 + std::f64::consts::PI * 0.5;
    let p0 = Point { x: 150. + angle_a.cos() * 65., y: 100. + angle_a.sin() * 65. };
    page.step_inputs(
        &[],
        &[TimedInput { time: 4., event: Input::Hover { point: p0, leave_local: None, content_changed: false } }],
        Surface { now: 4., ..base },
        &mut Lines,
        |_, _, _| Tap::default(),
    )
    .unwrap();
    for step in 1..=60 {
        let now = 4. + f64::from(step) / 60.;
        page.step(&[], &[], Surface { now, ..base }, &mut Lines).unwrap();
    }
    {
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let labels = scene.commands.iter().find_map(|cmd| cmd.pie_labels(snapshot.layout, scene)).unwrap();
        assert_eq!(labels.hovered, Some("a"));
        assert_eq!(labels.bubbles.len(), 1);
        assert_eq!(labels.bubbles[0].text, "Photos");
        assert!(labels.bubbles[0].spans.is_empty());
        assert!((labels.bubbles[0].opacity - 1.).abs() < 1e-6);
        assert_eq!(scene.arts.len(), 1);
        assert_eq!(scene.arts[0].as_ref(), "star");
        assert_eq!(labels.particles.len(), 1);
        let [x, y] = labels.bubbles[0].origin;
        let fills = StepFills::pie(
            labels,
            Frame { x: 0., y: 0., width: 300., height: 200. },
            |text, _, _, rounded| {
                if rounded {
                    Ok(Label { block: 0, width: text.len() as f64 * 8., height: 14., ascent: 11. })
                } else {
                    Ok(Label { block: 1, width: text.len() as f64 * 7., height: 15., ascent: 12. })
                }
            },
        )
        .unwrap();
        assert_eq!(fills.list().quads.len(), 1);
        let plate = fills.list().quads[0].shape.frame;
        assert_eq!((plate.width, plate.height), (6. * 7. + 16., 15. + 10.));
        assert_eq!((plate.x, plate.y), (x - plate.width / 2., y - plate.height / 2.));
    }
    page.step_inputs(
        &[],
        &[
            TimedInput { time: 5.01, event: Input::Press { point: p0 } },
            TimedInput { time: 5.02, event: Input::Release { point: p0, window_local: None, cancelled: false } },
        ],
        Surface { now: 5.02, ..base },
        &mut Lines,
        |_, _, _| Tap::default(),
    )
    .unwrap();
    {
        let snapshot = page.snapshot().unwrap();
        assert_eq!(snapshot.session.values().text(snapshot.session.state()[1]).unwrap(), "a");
    }
    page.step(&[], &[], Surface { now: 5.1, ..base }, &mut Lines).unwrap();
    let drifted_before = {
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let labels = scene.commands.iter().find_map(|cmd| cmd.pie_labels(snapshot.layout, scene)).unwrap();
        assert_eq!(labels.bubbles.len(), 1);
        assert!(labels.bubbles[0].opacity < 1.);
        labels.drifted
    };
    page.step(&[], &[], Surface { now: 5.5, inactive: true, ..base }, &mut Lines).unwrap();
    page.step(&[], &[], Surface { now: 65., inactive: false, ..base }, &mut Lines).unwrap();
    {
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let labels = scene.commands.iter().find_map(|cmd| cmd.pie_labels(snapshot.layout, scene)).unwrap();
        assert!((labels.drifted - drifted_before).abs() < 1e-9);
    }

    let point = Point { x: 176., y: 40. };
    let event = Input::Hover { point, leave_local: None, content_changed: false };
    page.step_inputs(
        &[],
        &[TimedInput { time: 65.1, event }],
        Surface { now: 65.1, ..base },
        &mut Lines,
        |_, _, _| Tap::default(),
    ).unwrap();
    page.step(&[], &[], Surface { now: 65.2, ..base }, &mut Lines).unwrap();
    {
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let labels = || scene.commands.iter().find_map(|cmd| cmd.pie_labels(snapshot.layout, scene)).unwrap();
        let pie = labels();
        assert_eq!(pie.hovered, Some("b"));
        let bubble = pie.bubbles[0];
        assert!(bubble.opacity > 0. && bubble.opacity < 1.);
        let frame = Frame { x: 0., y: 0., width: 300., height: 200. };
        let theme = &snapshot.layout.theme;
        let ink = packed(theme.token("text"), 1.);
        let label = |width| Label { block: 1, width, height: 15., ascent: 12. };
        let fills = StepFills::styled_pie(pie, frame, |text, size, _, rounded, spans| {
            if rounded {
                return Ok(label(14.));
            }
            let badge: Vec<_> = spans.iter().map(|span| {
                let piece = std::str::from_utf8(span.bytes.slice(text.as_bytes()).unwrap()).unwrap();
                let color = packed(theme.color(span.ink, "text"), 1.);
                (piece, span.size.unwrap_or(size.into()), span.weight.as_deref(), color)
            }).collect();
            assert_eq!(badge, [
                ("30%", 13., Some("medium"), ink),
                ("  ", 13., None, ink),
                ("50 МБ", 14., Some("bold"), 0x34c759ff),
            ]);
            assert_eq!((spans[0].flags, spans[0].kern), (0, 0.));
            assert_eq!((spans[2].flags, spans[2].kern), (7, 1.5));
            Ok(label(72.25))
        }).unwrap();
        assert_eq!(fills.list().quads[0].shape.frame.width, 89.);
        let line = fills.list().text.last().unwrap();
        assert!(line.tint.is_none());
        assert_eq!(line.opacity, bubble.opacity as f32);
        let plain = StepFills::pie(labels(), frame, |text, _, _, rounded| {
            if !rounded {
                assert_eq!(text, "30%  50 МБ");
            }
            Ok(label(60.))
        }).unwrap();
        assert_eq!(plain.list().text.last().unwrap().tint, Some(ink));
    }

    let disabled_bytes = compile(r##"
state items = [["id": "a", "count": 50, "color": "#FF3B30"]]
state picked = ""
ZStack { PieChart(items, text: "").frame(width: 300, height: 200).disabled(true).onChange { picked = newValue }.onTap { picked = "why" } }
"##);
    let mut disabled = Page::open_bytes(&disabled_bytes, Trust::App, &[], &[], Surface { reduces_motion: true, ..base }, &mut Lines).unwrap();
    disabled
        .step_inputs(
            &[],
            &[
                TimedInput { time: 0.01, event: Input::Press { point: p0 } },
                TimedInput { time: 0.02, event: Input::Release { point: p0, window_local: None, cancelled: false } },
            ],
            Surface { now: 0.02, reduces_motion: true, ..base },
            &mut Lines,
            |_, _, _| Tap::default(),
        )
        .unwrap();
    let snapshot = disabled.snapshot().unwrap();
    assert_eq!(snapshot.session.values().text(snapshot.session.state()[1]).unwrap(), "why");
}

#[test]
fn scene_body_query_reads_the_current_simulation() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let libraries = Libraries::standard();
    let source = r#"
import g3d
state height = 0
state speed = 0
state oriented = false
state missing = false
on key(code, down) {
    if down {
        g3d.gravity(0, 0, 0)
        g3d.setVelocity("ball", 0, 4, 0)
        g3d.push("ball", 0, 1, 0)
    } else {
        g3d.reset()
    }
}
on tick(dt) {
    let b = g3d.body("ball")
    height = b.position[1]
    speed = b.velocity[1]
    oriented = b.forward[2] == -1 && b.up[1] == 1 && b.right[0] == 1 && b.rotation[3] == 1 && b.awake && b.mass > 0
    missing = g3d.body("wall") == nil
}
Scene3D(gravity: [0,-10,0]) {
    Mesh(.sphere).position([0, 2, 0]).body3d(.dynamic).id("ball")
    Mesh(.box).id("wall")
}.frame(width: 64, height: 64)
"#;
    let bytes = loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &libraries,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface {
        viewport: Size {
            width: 64.,
            height: 64.,
        },
        ..Surface::default()
    };
    let bindings = [
        ("g3d.setVelocity", 4),
        ("g3d.gravity", 3),
        ("g3d.push", 4),
        ("g3d.reset", 0),
    ]
    .map(|(name, arity)| loom_runtime::host::NamedBinding {
        name,
        kind: loom_runtime::host::Kind::Action,
        access: Trust::App,
        min_arguments: arity,
        max_arguments: arity,
        replies: &[],
    });
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &bindings, surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes
        .prepare_frame(&page.snapshot().unwrap(), 1., true)
        .unwrap();
    let frame = page
        .step(&[], &[], Surface { now: 1. / 30., ..surface }, &mut Lines)
        .unwrap();
    let state = frame.session.state();
    let values = frame.session.values();
    assert!((1.98..2.).contains(&values.double(state[0]).unwrap()));
    assert!((-0.34..-0.33).contains(&values.double(state[1]).unwrap()));
    assert!(values.truth(state[2]).unwrap());
    assert!(values.truth(state[3]).unwrap());
    use loom_runtime::session::{Event, Input};
    for (down, now, expected) in [(true, 1. / 30., 5.), (false, 2. / 30., 0.)] {
        let frame = page
            .step(
                &[Event::Handler("key", &[Input::Text("up"), Input::Bool(down)])],
                &[],
                Surface { now, ..surface },
                &mut Lines,
            )
            .unwrap();
        assert_eq!(frame.session.effects().len(), if down { 3 } else { 1 });
        scenes.prepare_frame(&frame, 1., true).unwrap();
        let next = page
            .step(&[], &[], Surface { now: now + 1. / 30., ..surface }, &mut Lines)
            .unwrap();
        let values = next.session.values();
        let state = next.session.state();
        assert_eq!(values.double(state[1]), Some(expected));
        let velocity = next.session.scene_call("g3d.body", &[Input::Text("ball")], false, |v, body| {
            let loom_runtime::model::Value::Record(id) = body else { return None };
            let (keys, fields) = v.record(id).ok()?;
            let index = keys.iter().position(|&k| v.string(k).ok() == Some("velocity"))?;
            let loom_runtime::model::Value::List(items) = fields[index] else { return None };
            v.double(v.list(items).ok()?[1])
        }).unwrap();
        assert_eq!(velocity, Some(expected));
        assert!(next.session.scene_call("other.body", &[], false, |_, _| ()).is_err());
        if down {
            assert!(values.double(state[0]).unwrap() > 2.);
        } else {
            assert_eq!(values.double(state[0]), Some(2.));
        }
    }
}

#[test]
fn a_page_is_told_what_its_bodies_touch_and_when_they_rest() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::{
        page::{Page, Surface},
        session::Event,
    };
    let document = drawing_document(
        r#"
import g3d
state sensed = ""
state touched = ""
state impact = 0
state hits = 0
state slept = ""
on physicsSensorEnter3d(sensor, other) { sensed = "\(sensed)in \(sensor) \(other), " }
on physicsSensorExit3d(sensor, other) { sensed = "\(sensed)out \(sensor) \(other), " }
on physicsContactBegin3d(a, b, impulse) {
    touched = "\(touched)\(a == "ball" ? b : a) on, "
    impact = max(impact, impulse)
}
on physicsContactEnd3d(a, b) { touched = "\(touched)\(a == "ball" ? b : a) off, " }
on physicsContactImpulse3d(a, b, impulse) { if impulse > 0 { hits += 1 } }
on physicsWake3d(id) { slept = "\(slept)\(id) wakes, " }
on physicsSleep3d(id) { slept = "\(slept)\(id) sleeps, " }
on lift() { g3d.setVelocity("ball", 0, 3, 0) }
Scene3D(gravity: [0, -10, 0], shadows: false) {
    Mesh(.box).size([5, 0.3, 5]).position([0, -0.15, 0]).body3d(.static).id("floor")
    Mesh(.box).size([3, 0.2, 3]).position([0, 1.5, 0]).visible(false).body3d(.sensor).id("gate")
    Mesh(.box).size(0.6).position([0, 3, 0]).body3d(.dynamic).id("ball")
}.frame(width: 64, height: 64)
"#,
    );
    let surface = Surface {
        viewport: Size { width: 64., height: 64. },
        ..Surface::default()
    };
    let bindings = [loom_runtime::host::NamedBinding {
        name: "g3d.setVelocity",
        kind: loom_runtime::host::Kind::Action,
        access: Trust::App,
        min_arguments: 4,
        max_arguments: 4,
        replies: &[],
    }];
    let mut page = Page::open_bytes(&document, Trust::App, &[], &bindings, surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
    let mut heard = |frames: std::ops::Range<u32>, events: &[Event<'_>]| {
        for step in frames.clone() {
            let events = if step == frames.start { events } else { &[] };
            let surface = Surface { now: f64::from(step) / 60., ..surface };
            let frame = page.step(events, &[], surface, &mut Lines).unwrap();
            scenes.prepare_frame(&frame, 1., true).unwrap();
        }
        let frame = page.snapshot().unwrap();
        let (state, values) = (frame.session.state(), frame.session.values());
        let text = |i: usize| match state[i] {
            loom_runtime::model::Value::String(id) => values.string(id).unwrap().to_owned(),
            value => panic!("{value:?}"),
        };
        let number = |i: usize| values.double(state[i]).unwrap();
        ([text(0), text(1), text(4)], number(2) > 0., number(3) > 1.)
    };
    let fallen = ["in gate ball, out gate ball, ", "floor on, ", "ball sleeps, "];
    assert_eq!(heard(1..240, &[]), (fallen.map(str::to_owned), true, true));
    let lifted = [
        "in gate ball, out gate ball, ",
        "floor on, floor off, floor on, ",
        "ball sleeps, ball wakes, ball sleeps, ",
    ];
    assert_eq!(heard(240..480, &[Event::Handler("lift", &[])]).0, lifted);
}

fn drawing_document(source: &str) -> Vec<u8> {
    use loom_compiler::{Options, libraries::Libraries};
    loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    ).unwrap().document.encoded().unwrap()
}

#[test]
fn a_page_names_the_particles_that_rust_cannot_draw() {
    use loom_runtime::display::{Effect, Mixing, Step};
    use loom_runtime::page::{Page, Surface};
    for (particles, lost) in [
        ("birthRate: 30", false),
        ("style: \"spoiler\"", false),
        ("style: \"spoiler\", revealed: true", false),
        ("birthRate: 30, renderMode: \"additive\"", false),
        ("birthRate: 30, engine: \"spritekit\"", false),
        ("birthRate: 30, image: \"fire.sks\"", true),
        ("birthRate: 30, image: \"star\", spin: 90", false),
        ("birthRate: 30).mask(\"shimmer\"", false),
        ("birthRate: 30, renderMode: \"additive\").mask(\"shimmer\"", false),
    ] {
        let bytes = drawing_document(&format!("ZStack {{ Rect().frame(width: 40, height: 40).particles({particles}) }}.fillWidth().fillHeight()"));
        let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        if particles.contains("spin:") {
            assert!(scene.commands.iter().any(|c| matches!(c.step, Step::Spark { art: Some(_), .. })));
        }
        if particles.contains("additive") {
            assert!(scene.commands.iter().any(|c| matches!(c.step,
                Step::Group { effect: Effect::Mix(Mixing::Mode { index: 17, linear: false }), .. })));
        }
        if particles.contains("spritekit") {
            assert!(scene.commands.iter().any(|c| matches!(c.step,
                Step::Fill { shell, .. } if shell.frame.width == 8. && shell.frame.height == 8.)));
        }
        assert_eq!(scene.missing.iter().any(|&(e, key)| key == 82 && !snapshot.layout.draws_particles(e)), lost, "{particles}");
        assert_eq!(scene.missing.iter().any(|&(_, key)| key == 79), particles.contains("shimmer"), "{particles}");
    }
}

#[test]
fn sprite_particles_are_clipped_to_the_emitter_but_ordinary_particles_can_escape() {
    use loom_runtime::display::{Effect, Step};
    use loom_runtime::page::{Page, Surface};
    for engine in ["", "engine: \"spritekit\", count: 1, "] {
        let bytes = drawing_document(&format!(r#"ZStack {{
            Particles({engine}birthRate: 1, lifetime: 3, velocity: 20, direction: 0, size: 8).frame(width: 40, height: 40)
        }}.fillWidth().fillHeight()"#));
        let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        page.step(&[], &[], Surface { now: 1., ..surface }, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let dot = scene.commands.iter().position(|c| matches!(c.step, Step::Fill { shell, .. }
            if shell.frame.x == 66. && shell.frame.width == 8.)).unwrap();
        let clipped = scene.commands[..dot].iter().any(|c| matches!(c.step,
            Step::Group { effect: Effect::Clip(shell), end } if end as usize > dot
                && shell.frame.x == 30. && shell.frame.y == 30. && shell.frame.width == 40. && shell.frame.height == 40.));
        assert_eq!(clipped, !engine.is_empty());
    }
}

#[test]
fn particles_pause_in_an_inactive_window_and_go_on_without_a_jump() {
    use loom_runtime::page::{Page, Surface};
    for particles in ["birthRate: 6, lifetime: 20, velocity: 10", "style: \"spoiler\""] {
        let bytes = drawing_document(&format!("ZStack {{ Rect().frame(width: 40, height: 40).particles({particles}) }}.fillWidth().fillHeight()"));
        let shown = |times: &[(f64, bool)]| {
            let surface = |(now, inactive)| Surface { viewport: Size { width: 100., height: 100. }, now, inactive, ..Surface::default() };
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(times[0]), &mut Lines).unwrap();
            for &time in &times[1..] {
                page.step(&[], &[], surface(time), &mut Lines).unwrap();
            }
            let snapshot = page.snapshot().unwrap();
            let scene = snapshot.display.drawing().unwrap();
            format!("{:?} {:?}", scene.commands.iter().map(|command| command.step).collect::<Vec<_>>(), scene.specks)
        };
        let half = shown(&[(0., false), (0.5, false)]);
        assert_ne!(half, shown(&[(0., false), (0.75, false)]), "{particles}");
        assert_eq!(half, shown(&[(0., false), (0.5, false), (0.75, true), (4., true)]), "{particles}");
        assert_eq!(half, shown(&[(0., false), (0.25, false), (0.5, true), (4., true), (4.25, false), (4.5, false)]), "{particles}");
    }
}

#[test]
fn an_offset_ring_only_wakes_inside_the_window() {
    let ring = r#"RadialProgress("impossible", progress: 0.3)"#;
    assert_eq!(offset_wake(ring, 60., "y: 50", 1.5), None);
    assert_eq!(offset_wake(ring, 60., "y: 49", 1.5), Some(1. / 60.));
}

#[test]
fn a_wide_ring_can_reach_below_its_frame() {
    let ring = r#"RadialProgress("impossible", progress: 0.3).frame(width: 40, height: 20)"#;
    assert_eq!(offset_wake(ring, 60., "y: -40", 1.5), Some(1. / 60.));
    assert_eq!(offset_wake(ring, 60., "y: -61", 1.5), None);
}

#[test]
fn an_offset_shimmer_only_wakes_inside_the_window() {
    let shimmer = r##"Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ffffff"]).frame(width: 60, height: 60)"##;
    assert_eq!(offset_wake(shimmer, 200., "x: 135", 1.2), None);
    assert_eq!(offset_wake(shimmer, 200., "x: 129", 1.2), Some(1. / 60.));
}

fn offset_wake(mark: &str, size: f64, offset: &str, now: f64) -> Option<f64> {
    use loom_runtime::page::{Page, Surface};
    let bytes = drawing_document(&format!("ZStack {{ {mark}.offset({offset}) }}.frame(width: {size}, height: {size})"));
    let surface = Surface { viewport: Size { width: size, height: size }, renders_frames: true, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.step(&[], &[], Surface { now, ..surface }, &mut Lines).unwrap();
    snapshot.display.drawing().unwrap().next_wake()
}

#[test]
fn endless_marks_stand_still_in_an_inactive_window_and_resume_without_a_jump() {
    use loom_runtime::page::{Page, Surface};
    let marks = [
        r##"InfiniteProgress(nil, lineWidth: 4).color("#ff0000").frame(width: 40, height: 40)"##,
        r##"Spinner().color("#ff0000").frame(width: 40, height: 40)"##,
        r##"RadialProgress("fetching", progress: 0.3).frame(width: 40, height: 40)"##,
        r##"Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"]).frame(width: 40, height: 40)"##,
        r##"Rect().fill("#ff0000").frame(width: 10, height: 10).keyframes(x: [0, 100], duration: 2, curve: "linear", repeat: true)"##,
    ];
    let surface = |now, inactive| Surface {
        viewport: Size { width: 120., height: 60. },
        now,
        inactive,
        ..Surface::default()
    };
    let picture = |page: &Page<'_>| {
        use loom_runtime::display::Step;
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let steps: Vec<_> = scene.commands.iter().map(|command| command.step).collect();
        let paths: Vec<_> = steps
            .iter()
            .filter_map(|step| match *step {
                Step::Path { path, .. } => scene.outline(path)?.prefix().map(|(p, _)| (p.verbs, p.points)),
                _ => None,
            })
            .collect();
        format!("{steps:?} {paths:?} {:?} {:?}", scene.gradients, scene.stops)
    };
    for mark in marks {
        let bytes = drawing_document(&format!("ZStack(alignment: .topLeading) {{ {mark} }}.fillWidth().fillHeight()"));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0., false), &mut Lines).unwrap();
        page.step(&[], &[], surface(1.6, false), &mut Lines).unwrap();
        let earlier = picture(&page);
        page.step(&[], &[], surface(1.7, false), &mut Lines).unwrap();
        assert_ne!(picture(&page), earlier, "{mark}");
        let (moving, due) = page.motion_schedule();
        assert!(moving || due.is_finite(), "{mark} should schedule while active");
        page.step(&[], &[], surface(1.7, true), &mut Lines).unwrap();
        let held = picture(&page);
        let mut inactive_frames = 0usize;
        let mut now = 1.7;
        loop {
            let (moving, due) = page.motion_schedule();
            let next = if moving { now + 1. / 60. } else { due };
            if !next.is_finite() || next > 6.7 + 1e-6 {
                break;
            }
            now = next.max(now + 0.001);
            page.step(&[], &[], surface(now, true), &mut Lines).unwrap();
            inactive_frames += 1;
            if inactive_frames > 400 {
                break;
            }
        }
        assert_eq!(inactive_frames, 0, "{mark} asked for {inactive_frames} frames in 5s while inactive");
        assert_eq!(page.motion_schedule(), (false, f64::INFINITY), "{mark}");
        for time in [1.8, 2.05, 3.1] {
            page.step(&[], &[], surface(time, true), &mut Lines).unwrap();
            assert_eq!(page.motion_schedule(), (false, f64::INFINITY), "{mark} at {time}");
            assert_eq!(picture(&page), held, "{mark} drifted at {time}");
        }
        page.step(&[], &[], surface(3.1, false), &mut Lines).unwrap();
        assert_eq!(picture(&page), held, "{mark} jumped on resume");
        let (moving, due) = page.motion_schedule();
        assert!(moving || due.is_finite(), "{mark} did not resume");
        page.step(&[], &[], surface(3.2, false), &mut Lines).unwrap();
        assert_ne!(picture(&page), held, "{mark} stayed frozen after resume");
    }
}

#[test]
fn a_finite_move_finishes_while_endless_marks_stand_still_in_an_inactive_window() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state moved = false
VStack(alignment: .leading, spacing: 10) {
    Rect().fill("#ff0000").frame(width: 10, height: 10).offset(x: moved ? 40 : 0).animation(1).keyframes(opacity: [1, 0.6], duration: 2, curve: "linear", repeat: true)
    Rect().fill("#0000ff").frame(width: 10, height: 10).offset(x: moved ? 40 : 0).animation(0.4)
}
"##;
    let bytes = drawing_document(source);
    let surface = |now, inactive| Surface {
        viewport: Size { width: 200., height: 100. },
        now,
        inactive,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0., false), &mut Lines).unwrap();
    page.step(&[], &[], surface(0.1, false), &mut Lines).unwrap();
    page.step(&[], &[], surface(0.1, true), &mut Lines).unwrap();
    page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface(0.1, true), &mut Lines).unwrap();
    page.step(&[], &[], surface(0.2, true), &mut Lines).unwrap();
    let x_of = |page: &Page<'_>, red: bool| {
        use loom_runtime::display::{Effect, Step};
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let target = if red { [1., 0., 0., 1.] } else { [0., 0., 1., 1.] };
        let mut shift = 0.0;
        let mut stack = Vec::new();
        for (at, cmd) in scene.commands.iter().enumerate() {
            while stack.last().is_some_and(|&(end, _)| end == at as u32) {
                shift -= stack.pop().unwrap().1;
            }
            match cmd.step {
                Step::Group { effect: Effect::Transform(t), end } => {
                    shift += t.tx;
                    stack.push((end, t.tx));
                }
                Step::Fill { shell, color } if color == target => return shell.frame.x + shift,
                _ => {}
            }
        }
        panic!("rect not found");
    };
    assert!((x_of(&page, true) - 40.).abs() < 1., "mark should land immediately");
    assert!(x_of(&page, false) > 0. && x_of(&page, false) < 35., "card should still be moving: {}", x_of(&page, false));
    let mut frames = 0;
    let mut now = 0.2;
    while now < 3.0 {
        let (moving, due) = page.motion_schedule();
        let next = if moving { now + 1. / 60. } else { due };
        if !next.is_finite() || next > 3.0 {
            break;
        }
        now = next.max(now + 1. / 60.);
        page.step(&[], &[], surface(now, true), &mut Lines).unwrap();
        frames += 1;
    }
    assert!(frames > 0 && frames < 40, "frames={frames}");
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    assert!((x_of(&page, false) - 40.).abs() < 1.);
}

#[test]
fn an_infinite_ring_shows_a_new_progress_fraction_immediately_while_inactive() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state progress = 0.25
InfiniteProgress(progress, lineWidth: 4).frame(width: 40, height: 40)
"##;
    let bytes = drawing_document(source);
    let surface = |now, inactive| Surface {
        viewport: Size { width: 80., height: 80. },
        now,
        inactive,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0., false), &mut Lines).unwrap();
    page.step(&[], &[], surface(2.0, false), &mut Lines).unwrap();
    page.step(&[], &[], surface(2.0, true), &mut Lines).unwrap();
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    let before = {
        let s = page.snapshot().unwrap();
        let scene = s.display.drawing().unwrap();
        scene.outline(0).unwrap().prefix().unwrap().0.points
    };
    page.step(&[Event::Set(SlotId(0), Input::Double(0.75))], &[], surface(2.1, true), &mut Lines).unwrap();
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    let after = {
        let s = page.snapshot().unwrap();
        let scene = s.display.drawing().unwrap();
        scene.outline(0).unwrap().prefix().unwrap().0.points
    };
    assert_ne!(before, after);
}

#[test]
fn only_endless_marks_below_the_pause_root_stand_still_in_an_inactive_window() {
    use loom_runtime::page::{LoopPause, Page, Surface};
    let source = r##"
VStack(alignment: .leading, spacing: 10) {
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").frame(width: 10, height: 10).keyframes(x: [0, 100], duration: 2, curve: "linear", repeat: true)
    }.frame(width: 120, height: 10, alignment: .topLeading).id("inside")
    ZStack(alignment: .topLeading) {
        Rect().fill("#00ff00").frame(width: 10, height: 10).keyframes(x: [0, 100], duration: 2, curve: "linear", repeat: true)
    }.frame(width: 120, height: 10, alignment: .topLeading).id("outside")
}
"##;
    let bytes = drawing_document(source);
    let viewport = Size { width: 120., height: 40. };
    let surface = |now, inactive| Surface { viewport, now, inactive, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0., false), &mut Lines).unwrap();
    let xs = |page: &Page<'_>| {
        use loom_runtime::display::{Effect, Step};
        let x_of = |target: [f64; 4]| {
            let snapshot = page.snapshot().unwrap();
            let scene = snapshot.display.drawing().unwrap();
            let mut shift = 0.0;
            let mut stack = Vec::new();
            for (at, cmd) in scene.commands.iter().enumerate() {
                while stack.last().is_some_and(|&(end, _)| end == at as u32) {
                    shift -= stack.pop().unwrap().1;
                }
                match cmd.step {
                    Step::Group { effect: Effect::Transform(t), end } => {
                        shift += t.tx;
                        stack.push((end, t.tx));
                    }
                    Step::Fill { shell, color } if color == target => return (shell.frame.x + shift).round() as i32,
                    _ => {}
                }
            }
            panic!("rect not found");
        };
        (x_of([1., 0., 0., 1.]), x_of([0., 1., 0., 1.]))
    };
    page.step(&[], &[], surface(0.4, false), &mut Lines).unwrap();
    assert_eq!(xs(&page), (20, 20));
    page.set_loop_pause(LoopPause::Below("inside".into()));
    page.step(&[], &[], surface(0.4, true), &mut Lines).unwrap();
    assert_ne!(page.motion_schedule(), (false, f64::INFINITY));
    page.step(&[], &[], surface(1.0, true), &mut Lines).unwrap();
    assert_eq!(xs(&page), (20, 50));
    page.set_loop_pause(LoopPause::All);
    page.step(&[], &[], surface(1.0, true), &mut Lines).unwrap();
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    page.step(&[], &[], surface(5.0, true), &mut Lines).unwrap();
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    assert_eq!(xs(&page), (20, 50));
    page.set_loop_pause(LoopPause::None);
    page.step(&[], &[], surface(5.0, false), &mut Lines).unwrap();
    assert_eq!(xs(&page), (20, 50));
    page.step(&[], &[], surface(5.4, false), &mut Lines).unwrap();
    assert_eq!(xs(&page), (40, 70));
}

#[test]
fn curved_clip_on_a_group_uses_the_covering_fill() {
    use loom_render::{
        bindings::{PageScene, Prepared},
        vector::{VectorDrawing, path_bounds},
    };

    let render = |child: &str| -> Result<_, Error> {
        let bytes = drawing_document(&format!(r##"
Svg("""<svg viewBox='0 0 100 100'>
    <defs>
        <clipPath id='c'><circle cx='50' cy='50' r='35'/></clipPath>
        <clipPath id='box'><rect x='5' y='5' width='90' height='90'/></clipPath>
        <clipPath id='empty'/>
    </defs>
    <g clip-path='url(#c)' opacity='0.5'>{child}</g>
    <rect x='90' y='90' width='10' height='10' fill='#ff0000'/>
</svg>""").frame(width: 100, height: 100)
"##));
        let surface = PageSurface {
            viewport: Size { width: 100., height: 100. },
            ..Default::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = PageScene::new(&snapshot, Prepared::default());
        let frame = scene.frame();
        let (layer, op) = frame.display.layers.iter().enumerate().find_map(|(i, layer)| {
            frame.display.ops(i).iter().find_map(|&op| {
                matches!(op, Op::Vector { .. }).then_some((layer, op))
            })
        }).unwrap();
        let (pictures, trust) = frame.resources.vector_source(layer).unwrap();
        let drawing = VectorDrawing::from_op(pictures, op, trust)?;
        let list = drawing.list();
        let [path, next] = list.paths else { panic!() };
        assert_eq!(next.color, 0xff0000ff);
        let bounds = path_bounds(
            path.verbs.slice(list.verbs).unwrap(),
            path.coordinates.slice(list.coordinates).unwrap(),
            path.transform,
            false,
        )?;
        Ok((path.color, bounds.unwrap()))
    };
    let fill = "<rect width='100' height='100' fill='#2485d4'/>";
    let bounds = Frame { x: 15., y: 15., width: 70., height: 70. };
    for clip in ["", "clip-path='url(#box)'"] {
        let child = format!("<g {clip} opacity='0.5' transform='translate(2 3)'>{fill}</g>");
        assert_eq!(render(&child), Ok((0x2485d440, bounds)));
    }
    assert_eq!(render(&format!("{fill}{fill}")), Err(Error::Effect));
    for attr in [
        "transform='translate(30 0)'",
        "clip-path='url(#c)'",
        "clip-path='url(#empty)'",
        "filter='blur(1)'",
    ] {
        assert_eq!(render(&format!("<g {attr}>{fill}</g>")), Err(Error::Effect), "{attr}");
    }
}

#[test]
fn nested_pager_returns_to_the_selection_after_a_raw_scroll() {
    use loom_runtime::layout::tree::Kind;
    for (container, expected) in [("Pager(selection: $page)", 0.), ("ScrollView(.horizontal)", 240.)] {
        let source = format!(r#"
state page = 0
VStack {{
    {container} {{
        Text("A").frame(width: 320, height: 80)
        Text("B").frame(width: 320, height: 80)
    }}.frame(width: 320, height: 80)
}}
"#);
        let bytes = drawing_document(&source);
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let size = Size { width: 320., height: 160. };
        page.show(&mut session, &mut Lines, size).unwrap();
        let element = page.layout.tree.nodes.iter().position(|n| n.kind == Kind::HScroll).unwrap() as u32;
        assert!(page.scroll_by(element, 240.));
        page.show(&mut session, &mut Lines, size).unwrap();
        assert_eq!(page.layout.offset(element).x, expected, "{container}");
    }
}

#[test]
fn raised_children_in_loops_share_their_parents_stacking_order() {
    use loom_runtime::{display::{Scene, Step}, layout::tree::Kind};
    let bytes = drawing_document(r#"
ZStack {
    for i in [3, 1, 2] key i {
        if i > 0 {
            Rect().background(.white).frame(width: 10 + i, height: 20).zIndex(i)
        }
    }
    Rect().background(.white).frame(width: 20, height: 20).zIndex(2)
    Rect().background(.white).frame(width: 30, height: 20)
}
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let size = Size { width: 100., height: 100. };
    let mut page = PageLayout::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut display = Display::default();
    page.display(size, Grid::default(), &mut display);
    let widths = display.layers.iter()
        .filter(|layer| page.layout.n(layer.element).kind == Kind::Rect)
        .map(|layer| layer.frame.width).collect::<Vec<_>>();
    assert_eq!(widths, [30., 11., 12., 20., 13.]);
    let mut scene = Scene::default();
    page.scene(size, Grid::default(), &mut scene);
    let fills = scene.commands.iter().filter_map(|command| match command.step {
        Step::Fill { shell, .. } => Some(shell.frame.width),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!(fills, widths);
}

#[test]
fn a_vertical_list_that_bends_also_draws_the_rows_just_below_its_edge() {
    use loom_runtime::{display::{Scene, Step}, layout::tree::Kind};
    for (axis, modifier, bends, last) in [("", ".bendsBottom()", true, 78.), ("", ".bendsBottom(false)", false, 70.), ("(.horizontal)", ".bendsBottom()", false, 70.)] {
        let bytes = drawing_document(&format!(r#"
ScrollView{axis} {{
    VStack(spacing: 0) {{
        for i in range(40) key i {{ Rect().background(.white).frame(width: 60, height: 2) }}
    }}
}}.frame(width: 60, height: 72){modifier}
"#));
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let size = Size { width: 60., height: 72. };
        let mut page = PageLayout::default();
        page.show(&mut session, &mut Lines, size).unwrap();
        let scroll = page.layout.tree.nodes.iter().position(|n| matches!(n.kind, Kind::Scroll | Kind::HScroll)).unwrap() as u32;
        assert_eq!(page.bends_bottom(scroll), bends);
        let mut scene = Scene::default();
        page.scene(size, Grid::default(), &mut scene);
        let rows = scene.commands.iter().filter_map(|command| match command.step {
            Step::Fill { shell, .. } => Some(shell.frame.y),
            _ => None,
        });
        assert_eq!(rows.fold(0., f64::max), last, "{axis} {modifier}");
    }
}

#[test]
fn ascii_cells_use_the_desktop_masks_and_the_physical_pixel_grid() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static MASKS: AtomicUsize = AtomicUsize::new(0);
    fn mask(c: char, [w, h]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
        assert!(bold);
        assert!(matches!((w, h), (6, 10) | (12, 20)));
        MASKS.fetch_add(1, Ordering::Relaxed);
        let mut alpha = vec![0; w * h];
        if c != ' ' {
            for row in alpha.chunks_exact_mut(w) {
                row[w / 2] = 255;
            }
        }
        Some(alpha)
    }

    let bytes = loom_compiler::compile(
        r##"Scene3D(camera: .perspective(fov: 50, position: [0, 0, 4], target: [0, 0, 0])) {
            Mesh(.box).size(2).material(.unlit("#ffffff")).ascii(.glow)
        }.ascii(true, cell: [6, 10], ramp: " .#", bold: true, background: "#123456")
        .frame(width: 96, height: 80)"##,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface {
        viewport: Size { width: 96., height: 80. },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.glyph_mask = Some(mask);
    for scale in [1, 2] {
        let before = MASKS.load(Ordering::Relaxed);
        scenes.prepare_frame(&page.snapshot().unwrap(), scale as f64, true).unwrap();
        let image = &scenes.images()[0];
        assert_eq!([image.width, image.height], [96 * scale, 80 * scale]);
        assert!(image.pixels.chunks_exact(4).any(|p| p != &image.pixels[..4]));
        assert!(MASKS.load(Ordering::Relaxed) > before);
    }
}

#[test]
fn a_layer_effect_reads_what_lies_below_the_clip_around_it() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_runtime::{display::Step, page::{Page, Surface}};

    let bytes = loom_compiler::compile(
        r##"shader lifted """
LOOM_LAYER_EFFECT(lifted) {
    return layer.sample(position + float2(0.0, 40.0));
}
"""

ZStack(alignment: .top) {
    ZStack(alignment: .top) {
        Rectangle().fill("#ff0000").frame(width: 40, height: 30).offset(y: 45)
        Rectangle().fill("#00ff00").frame(width: 40, height: 30).offset(y: 300)
    }.frame(width: 40, height: 80, alignment: .top).shader("lifted")
}.frame(width: 40, height: 40, alignment: .top).clip()"##,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface { viewport: Size { width: 40., height: 40. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    let colors: Vec<_> = snapshot
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .filter_map(|command| match command.step {
            Step::Fill { color, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(colors, [[1., 0., 0., 1.]]);
}

#[test]
fn what_animates_inside_a_panel_of_a_scene_moves_with_the_page() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_runtime::{
        display::{Display, Grid, Step},
        page::{Page, Surface},
        session::Event,
    };

    let bytes = loom_compiler::compile(
        r##"state wide = 20
on grow() { wide = 60 }
Scene3D(camera: .ortho(size: 4, position: [0,0,10]), shadows: false) {
    Panel3D(.texture, width: 2, depth: .front) {
        ZStack(alignment: .leading) {
            Rectangle().fill("#ff0000").frame(width: wide, height: 32).animation(duration: 1, curve: .linear)
        }.frame(width: 80, height: 32, alignment: .leading)
    }
}.frame(width: 128, height: 128)"##,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let mut surface = Surface { viewport: Size { width: 128., height: 128. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let width = |page: &Page<'_>| {
        let snapshot = page.snapshot().unwrap();
        let panels = (0..snapshot.session.instances().len()).filter_map(|i| Display::panel(snapshot.layout, i, Grid::default()));
        let mut fills = panels.flat_map(|panel| {
            let commands = &panel.drawing().unwrap().commands;
            commands.iter().filter_map(|c| if let Step::Fill { shell, .. } = c.step { Some(shell.frame.width) } else { None }).collect::<Vec<_>>()
        });
        fills.next().unwrap()
    };
    assert_eq!(width(&page), 20.);
    page.step(&[Event::Handler("grow", &[])], &[], surface, &mut Lines).unwrap();
    assert_eq!(width(&page), 20.);
    surface.now = 0.5;
    page.step(&[], &[], surface, &mut Lines).unwrap();
    assert!((width(&page) - 40.).abs() < 0.5, "{}", width(&page));
    surface.now = 2.;
    page.step(&[], &[], surface, &mut Lines).unwrap();
    assert_eq!(width(&page), 60.);
}

#[test]
fn a_layer_effect_of_the_document_is_handed_over_as_a_program_once() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};

    let bytes = loom_compiler::compile(
        r##"shader hidden """
LOOM_LAYER_EFFECT(hidden) {
    return half4(layer.sample(position)) * u.args[0].x;
}
"""

VStack {
    Rectangle().fill("#ffffff").frame(width: 40, height: 40).shader("hidden", 0.5)
    Rectangle().fill("#ffffff").frame(width: 40, height: 40).shader("hidden", 1)
    Rectangle().fill("#ffffff").frame(width: 40, height: 40).shader("tint", "#ff0000")
}"##,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface { viewport: Size { width: 96., height: 200. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
    let shown: Vec<_> = scenes.effects().iter().map(|effect| (&*effect.name, effect.words.is_empty(), effect.reaches)).collect();
    assert_eq!(shown, [("hidden", false, true), ("tint", true, false)]);
}

#[test]
fn particles_of_a_scene_are_drawn_with_the_masks_of_their_glyphs() {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};

    fn mask(c: char, size: [usize; 2], bold: bool) -> Option<Vec<u8>> {
        assert_eq!((c, size, bold), ('●', [40, 64], false));
        Some(vec![255; 40 * 64])
    }

    let bytes = loom_compiler::compile(
        r##"Scene3D(camera: .perspective(fov: 50, position: [0, 0, 4], target: [0, 0, 0]), background: "#000000") {
            Particles3D(count: 40, area: [1, 1, 0.1], life: [1, 2], size: [0.2, 0.1], color: ["#ffffff", "#ffffff"], glyphs: "●", lit: false, seed: 7)
        }.frame(width: 96, height: 80)"##,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap();
    let surface = Surface { viewport: Size { width: 96., height: 80. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let bright = |glyphs| {
        let mut scenes = ScenePictures::default();
        scenes.glyph_mask = glyphs;
        scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
        scenes.images()[0].pixels.chunks_exact(4).filter(|p| p[0] > 200).count()
    };
    assert_eq!(bright(None), 0);
    assert!(bright(Some(mask)) > 50);
}

#[test]
fn expired_timer_keeps_its_final_disc_in_the_display() {
    use loom_runtime::display::{Scene, Step};
    let bytes = drawing_document(r##"
FireTimer(deadline: 1, timeout: 1, colors: ["#00FF00", "#FF0000"], disc: 36).frame(width: 50, height: 50)
"##);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 50., height: 50. };
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut scene = Scene::default();
    page.scene(size, Grid::default(), &mut scene);
    let discs = scene.commands.iter().filter_map(|command| match command.step {
        Step::Fill { shell, color } => Some((shell.frame, shell.radii, color)),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!(discs, [(Frame { x: 7., y: 7., width: 36., height: 36. }, [18.; 4], [1., 0., 0., 1.])]);
}

#[test]
fn game_camera_zooms_children_but_keeps_the_clipped_background_fixed() {
    use loom_runtime::display::{Effect, Scene, Step};
    let bytes = drawing_document(r##"
Physics(bounds: false, world: [1008, 192], camera: .follow("hero", zoom: 1.25)) {
    Rect().background("#FF0000").frame(width: 16, height: 16).offset(x: 80, y: 90).id("hero")
}.frame(width: 368, height: 240).background("#00FF00").clip()
"##);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 368., height: 240. };
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut scene = Scene::default();
    page.scene(size, Grid::default(), &mut scene);
    let commands = &scene.commands;
    let (start, end, zoom) = commands.iter().enumerate().find_map(|(i, cmd)| match cmd.step {
        Step::Group { effect: Effect::Transform(t), end } if t.a == 1.25 => Some((i, end as usize, t)),
        _ => None,
    }).unwrap();
    assert_eq!(zoom.d, 1.25);
    assert!(commands[..start].iter().any(|cmd| matches!(cmd.step, Step::Fill { color: [0., 1., 0., 1.], .. })));
    assert!(commands[start..end].iter().any(|cmd| matches!(cmd.step, Step::Fill { color: [1., 0., 0., 1.], .. })));
}

#[test]
fn a_depth_that_comes_and_goes_changes_the_stacking_order_both_times() {
    use loom_runtime::{display::Scene, layout::tree::Kind, session::Event, session::Input as Value, model::SlotId};
    let bytes = drawing_document(r#"
state depth = 0
ZStack {
    for i in [1] key i {
        if i > 0 {
            Rect().background(.white).frame(width: 30, height: 20).zIndex(depth)
        }
    }
    Rect().background(.white).frame(width: 20, height: 20)
}
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let size = Size { width: 100., height: 100. };
    let mut page = PageLayout::default();
    let mut display = Display::default();
    let mut scene = Scene::default();
    for (depth, widths) in [(0, [30., 20.]), (1, [20., 30.]), (0, [30., 20.]), (-1, [30., 20.]), (2, [20., 30.])] {
        session.step(&[Event::Set(SlotId(0), Value::Int(depth))]).unwrap();
        page.show(&mut session, &mut Lines, size).unwrap();
        page.display(size, Grid::default(), &mut display);
        let drawn = display.layers.iter()
            .filter(|layer| page.layout.n(layer.element).kind == Kind::Rect)
            .map(|layer| layer.frame.width).collect::<Vec<_>>();
        assert_eq!(drawn, widths, "depth {depth}");
        page.scene(size, Grid::default(), &mut scene);
    }
}

#[test]
fn fixed_ticks_apply_forces_before_each_substep_and_the_camera_tick() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};

    let bytes = drawing_document(r#"
import g3d
state ticks = 0
state before = 0
state after = 0
state stamp = 0
on fixedTick(dt) {
    ticks += 1
    before = g3d.body("ball").velocity[0]
    stamp = g3d.fixedTime()
    g3d.force("ball", [60, 0, 0])
}
on tick(dt) { after = g3d.body("ball").velocity[0] }
Scene3D(gravity: [0, 0, 0], tickHz: 60) {
    Mesh(.sphere).body3d(.custom, mass: 1, linearDamping: 0).id("ball")
}.frame(width: 64, height: 64)
"#);
    let surface = Surface {
        viewport: Size { width: 64., height: 64. },
        ..Surface::default()
    };
    let bindings = [loom_runtime::host::NamedBinding {
        name: "g3d.force",
        kind: loom_runtime::host::Kind::Action,
        access: Trust::App,
        min_arguments: 2,
        max_arguments: 3,
        replies: &[],
    }];
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &bindings, surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
    for (now, ticks, stamp) in [(1. / 30., 2., 0.0333), (1. / 20., 3., 0.05)] {
        let frame = page.step(&[], &[], Surface { now, ..surface }, &mut Lines).unwrap();
        let state = frame.session.state();
        let values = frame.session.values();
        assert_eq!(values.double(state[0]), Some(ticks));
        assert_eq!(values.double(state[1]), Some(ticks - 1.));
        assert_eq!(values.double(state[2]), Some(ticks));
        assert_eq!(values.double(state[3]), Some(stamp));
        scenes.prepare_frame(&frame, 1., true).unwrap();
    }
}

#[test]
fn slow_fixed_ticks_stop_the_game_and_its_physics_goes_on() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};

    let bytes = drawing_document(r#"
import g3d
state ticks = 0
state height = 2.0
on fixedTick(dt) { ticks += 1 }
on tick(dt) { height = g3d.position("box")[1] }
Scene3D(tickHz: 60) {
    Mesh(.plane).size([10, 1, 10]).body3d(.static)
    Mesh(.box).position([0, 2, 0]).body3d(.custom).id("box")
}.frame(width: 64, height: 64)
"#);
    let surface = Surface {
        viewport: Size { width: 64., height: 64. },
        ..Surface::default()
    };
    for (seconds, ticks) in [(0.005, 38), (0.003, 120)] {
        let mut page = Page::open_bytes(&bytes, Trust::User, &[], &[], surface, &mut Lines).unwrap();
        let mut scenes = ScenePictures::default();
        scenes.draw_seconds = Some(seconds);
        scenes.prepare(&page.snapshot().unwrap(), 1.).unwrap();
        for frame in 1..=120 {
            let now = f64::from(frame) / 60.;
            let frame = page.step(&[], &[], Surface { now, ..surface }, &mut Lines).unwrap();
            scenes.prepare(&frame, 1.).unwrap();
        }
        let frame = page.snapshot().unwrap();
        let state = frame.session.state();
        let values = frame.session.values();
        assert_eq!(values.double(state[0]), Some(f64::from(ticks)));
        assert!(values.double(state[1]).unwrap() < 1.);
    }
}

#[test]
fn outgoing_children_use_the_containers_local_bounds_and_separate_background() {
    use loom_runtime::page::{Page, Surface};
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 200.,
        },
        ..Surface::default()
    };
    for (style, background) in [
        ("", false),
        (".clip()", false),
        (r##".background("#ffffff").cornerRadius(12).clip()"##, true),
    ] {
        let bytes = drawing_document(&format!(
            r##"
ZStack {{
    ZStack {{
        Rect().fill("#4488cc").frame(width: 20, height: 25)
    }}.frame(width: 100, height: 80){style}.contentTransition("pushFromRight")
}}.fillWidth().fillHeight()
"##
        ));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let swaps = snapshot.display.drawing().unwrap().swaps();
        assert_eq!(swaps.len(), 1);
        let (bounds, painted) = swaps[0].snapshot.unwrap();
        assert_eq!(
            (bounds.x, bounds.y, bounds.width, bounds.height),
            (50., 60., 100., 80.)
        );
        assert_eq!(painted, background);
    }
}

#[test]
fn a_swap_knows_the_shape_of_its_container_and_only_children_are_redrawn() {
    use loom_runtime::page::{Page, Surface};
    let surface = Surface { viewport: Size { width: 200., height: 200. }, ..Surface::default() };
    for (body, live, shell) in [
        (r##"ZStack { Rect().fill("#4488cc").frame(width: 20, height: 25) }.frame(width: 100, height: 80).cornerRadius(12)"##, true, Some(([50., 60., 100., 80.], 12.))),
        (r#"Text("Hello")"#, false, None),
    ] {
        let bytes = drawing_document(&format!("ZStack {{ {body}.opacity(0.5).contentTransition(\"flip\") }}.fillWidth().fillHeight()"));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let [swap] = snapshot.display.drawing().unwrap().swaps() else { panic!("{body}") };
        assert_eq!(swap.live, live, "{body}");
        if let Some((frame, radius)) = shell {
            let found = swap.shell.frame;
            assert_eq!([found.x, found.y, found.width, found.height], frame);
            assert_eq!(swap.shell.radii, [radius; 4]);
        }
    }
}

#[test]
fn a_swap_inside_a_rounded_clip_keeps_the_parts_of_its_old_side() {
    use loom_runtime::page::{Page, Surface};
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 200.,
        },
        ..Surface::default()
    };
    for (own, outer, live) in [
        ("", "", false),
        (".clip()", ".clip()", false),
        (".cornerRadius(12).clip()", "", true),
        ("", ".cornerRadius(12).clip()", true),
        ("", ".opacity(0.5)", true),
    ] {
        let bytes = drawing_document(&format!(
            r##"
ZStack {{
    ZStack {{
        ZStack {{
            Rect().fill("#4488cc").frame(width: 20, height: 25)
            Rect().fill("#cc8844").frame(width: 10, height: 15).preventsCapture()
        }}.frame(width: 100, height: 80){own}.contentTransition("flipOrFade")
    }}.frame(width: 120, height: 100){outer}
}}.fillWidth().fillHeight()
"##
        ));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        assert!(scene.guarded);
        assert_eq!(scene.swaps().len(), 1);
        let parts: Vec<_> = scene.swap_parts_of(0).map(|part| (part.guarded, part.range.count > 0)).collect();
        assert_eq!(parts, [(false, true), (false, true), (true, true)]);
        let bytes = drawing_document(&format!(
            r##"
ZStack {{
    ZStack {{
        ZStack {{
            Rect().fill("#4488cc").frame(width: 20, height: 25)
        }}.frame(width: 100, height: 80){own}.contentTransition("flipOrFade")
    }}.frame(width: 120, height: 100){outer}
}}.fillWidth().fillHeight()
"##
        ));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        assert_eq!((scene.swaps()[0].live, scene.swap_parts().len()), (live, usize::from(live)), "{own} {outer}");
    }
}

#[test]
fn a_text_on_a_path_reads_its_path_and_travels_with_the_clock() {
    use loom_runtime::{display::TextPath, page::{Page, Surface}};
    let surface = Surface { viewport: Size { width: 200., height: 200. }, ..Surface::default() };
    let path = |arguments: &str| {
        let bytes = drawing_document(&format!(r#"ZStack {{ Text("Path").alongPath({arguments}) }}.fillWidth().fillHeight()"#));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        page.step(&[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.step(&[], &[], Surface { now: 0.5, ..surface }, &mut Lines).unwrap();
        (0..snapshot.layout.layout.tree.nodes.len() as u32).find_map(|at| snapshot.layout.text_path(at)).map(|(path, travelled)| (path.clone(), travelled))
    };
    let own = TextPath { rect: None, radius: 0., offset: 0., speed: 0., inset: 0., is_centered: false, copies: 1, tracking: 0. };
    assert_eq!(path(r#"rect: [1, 2, 0, 4], radius: -3, repeat: 0"#), Some((own.clone(), 0.)));
    assert_eq!(
        path(r#"rect: [1, 2, 30, 40], radius: 5, offset: 6, speed: 7, inset: 8, anchor: "center", repeat: 90, tracking: 2000"#),
        Some((TextPath { rect: Some([1., 2., 30., 40.]), radius: 5., offset: 6., speed: 7., inset: 8., is_centered: true, copies: 8, tracking: 1000. }, 3.5))
    );
}

#[test]
fn text_along_a_path_pauses_and_resumes_without_a_jump() {
    use loom_runtime::page::{Page, Surface};
    let surface = Surface { viewport: Size { width: 200., height: 160. }, ..Surface::default() };
    let bytes = drawing_document(r#"ZStack { Text("Along the edge").font(size: 14).frame(width: 140, height: 100).alongPath(radius: 20, speed: 40) }.frame(width: 200, height: 160)"#);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface { now: 1., ..surface }, &mut Lines).unwrap();
    let mut advance = |now, inactive, reduces_motion| {
        let frame = Surface { now, inactive, reduces_motion, ..surface };
        let snapshot = page.step(&[], &[], frame, &mut Lines).unwrap();
        let distance = (0..snapshot.layout.layout.tree.nodes.len() as u32)
            .find_map(|element| snapshot.layout.text_path(element)).unwrap().1;
        (distance, page.motion_schedule().0)
    };
    assert_eq!(advance(1., false, false), (0., true));
    assert_eq!(advance(1.5, false, false), (20., true));
    assert_eq!(advance(2., true, false), (20., false));
    assert_eq!(advance(9., false, false), (20., true));
    assert_eq!(advance(10., false, true), (20., false));
}

#[test]
fn a_text_roll_sleeps_until_the_digits_move() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = drawing_document(r#"
state waits = true
state start = 0.0
VStack(alignment: .leading) { Text("128").roll(pending: waits, at: start, delay: 0.5, duration: 1) }.padding(20)
"#);
    let surface = Surface { viewport: Size { width: 320., height: 160. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut frame = |now, events: &[Event<'_>]| {
        page.step(events, &[], Surface { now, ..surface }, &mut Lines).unwrap();
        page.motion_schedule()
    };
    let idle = (false, f64::INFINITY);
    assert_eq!(frame(1., &[]), idle);
    assert_eq!(frame(2., &[]), idle);
    let start = [Event::Set(SlotId(0), Input::Bool(false)), Event::Set(SlotId(1), Input::Double(3.))];
    assert_eq!(frame(3., &start), (false, 3.5));
    assert!(frame(3.5, &[]).0);
    assert!(frame(4.4, &[]).0);
    assert_eq!(frame(4.5, &[]), idle);
    assert_eq!(frame(5., &[]), idle);
    assert_ne!(frame(6., &[Event::Set(SlotId(1), Input::Double(6.))]), idle);
    assert_eq!(frame(6.7, &[Event::Set(SlotId(1), Input::Double(0.))]), idle);
}

#[test]
fn text_along_a_path_keeps_its_distance_for_color_and_restarts_for_inset() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = drawing_document(r##"
state red = false
state wide = 0
ZStack { Text("Loop").font(size: 14).foreground(red ? "#ff0000" : "text").frame(width: 140, height: 100).alongPath(radius: 20, speed: 40, inset: wide) }.frame(width: 200, height: 160)
"##);
    let surface = Surface { viewport: Size { width: 200., height: 160. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut distance = |now, events: &[Event<'_>]| {
        let snapshot = page.step(events, &[], Surface { now, ..surface }, &mut Lines).unwrap();
        (0..snapshot.layout.layout.tree.nodes.len() as u32)
            .find_map(|element| snapshot.layout.text_path(element)).unwrap().1
    };
    assert_eq!(distance(0., &[]), 0.);
    assert_eq!(distance(1., &[]), 40.);
    assert_eq!(distance(1.5, &[Event::Set(SlotId(0), Input::Bool(true))]), 60.);
    assert_eq!(distance(2., &[Event::Set(SlotId(1), Input::Int(4))]), 0.);
}

#[test]
fn text_along_a_path_holds_at_zero_speed_and_matches_the_offset() {
    use loom_runtime::page::{Page, Surface};
    let surface = Surface { viewport: Size { width: 200., height: 160. }, ..Surface::default() };
    let path = |args: &str, modifier: &str| {
        let bytes = drawing_document(&format!(
            r#"ZStack {{ Text("Along the edge").font(size: 14).frame(width: 140, height: 100).alongPath({args}) }}.frame(width: 200, height: 160){modifier}"#
        ));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface { now: 1., ..surface }, &mut Lines).unwrap();
        page.step(&[], &[], Surface { now: 1., ..surface }, &mut Lines).unwrap();
        let snapshot = page.step(&[], &[], Surface { now: 1.5, ..surface }, &mut Lines).unwrap();
        let (spec, travelled) = (0..snapshot.layout.layout.tree.nodes.len() as u32)
            .find_map(|element| snapshot.layout.text_path(element)).unwrap();
        let places = spec.places([140., 100.], travelled);
        let points = (0..12).map(|i| {
            let at = places(4. + 8. * i as f64, 0);
            (at.point, at.angle)
        }).collect::<Vec<_>>();
        drop(places);
        (points, page.motion_schedule())
    };
    let (travelling, wake) = path("radius: 20, speed: 40", "");
    assert!(wake.0);
    assert_eq!(travelling, path("radius: 20, offset: 20", "").0);
    assert_eq!(path("radius: 20, speed: 40", ".speed(0)").1, (false, f64::INFINITY));
}

#[test]
fn a_path_keeps_its_numbers_inside_their_limits() {
    use loom_runtime::{display::TextPath, page::{Page, Surface}};
    let bytes = drawing_document(r#"Text("Path").alongPath(speed: 99999.0, repeat: 20, radius: -4.0, anchor: "center")"#);
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface::default(), &mut Lines).unwrap();
    let snapshot = page.snapshot().unwrap();
    let found = (0..snapshot.layout.layout.tree.nodes.len() as u32).find_map(|at| snapshot.layout.text_path(at)).map(|(path, _)| path.clone());
    let expected = TextPath { rect: None, radius: 0., offset: 0., speed: 10_000., inset: 0., is_centered: true, copies: 8, tracking: 0. };
    assert_eq!(found, Some(expected));
}

#[test]
fn text_along_a_path_wakes_only_when_the_path_can_reach_the_window() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let surface = Surface { viewport: Size { width: 200., height: 160. }, ..Surface::default() };
    let bytes = drawing_document(r#"
state left = 900
ZStack { Text("Along the edge").font(size: 14).frame(width: 140, height: 100).alongPath(radius: 20, speed: 40, rect: [left, 0, 80, 80]) }.frame(width: 200, height: 160)
"#);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut show = |now, changes: &[Event<'_>]| {
        page.step(changes, &[], Surface { now, ..surface }, &mut Lines).unwrap();
        page.motion_schedule().0
    };
    assert!(!show(1., &[]));
    assert!(show(2., &[Event::Set(SlotId(0), Input::Int(0))]));
    assert!(show(2.5, &[]));
    assert!(!show(3., &[Event::Set(SlotId(0), Input::Int(900))]));
    let bytes = drawing_document(r#"ZStack { Text("Along the edge").font(size: 14).frame(width: 140, height: 100).alongPath(radius: 20, speed: 40, rect: [900, 0, 80, 80]) }.frame(width: 200, height: 160)"#);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    page.step(&[], &[], Surface { now: 1., ..surface }, &mut Lines).unwrap();
    assert!(!page.motion_schedule().0);
    let bytes = drawing_document(r#"ZStack { Text("Along the edge").font(size: 14).frame(width: 140, height: 100).alongPath(radius: 20, speed: 40, rect: [900, 0, 80, 80]) }.frame(width: 200, height: 160).offset(x: -900)"#);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    page.step(&[], &[], Surface { now: 1., ..surface }, &mut Lines).unwrap();
    assert!(page.motion_schedule().0);
}

#[test]
fn a_text_roll_stops_when_its_text_changes_but_not_for_tint() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = drawing_document(r##"
state value = "128"
state tint = "#ff0000"
VStack(alignment: .leading) { Text(value).color(tint).roll(at: 10, duration: 1) }.padding(20)
"##);
    let surface = Surface { viewport: Size { width: 320., height: 160. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut frame = |now, events: &[Event<'_>]| {
        page.step(events, &[], Surface { now, ..surface }, &mut Lines).unwrap();
        page.motion_schedule()
    };
    assert!(frame(10., &[]).0);
    assert!(frame(10.2, &[Event::Set(SlotId(1), Input::Text("#00ff00"))]).0);
    assert_eq!(frame(10.4, &[Event::Set(SlotId(0), Input::Text("129"))]), (false, f64::INFINITY));
    assert_eq!(frame(10.5, &[]), (false, f64::INFINITY));
}

#[test]
fn a_text_roll_keeps_moving_for_a_span_tint_and_restarts_at_a_new_time() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = drawing_document(r##"
state value = "128"
state tint = "#ff0000"
state start = 10.0
VStack(alignment: .leading) { Text(spans: [["text": value, "color": tint]]).roll(at: start, duration: 1) }.padding(20)
"##);
    let surface = Surface { viewport: Size { width: 320., height: 160. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut frame = |now, events: &[Event<'_>]| {
        page.step(events, &[], Surface { now, ..surface }, &mut Lines).unwrap();
        page.motion_schedule()
    };
    assert!(frame(10., &[]).0);
    assert!(frame(10.2, &[Event::Set(SlotId(1), Input::Text("#00ff00"))]).0);
    assert_eq!(frame(10.4, &[Event::Set(SlotId(0), Input::Text("129"))]), (false, f64::INFINITY));
    assert_eq!(frame(10.5, &[]), (false, f64::INFINITY));
    assert!(frame(11., &[Event::Set(SlotId(2), Input::Double(11.))]).0);
    assert!(frame(11.5, &[]).0);
    assert_eq!(frame(12., &[]), (false, f64::INFINITY));
}

#[test]
fn changing_a_scaled_label_shapes_the_destination_text_before_the_move() {
    use loom_render::page_text::PageText;
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = drawing_document(
        r#"
state filled = true
ZStack(alignment: .topLeading) {
    Text(filled ? "Host" : "Example address").lineLimit(1)
        .anchor(x: 0, y: 0).scale(x: filled ? 0.9 : 1, y: filled ? 0.9 : 1)
        .offset(y: filled ? -20 : 0).animation(duration: 0.15, curve: "easeOut")
}.padding(top: 30).fillWidth()
"#,
    );
    let surface = Surface {
        viewport: Size {
            width: 350.,
            height: 100.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page
        .step(
            &[Event::Set(SlotId(0), Input::Bool(false))],
            &[],
            surface,
            &mut Lines,
        )
        .unwrap();
    let mut text = PageText::default();
    let mut width = None;
    text.prepare(&snapshot, |label, _| {
        assert_eq!(label.text, "Example address");
        width = Some(label.inner.width);
        Ok(())
    })
    .unwrap();
    assert_eq!(width, Some(120.));
}

#[test]
fn a_played_bar_follows_the_clock_and_asks_for_a_frame_per_pixel() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = drawing_document(
        r##"
state clock = ["duration": 100, "begin": 1000, "offset": 20, "speed": 2]
Slider(0.7, lineWidth: 4).linear(["align": "center"]).background("#00ff00").tint("#ff0000")
    .playback(clock).frame(width: 200, height: 10)
"##,
    );
    let surface = |now| Surface {
        viewport: Size { width: 200., height: 10. },
        now,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(900.), &mut Lines).unwrap();
    let mut shown = |events: &[Event<'_>], now| {
        let snapshot = page.step(events, &[], surface(now), &mut Lines).unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let red = scene.commands.iter().filter_map(|command| match command.step {
            Step::Fill { shell, color } if color == [1., 0., 0., 1.] => Some(shell.frame.width),
            _ => None,
        });
        (red.last(), scene.wake)
    };
    assert_eq!(shown(&[], 900.), (None, Some(90.)));
    assert_eq!(shown(&[], 1000.), (Some(40.), Some(0.25)));
    assert_eq!(shown(&[], 1010.), (Some(80.), Some(0.25)));
    assert_eq!(shown(&[], 1040.), (Some(200.), None));
    let paused = [("duration", Input::Int(100)), ("begin", Input::Int(0)), ("offset", Input::Int(25)), ("speed", Input::Int(0))];
    assert_eq!(shown(&[Event::Set(SlotId(0), Input::Record(&paused))], 1041.), (Some(50.), None));
    assert_eq!(shown(&[Event::Set(SlotId(0), Input::Null)], 1042.), (Some(140.), None));
}

#[test]
fn baked_glass_without_a_size_draws_no_outline() {
    use loom_runtime::page::{Page, Surface};
    for (width, count) in [(0., 0), (20., 2)] {
        let bytes = drawing_document(&format!(
            r#"HStack {{ Rect().frame(width: {width}, height: 16).glass(radius: 8, look: "baked", border: true, shadow: false) }}"#
        ));
        let surface = Surface { viewport: Size { width: 100., height: 40. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let snapshot = page.step(&[], &[], surface, &mut Lines).unwrap();
        assert_eq!(snapshot.display.drawing().unwrap().commands.len(), count, "{width}");
    }
}

#[test]
fn a_centered_label_that_changes_size_starts_at_the_corner_of_the_moving_frame() {
    use loom_render::page_text::PageText;
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = drawing_document(
        r#"
state filled = true
ZStack(alignment: .topLeading) {
    Text(filled ? "Example address" : "Host").textAlign(.center)
        .frame(width: filled ? 120 : 40, height: filled ? 40 : 20)
        .margin(leading: filled ? 10 : 50).animation(duration: 0.15, curve: "easeOut")
}.fillWidth()
"#,
    );
    let surface = Surface {
        viewport: Size {
            width: 350.,
            height: 100.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let snapshot = page
        .step(
            &[Event::Set(SlotId(0), Input::Bool(false))],
            &[],
            surface,
            &mut Lines,
        )
        .unwrap();
    let mut text = PageText::default();
    let mut place = None;
    text.prepare(&snapshot, |label, _| {
        place = Some(label.inner);
        Ok(())
    })
    .unwrap();
    assert_eq!(place, Some(loom_runtime::model::Frame { x: 10., y: 0., width: 40., height: 20. }));
}

struct Room;
impl loom_runtime::access::AccessHost for Room {}
impl TextHost for Room {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: 10., height: 16. }, reusable: true }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

#[test]
fn a_page_reads_the_height_and_the_slope_of_its_ground() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let document = drawing_document(
        r#"
import g3d
state height = 0
state up = 0
state away = false
on tick(dt) {
    height = g3d.height(2, -2) ?? -1
    up = (g3d.normal(2, -2, "bank") ?? [0, 0, 0])[1]
    away = g3d.height(20, -2) == nil
}
Scene3D(shadows: false) {
    Terrain(height: .grid([[0, 1], [0, 1]])).position([2, 3, -2]).scale([2, 3, 2]).id("bank")
}.frame(width: 64, height: 64)
"#,
    );
    let surface = Surface {
        viewport: Size { width: 64., height: 64. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
    for now in [0., 1. / 30.] {
        let frame = page.step(&[], &[], Surface { now, ..surface }, &mut Lines).unwrap();
        scenes.prepare_frame(&frame, 1., true).unwrap();
    }
    let frame = page.snapshot().unwrap();
    let (state, values) = (frame.session.state(), frame.session.values());
    assert!((values.double(state[0]).unwrap() - 4.5).abs() < 1e-4);
    assert!((values.double(state[1]).unwrap() - 2. / 13f64.sqrt()).abs() < 1e-5);
    assert_eq!(values.truth(state[2]), Ok(true));
}

fn compiled(source: &str) -> Vec<u8> {
    use loom_compiler::{Options, libraries::Libraries};
    loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    ).unwrap().document.encoded().unwrap()
}

#[test]
fn a_scrolling_picture_is_requested_as_soon_as_its_edge_enters_the_clip() {
    use loom_runtime::page::{Page, Scroll, Surface};
    use loom_render::{geometry::Affine, page_images::PageImages};
    let bytes = compiled(r#"
ScrollView {
    VStack(spacing: 0) {
        for i in range(100) key i { Image("photo \(i)").frame(width: 16, height: 16).frame(height: 40) }
    }
}.frame(width: 100, height: 200)
"#);
    let surface = Surface { viewport: Size { width: 100., height: 200. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    page.set_scene_only(true);
    let mut images = PageImages::default();
    for (distance, visible) in [(0., 0..5), (100., 2..8), (20., 3..8), (-20., 2..8)] {
        let shown = page.step(&[], &[Scroll { instance: 0, distance }], surface, &mut Room).unwrap();
        let mut requests = Vec::new();
        images.prepare(&shown, Affine::IDENTITY, |request| {
            requests.push(request.name.to_string());
            Ok(None)
        }).unwrap();
        assert_eq!(requests, visible.map(|i| format!("photo {i}")).collect::<Vec<_>>());
    }
}

#[test]
fn moving_rows_can_reuse_ordinary_pictures_but_not_viewport_pictures() {
    use loom_runtime::display::{Grid, Op, Scene, Stage, Step};
    for mode in ["fill", "viewport 0 0 180 420"] {
        let source = r#"
ScrollView {
    VStack(spacing: 0) {
        for n in range(30) key n {
            HStack(spacing: 0) {
                for m in range(6) { Image("a").frame(width: 20, height: 40).contentMode("MODE") }
            }.background("white")
        }
    }
}.frame(width: 180, height: 420)
"#;
        let bytes = compiled(&source.replace("MODE", mode));
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let size = Size { width: 180., height: 420. };
        page.show(&mut session, &mut Lines, size).unwrap();
        let mut scene = Scene::default();
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        for distance in [5., 15.] {
            let turn = scene.turn();
            page.scroll_by(0, distance);
            page.scene_at(Stage::at(distance), size, Grid::default(), &mut scene);
            let kept = scene.kept_since(turn).iter().any(|range| {
                scene.commands[range.first as usize..(range.first + range.count) as usize]
                    .iter().any(|c| matches!(c.step, Step::Content(Op::Picture { .. })))
            });
            assert_eq!(kept, mode == "fill", "{mode} after scrolling {distance}");
        }
    }
}

#[test]
fn a_page_with_matched_views_asks_for_the_pictures_of_a_view_that_enters_unseen() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    for (matched, expected) in [(".matchedGeometry(\"mark\")", &["inside", "alone"][..]), ("", &[])] {
        let source = format!(r##"
state shown = false
VStack(spacing: 0) {{
    Rect().fill("#ff0000").frame(width: 10, height: 10){matched}
    if shown {{
        ZStack {{ Media("inside").frame(width: 10, height: 10) }}.transition("fade/0.4")
        Media("alone").frame(width: 10, height: 10).transition("fade/0.4")
    }}
}}.frame(width: 64, height: 64)
"##);
        let bytes = compiled(&source);
        let mut surface = Surface { viewport: Size { width: 64., height: 64. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        for (now, events, expected) in [
            (1., &[][..], &[][..]),
            (2., &[Event::Set(SlotId(0), Input::Bool(true))], expected),
            (2.2, &[], &["inside", "alone"]),
        ] {
            surface.now = now;
            let shown = page.step(events, &[], surface, &mut Room).unwrap();
            let places = loom_render::page_paint::PagePaint::new(shown.session).presented_media_places(shown.layout, shown.display).unwrap();
            let names: Vec<_> = places.iter().map(|place| place.slot.source.to_string()).collect();
            assert_eq!(names, expected, "{matched} at {now}");
            assert!(places.iter().all(|place| (place.opacity == 0.) == (now == 2.)));
        }
    }
}

#[test]
fn pager_follows_the_finger_of_a_host_that_scrolls_by_itself() {
    use loom_runtime::{layout::tree::Kind, page::{Page, Scroll, Surface}};
    let source = r#"
state page = 0
Pager(selection: $page) {
    Text("A").frame(width: 320, height: 80)
    Text("B").frame(width: 320, height: 80)
}.frame(width: 320, height: 80)
"#;
    let bytes = compiled(source);
    let surface = |now| Surface { viewport: Size { width: 320., height: 80. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Room).unwrap();
    for at in 1..=6 {
        let view = page.step(&[], &[], surface(at as f64 * 0.016), &mut Room).unwrap();
        let tree = &view.layout.layout.tree;
        let pager = tree.nodes.iter().position(|n| n.kind == Kind::HScroll).unwrap() as u32;
        assert_eq!(tree.offset(pager).x, (at - 1) as f64 * 40.);
        let instance = view.layout.instance(pager).unwrap();
        let moved = page.step(&[], &[Scroll { instance, distance: 40. }], surface(at as f64 * 0.016), &mut Room).unwrap();
        assert_eq!(moved.layout.layout.tree.offset(pager).x, at as f64 * 40.);
    }
}

#[test]
fn image_uses_the_nearest_foreground_for_symbol_and_current_color() {
    let bytes = drawing_document(r#"
VStack {
    HStack {
        Image("star.fill").frame(width: 14, height: 14)
        Image("star").frame(width: 14, height: 14).color(.black)
    }
}.color(.white)
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let size = Size { width: 100., height: 100. };
    let mut page = PageLayout::default();
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut display = Display::default();
    page.display(size, Grid::default(), &mut display);
    let inputs = loom_render::page_paint::PagePaint::new(&session);
    let mut colors = Vec::new();
    for (index, layer) in display.layers.iter().enumerate() {
        for &op in display.ops(index) {
            if matches!(op, Op::Picture { .. }) {
                let image = inputs.image(&page, layer, op).unwrap();
                colors.push((image.accent_rgba, image.current_rgba));
            }
        }
    }
    assert_eq!(colors, [(0xffffffff, 0xffffffff), (0x000000ff, 0x000000ff)]);
}

#[test]
fn rounded_clips_detect_blends_even_in_an_inactive_subtree() {
    use loom_runtime::display::{Effect, Scene, Step};
    let bytes = drawing_document(r#"
state glint = false
HStack {
    ZStack {
        Rect().background(.white)
        if glint { Rect().background(.white).blend("plusL") }
    }.frame(width: 80, height: 80).cornerRadius(12).clip()
    ZStack {
        Rect().background(.white)
    }.frame(width: 80, height: 80).cornerRadius(12).clip()
}
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 160., height: 80. };
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut scene = Scene::default();
    page.scene(size, Grid::default(), &mut scene);
    let clips: Vec<_> = scene.commands.iter().filter_map(|command| {
        matches!(command.step, Step::Group { effect: Effect::Clip(_), .. })
            .then(|| page.contains_blend(command.element))
    }).collect();
    assert_eq!(clips, [true, false]);
}

#[test]
fn insets_of_the_host_move_the_first_scroll_and_a_refresh_keeps_them() {
    use loom_runtime::{layout::tree::Kind, model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let source = r#"
state title = "A"
VStack {
    ScrollView { Text(title).frame(width: 100, height: 400) }.id("page").opacity(title == "A" ? 1 : 0.5)
    ScrollView { Text("B").frame(width: 100, height: 400) }
}.frame(width: 100, height: 400)
"#;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 100., height: 400. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let tops = |page: &Page<'_>| {
        let layout = &page.snapshot().unwrap().layout.layout;
        let scrolls: Vec<_> = (0..layout.tree.nodes.len() as u32).filter(|&e| layout.tree.n(e).kind == Kind::Scroll).collect();
        scrolls.iter().map(|&e| (layout.tree.n(layout.tree.children(e)[0]).frame.y, layout.tree.content(e).height)).collect::<Vec<_>>()
    };
    assert_eq!(tops(&page), [(0., 400.), (0., 400.)]);
    page.set_host_insets(Some([50., 20.])).unwrap();
    page.step(&[], &[], surface, &mut Room).unwrap();
    assert_eq!(tops(&page), [(50., 470.), (0., 400.)]);
    page.step(&[Event::Set(SlotId(0), Input::Text("C"))], &[], surface, &mut Room).unwrap();
    assert_eq!(tops(&page), [(50., 470.), (0., 400.)]);
    page.set_host_insets(None).unwrap();
    page.step(&[], &[], surface, &mut Room).unwrap();
    assert_eq!(tops(&page), [(0., 400.), (0., 400.)]);
    assert!(page.set_host_insets(Some([f64::NAN, 0.])).is_err());
}

fn looped_value(rows: &[[f64; 7]], code: f64, now: f64) -> Option<f64> {
    let at = rows.iter().position(|row| row[0] == 7. && row[1] == code)?;
    let [_, _, count, start, duration, reverses, repeats] = rows[at];
    assert_eq!(repeats, f64::INFINITY);
    let keys = &rows[at + 1..=at + count as usize];
    assert!(keys.iter().all(|key| key[0] == 8.));
    let phase = (now - start).max(0.) % (duration * (1. + reverses)) / duration;
    let phase = if phase > 1. { 2. - phase } else { phase };
    let next = keys.iter().position(|key| phase < key[1]).unwrap_or(keys.len() - 1).max(1);
    let (from, to) = (keys[next - 1], keys[next]);
    let share = ((phase - from[1]) / (to[1] - from[1])).min(1.);
    let curve = [from[3], from[4], from[5], from[6]];
    let share = if curve == [0., 0., 1., 1.] { share } else { loom_motion::bezier(curve, share) };
    Some(from[2] + (to[2] - from[2]) * share)
}

fn looks(scene: &loom_runtime::display::Scene, now: f64) -> Vec<(u32, [f64; 6])> {
    use loom_runtime::display::{Affine, Effect, LoopPart, Step};
    scene.commands.iter().enumerate().filter_map(|(at, command)| {
        let known = scene.loop_at(at);
        let rows = |part| known.map_or_else(Vec::new, |(known, _)| known.rows(part));
        let look = match command.step {
            Step::Group { effect: Effect::Opacity(opacity), .. } => {
                let opacity = looped_value(&rows(LoopPart::Fade), 0., now).unwrap_or(opacity);
                [opacity, 0., 0., 0., 0., 0.]
            }
            Step::Group { effect: Effect::Transform(t) | Effect::Replica { transform: t, .. }, .. } => {
                let rows = rows(LoopPart::Turn);
                let t = known.filter(|_| !rows.is_empty()).map_or(t, |(_, [x, y])| {
                    let value = |code| looped_value(&rows, code, now);
                    let rest = Affine::moved(x, y).then(t).then(Affine::moved(-x, -y));
                    assert_eq!((rest.b, rest.c), (0., 0.));
                    let all = value(1.);
                    let scale = [value(2.).or(all).unwrap_or(rest.a), value(3.).or(all).unwrap_or(rest.d)];
                    let shift = [value(5.).unwrap_or(rest.tx), value(6.).unwrap_or(rest.ty)];
                    Affine::moved(-x, -y).then(Affine::scaled(scale[0], scale[1])).then(Affine::turned(value(4.).unwrap_or(0.)))
                        .then(Affine::moved(x + shift[0], y + shift[1]))
                });
                if (t.a - 1.).abs() + t.b.abs() + t.c.abs() + (t.d - 1.).abs() + t.tx.abs() + t.ty.abs() < 1e-9 {
                    return None;
                }
                [t.a, t.b, t.c, t.d, t.tx, t.ty]
            }
            Step::Path { stroke: Some(stroke), .. } => {
                let rows = rows(LoopPart::Line);
                let [start, end] = stroke.trim.unwrap_or([0., 1.]);
                [looped_value(&rows, 7., now).unwrap_or(start), looped_value(&rows, 8., now).unwrap_or(end), 0., 0., 0., 0.]
            }
            _ => return None,
        };
        (look != [1., 0., 0., 0., 0., 0.]).then_some((command.element, look))
    }).collect()
}

const LOOPS: [&str; 7] = [
    r##"Circle().fill("#ff0000").frame(width: 5, height: 5).keyframes(opacity: [0.3, 1, 0.3], scale: [0.8, 1.1, 0.8], duration: 0.9, repeat: true, phase: "global", offset: 0.15)"##,
    r##"Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(rotation: [0, 360], duration: 2, repeat: true, curve: "linear")"##,
    r##"Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(x: [0, 9], y: [3, 1, 4], times: [0, 0.2, 1], duration: 0.7, repeat: true, autoreverse: true, curve: "easeInOut", delay: 0.4)"##,
    r##"Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(scaleX: [1, 2], scaleY: [0.5, 1], duration: 0.7, repeat: true)"##,
    r##"Text("A").opacity(0).keyframes(opacity: [0, 1, 0.5], duration: 1.1, repeat: true)"##,
    r##"Path("M1 1 L19 1 L19 19").contentMode("original").border("#ffffffff", 2).frame(width: 20, height: 20).keyframes(strokeStart: [0, 0.4], strokeEnd: [0.5, 1], duration: 1.3, repeat: true, curve: "easeIn")"##,
    r##"Rect().gradient(colors: ["#ff0000", "#00ff00"], angle: 90).frame(width: 40, height: 40).mask {
        ZStack(alignment: .topLeading) {
            Path("M20 1 L39 20 L20 39").contentMode("original").border("#ffffffff", 2).stroke(start: 0, end: 0.0333).frame(width: 40, height: 40)
                .keyframes(strokeStart: [0, 0.0333, 0.0333, 0], times: [0, 0.45, 0.55, 1], duration: 2.5, repeat: true, curve: "linear")
        }.frame(width: 40, height: 40).replicate(count: 30, rotation: 12, delay: 0.025).keyframes(rotation: [0, 360], duration: 4, repeat: true, curve: "linear")
    }"##,
];

fn looping(source: &str) -> [loom_runtime::page::Page<'static>; 2] {
    use loom_runtime::page::Page;
    let bytes: &'static [u8] = Vec::leak(compiled(source));
    let mut pages = [(); 2].map(|()| Page::open_bytes(bytes, Trust::App, &[], &[], beat(99.), &mut Room).unwrap());
    pages[1].set_native_loops();
    for page in &mut pages {
        let narrow = loom_runtime::page::Surface { viewport: Size { width: 90., height: 100. }, ..beat(99.1) };
        page.step(&[], &[], narrow, &mut Room).unwrap();
        page.step(&[], &[], beat(99.2), &mut Room).unwrap();
        page.step(&[], &[], beat(99.6), &mut Room).unwrap();
    }
    pages
}

fn beat(now: f64) -> loom_runtime::page::Surface {
    loom_runtime::page::Surface { viewport: Size { width: 100., height: 100. }, now, ..Default::default() }
}

fn assert_same_looks(pages: &mut [loom_runtime::page::Page<'_>; 2], now: f64, name: &str) {
    pages[0].step(&[], &[], beat(now), &mut Room).unwrap();
    let [sampled, looped] = pages.each_ref().map(|page| looks(page.snapshot().unwrap().display.drawing().unwrap(), now));
    assert_eq!(sampled.len(), looped.len(), "{name} at {now}: {sampled:?} {looped:?}");
    for (a, b) in sampled.iter().zip(&looped) {
        let near = a.0 == b.0 && a.1.iter().zip(&b.1).all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near, "{name} at {now}: {a:?} {b:?}");
    }
}

#[test]
fn endless_keyframes_given_to_the_display_look_the_same_at_every_moment() {
    for source in LOOPS {
        let mut pages = looping(&format!("VStack {{ {source} }}"));
        let revision = pages[1].snapshot().unwrap().revision;
        assert!(pages[0].snapshot().unwrap().moves_on && !pages[1].snapshot().unwrap().moves_on, "{source}");
        for frame in 1..400 {
            assert_same_looks(&mut pages, 100.01 + f64::from(frame) * 0.0173, source);
        }
        assert_eq!(pages[1].step(&[], &[], beat(120.), &mut Room).unwrap().revision, revision);
    }
}

#[test]
fn a_movement_is_given_to_the_display_when_the_rest_of_the_page_stands_still() {
    use loom_runtime::{model::SlotId, session::{Event, Input}};
    let source = r##"
state step = 0
VStack {
    if step > 0 { Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(opacity: [0, 1], duration: 2, repeat: true, curve: "linear") }
    Text("\(step)")
}
"##;
    let mut pages = looping(source);
    let handed = |page: &loom_runtime::page::Page<'_>| (0..9).any(|at| page.snapshot().unwrap().display.drawing().unwrap().loop_at(at).is_some());
    for step in 1..6 {
        for page in &mut pages {
            page.step(&[Event::Set(SlotId(0), Input::Int(step))], &[], beat(100.1), &mut Room).unwrap();
        }
        assert!(!handed(&pages[1]) && pages[1].snapshot().unwrap().moves_on);
        assert_same_looks(&mut pages, 100.1, "busy");
    }
    pages[1].step(&[], &[], beat(100.3), &mut Room).unwrap();
    assert!(!handed(&pages[1]) && pages[1].snapshot().unwrap().moves_on);
    pages[1].step(&[], &[], beat(100.5), &mut Room).unwrap();
    assert!(handed(&pages[1]) && !pages[1].snapshot().unwrap().moves_on);
    for page in &mut pages {
        page.step(&[Event::Set(SlotId(0), Input::Int(7))], &[], beat(100.6), &mut Room).unwrap();
    }
    assert!(handed(&pages[1]));
    assert_same_looks(&mut pages, 100.6, "busy again");
}

#[test]
fn a_rotation_is_given_to_the_display_while_the_rest_of_the_page_changes() {
    use loom_runtime::{model::SlotId, session::{Event, Input}};
    let source = r##"
state step = 0
VStack {
    if step > 0 { Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(rotation: [0, 360], duration: 2, repeat: true, curve: "linear") }
    Text("\(step)")
}
"##;
    let mut pages = looping(source);
    for step in 1..6 {
        let now = 100. + f64::from(step) * 0.1;
        for page in &mut pages {
            page.step(&[Event::Set(SlotId(0), Input::Int(i64::from(step)))], &[], beat(now), &mut Room).unwrap();
        }
        let snapshot = pages[1].snapshot().unwrap();
        assert!((0..9).any(|at| snapshot.display.drawing().unwrap().loop_at(at).is_some()) && !snapshot.moves_on);
        assert_same_looks(&mut pages, now, "busy");
    }
}

#[test]
fn keyframes_the_display_can_not_play_still_ask_for_frames() {
    for keys in [
        "width: [10, 20], duration: 1, repeat: true",
        "opacity: [0, 1], width: [10, 20], duration: 1, repeat: 3",
        "opacity: [0, 1], width: [10, 20], duration: 1, repeat: true",
        "scale: [1, 2], scaleX: [2, 1], duration: 1, repeat: true",
        "scaleX: [2, 1], rotation: [0, 90], duration: 1, repeat: true",
        "opacity: [0, 1], times: [0.2, 0.7], duration: 1, repeat: true",
    ] {
        let mut pages = looping(&format!(r##"VStack {{ Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes({keys}) }}"##));
        assert!(pages[1].step(&[], &[], beat(100.1), &mut Room).unwrap().moves_on, "{keys}");
        assert!((0..9).all(|at| pages[1].snapshot().unwrap().display.drawing().unwrap().loop_at(at).is_none()));
    }
}

#[test]
fn the_display_plays_finite_keyframes_then_returns_to_the_resting_value() {
    use loom_runtime::display::LoopPart;
    for (view, part, duration, repeats, values) in [
        (r##"Rect().fill("#ff0000").opacity(0.25).frame(width: 20, height: 10).keyframes(opacity: [0, 1], duration: 1, repeat: 3)"##,
            LoopPart::Fade, 1., 3., &[(0., 0.), (1., 1.)][..]),
        (r#"Text("A").opacity(0.25).keyframes(scale: [1, 1.5, 1], duration: 60)"#,
            LoopPart::Turn, 60., 1., &[(0., 1.), (0.5, 1.5), (1., 1.)]),
    ] {
        let mut pages = looping(&format!("VStack {{ {view} }}"));
        let end = 99. + duration * repeats;
        let revision = pages[1].snapshot().unwrap().revision;
        let shown = pages[1].step(&[], &[], beat(end - 1. / 60.), &mut Room).unwrap();
        assert!(!shown.moves_on);
        assert_eq!(shown.revision, revision);
        let scene = shown.display.drawing().unwrap();
        let (playing, _) = (0..scene.commands.len()).find_map(|at| scene.loop_at(at)).unwrap();
        let rows = playing.rows(part);
        assert_eq!(&rows[0][2..], &[values.len() as f64, 99., duration, 0., repeats]);
        assert_eq!(rows[1..].iter().map(|row| (row[1], row[2])).collect::<Vec<_>>(), values);
        assert_eq!(pages[1].motion_schedule(), (false, f64::INFINITY));

        let mut resized = beat(end);
        resized.viewport.width += 1.;
        for page in &mut pages {
            let shown = page.step(&[], &[], resized, &mut Room).unwrap();
            assert!(!shown.moves_on);
            let scene = shown.display.drawing().unwrap();
            assert!((0..scene.commands.len()).all(|at| scene.loop_at(at).is_none()));
            let resting = looks(scene, end);
            assert_eq!(resting.len(), 1);
            assert_eq!(resting[0].1, [0.25, 0., 0., 0., 0., 0.]);
        }
    }
}

#[test]
fn a_loop_that_stops_starts_again_or_is_calmed_looks_the_same() {
    use loom_runtime::{model::SlotId, session::{Event, Input}};
    let source = r##"
state plays = true
VStack {
    if plays { Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(rotation: [0, 360], duration: 2, repeat: true, curve: "linear") }
    Rect().fill("#ff0000").frame(width: 20, height: 10).keyframes(opacity: plays ? [0.2, 1] : [0.9, 0.4], x: plays ? [0, 9] : [1, 5], duration: 0.7, repeat: true, settle: 0.2)
}
"##;
    let mut pages = looping(source);
    let mut now = 100.;
    for plays in [false, true, false] {
        for _ in 0..7 {
            now += 0.031;
            assert_same_looks(&mut pages, now, "before");
        }
        for page in &mut pages {
            page.step(&[Event::Set(SlotId(0), Input::Bool(plays))], &[], beat(now), &mut Room).unwrap();
        }
        while pages[1].snapshot().unwrap().moves_on {
            assert_same_looks(&mut pages, now, "settling");
            now += 0.017;
            pages[1].step(&[], &[], beat(now), &mut Room).unwrap();
        }
        assert_same_looks(&mut pages, now, "settled");
    }
    let calm = loom_runtime::page::Surface { reduces_motion: true, ..beat(now + 0.1) };
    let [sampled, looped] = pages.each_mut().map(|page| {
        let shown = page.step(&[], &[], calm, &mut Room).unwrap();
        assert!(!shown.moves_on);
        looks(shown.display.drawing().unwrap(), now + 0.1)
    });
    assert_eq!(sampled, looped);
}

#[test]
fn an_element_that_leaves_during_an_endless_movement_goes_from_the_place_it_shows() {
    use loom_runtime::{model::SlotId, session::{Event, Input}};
    let turning = |look: &str| format!(r##"Rect().fill("#ff0000").frame(width: 20, height: 10){look}.keyframes(rotation: [0, 360], x: [0, 30], opacity: [0.2, 1], duration: 2, repeat: true, curve: "linear")"##);
    let plain = turning("");
    let named = r##"Rect().fill("#ff0000").frame(width: 20, height: 10).matchedGeometry("mark")"##;
    let next = r##"Rect().fill("#00ff00").frame(width: 40, height: 20).matchedGeometry("mark").animation(duration: 1, curve: "linear")"##;
    for (source, exits, is_handed) in [
        (format!(r#"if shown {{ {} }}"#, turning(".transition(\"|fade/1/linear\")")), true, false),
        (format!(r#"if shown {{ VStack {{ {plain} }}.transition("|fade/1/linear") }}"#), true, false),
        (format!(r#"Text("A").transition("|fade/1/linear") if shown {{ {plain} }}"#), true, false),
        (format!(r#"for row in shown ? [1, 2] : [1] key row {{ {} }}"#, turning(".transition(\"|fade/1/linear\")")), true, false),
        (format!(r#"if shown {{ {} }} else {{ {next} }}"#, turning(".matchedGeometry(\"mark\")")), false, false),
        (format!(r#"if shown {{ VStack {{ {named} }}.keyframes(x: [0, 30], duration: 2, repeat: true) }} else {{ {next} }}"#), false, false),
        (format!(r#"if shown {{ {plain} }}"#), true, true),
        (format!(r#"if shown {{ {} }}"#, turning(".transition(\"|fade/1/linear\")")), false, true),
    ] {
        let mut pages = looping(&format!("meta structuralAnimation = 0\nstate shown = true\nVStack {{ {source} }}"));
        let mut now = 99.6;
        for page in &mut pages {
            page.set_exits(if exits { loom_runtime::display::Exits::Drawn } else { loom_runtime::display::Exits::Skipped });
        }
        for _ in 0..10 {
            now += 0.053;
            pages[1].step(&[], &[], beat(now), &mut Room).unwrap();
            assert_same_looks(&mut pages, now, &source);
        }
        assert_eq!(pages[1].snapshot().unwrap().moves_on, !is_handed, "{source}");
        for page in &mut pages {
            page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], beat(now), &mut Room).unwrap();
        }
        for _ in 0..12 {
            let [sampled, looped] = pages.each_mut().map(|page| {
                let shown = page.step(&[], &[], beat(now), &mut Room).unwrap();
                shown.display.drawing().map(|scene| {
                    let leaving = scene.exits.samples.iter().map(|sample| (sample.frame, sample.pose.opacity, sample.pose.scale)).collect::<Vec<_>>();
                    (scene.commands.clone(), leaving)
                })
            });
            assert_eq!(sampled, looped, "{source} at {now}");
            now += 0.1;
        }
    }
}

#[test]
fn a_shimmer_draws_the_band_before_the_outside_and_rests_between_sweeps() {
    use loom_render::{
        list::{Command, PathStyle},
        scene_drawing::SceneDrawing,
    };
    use loom_runtime::page::{Page, Surface};

    let viewport = Size {
        width: 100.,
        height: 40.,
    };
    let frame = Frame {
        width: viewport.width,
        height: viewport.height,
        ..Frame::default()
    };
    for outside in ["#0000ff", "clear"] {
        let bytes = compiled(&format!(
            r##"
            Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 40,
                            static: true, outside: "{outside}").cornerRadius(12).frame(width: 100, height: 40)
        "##
        ));
        for backing in [1., 2.] {
            let surface = |now| Surface {
                viewport,
                now,
                grid: Grid {
                    backing,
                    ..Grid::default()
                },
                ..Surface::default()
            };
            let mut page =
                Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
            for (now, center) in [
                (1.2, Some(0.39683324)),
                (1.5, Some(1.0337025)),
                (2., None),
                (3.2, Some(0.39683324)),
            ] {
                let shot = page.step(&[], &[], surface(now), &mut Room).unwrap();
                let scene = shot.display.drawing().unwrap();
                let drawing = SceneDrawing::new(scene, frame, &(), shot.display).unwrap();
                let list = drawing.list();
                assert_eq!(list.quads.len(), if center.is_some() { 2 } else { 1 });
                assert!(list.quads.iter().all(|q| q.shape.radii == [0.; 4]));
                assert_eq!(list.quads[0].color, 0xddddddff);
                if let Some(center) = center {
                    assert_eq!(scene.next_wake(), Some(1. / 60.));
                    let gradient = list.quads[1].gradient.unwrap();
                    let stops = gradient.stops.slice(list.stops).unwrap();
                    assert_eq!(
                        stops.iter().map(|s| s.color).collect::<Vec<_>>(),
                        [0xff000000, 0xff0000ff, 0xff000000]
                    );
                    assert_eq!(stops[1].at, center);
                } else {
                    assert_eq!(scene.next_wake(), Some(1.));
                }
                if outside == "clear" {
                    assert!(list.paths.is_empty());
                } else {
                    assert!(matches!(list.commands.last(), Some(Command::Path(0))));
                    assert_eq!(list.paths[0].color, 0x0000ffff);
                    assert!(matches!(
                        list.paths[0].style,
                        PathStyle::Fill { even_odd: true }
                    ));
                }
            }
            page.set_native_loops();
            let shot = page.step(&[], &[], surface(3.4), &mut Room).unwrap();
            assert!(shot.display.drawing().unwrap().missing.is_empty());
        }
    }
}

#[test]
fn a_shimmer_uses_the_swift_limits_for_its_origin_band_and_duration() {
    use loom_runtime::page::{Page, Surface};

    let stops = |options: &str| {
        let bytes = compiled(&format!(
            r##"
            Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], {options}).frame(width: 100, height: 40)
        "##
        ));
        let surface = Surface {
            viewport: Size {
                width: 100.,
                height: 40.,
            },
            now: 1.125,
            ..Surface::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        page.snapshot()
            .unwrap()
            .display
            .drawing()
            .unwrap()
            .stops
            .clone()
    };
    assert!(!stops("band: 40").is_empty());
    assert!(stops(r#"band: 40, at: ["inf", 0]"#).is_empty());
    assert!(stops(r#"vertical: true, at: [0, "-inf"]"#).is_empty());
    assert_eq!(stops(r#"at: ["nan", 5]"#), stops("at: [0, 5]"));
    assert_eq!(stops(r#"band: "nan""#), stops("band: 1"));
    assert_eq!(stops(r#"duration: "nan""#), stops("duration: 0.05"));
}

#[test]
fn a_vertical_shimmer_keeps_a_band_larger_than_an_integer_from_document_state() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::Input};

    let bytes = compiled(r##"
        state stripe = 40
        Rect().gradient(type: "shimmer", colors: ["black", "white"], band: stripe, vertical: true).frame(width: 80, height: 12)
    "##);
    let surface = Surface { viewport: Size { width: 80., height: 12. }, now: 1.75, ..Surface::default() };
    let initial = [(SlotId(0), Input::Double(1e20))];
    let page = Page::open_bytes(&bytes, Trust::App, &initial, &[], surface, &mut Room).unwrap();
    let snapshot = page.snapshot().unwrap();
    let stops = &snapshot.display.drawing().unwrap().stops;
    assert_eq!(stops.len(), 3);
    assert!(((stops[2].0 - stops[0].0) * 12. / 1e20 - 1.).abs() < 1e-12);
}

#[test]
fn a_single_shimmer_color_falls_back_to_a_still_gradient() {
    use loom_render::scene_drawing::SceneDrawing;
    use loom_runtime::page::{Page, Surface};

    let bytes = compiled(
        r##"Rect().gradient(type: "shimmer", colors: ["#dddddd"]).frame(width: 100, height: 40)"##,
    );
    let surface = Surface {
        viewport: Size {
            width: 100.,
            height: 40.,
        },
        now: 1.5,
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let shot = page.snapshot().unwrap();
    let scene = shot.display.drawing().unwrap();
    let frame = Frame {
        width: 100.,
        height: 40.,
        ..Frame::default()
    };
    let drawing = SceneDrawing::new(scene, frame, &(), shot.display).unwrap();
    let list = drawing.list();
    let stops = list.quads[0]
        .gradient
        .unwrap()
        .stops
        .slice(list.stops)
        .unwrap();
    assert_eq!(
        stops.iter().map(|s| (s.at, s.color)).collect::<Vec<_>>(),
        [(0., 0xddddddff), (1., 0xddddddff)]
    );
    assert_eq!(scene.wake, None);
}

#[test]
fn scroll_views_with_shadows_or_paths_allow_their_children_to_overflow() {
    use loom_render::{list::Surface, scene_drawing::SceneDrawing};
    use loom_runtime::display::{Grid, Scene, Stage};
    let size = Size { width: 80., height: 80. };
    let frame = Frame { width: 80., height: 80., ..Frame::default() };
    let surface = Surface { width: 80., height: 80., scale: 1., effects: true };
    for (axis, x, y) in [("", 40, 15), ("(.horizontal)", 15, 40)] {
        for effect in ["", ".shadow(8)", r#".pathData("M0 0H40V40H0Z")"#] {
            let source = format!(r##"
ZStack {{
    ScrollView{axis} {{
        Rect().frame(width: 80, height: 80).background("#ff0000")
    }}.frame(width: 40, height: 40){effect}
}}.frame(width: 80, height: 80)
"##);
            let bytes = compiled(&source);
            let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
            let mut page = PageLayout::default();
            page.show(&mut session, &mut Lines, size).unwrap();
            page.scroll_by(1, 10.);
            let mut scene = Scene::default();
            page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
            let drawing = SceneDrawing::new(&scene, frame, &(), &Display::default()).unwrap();
            let image = loom_render::software::paint(surface, drawing.list(), &drawing.content).unwrap();
            let at = (y * 80 + x) * 4;
            assert_eq!(image.bgra()[at..at + 4] == [0, 0, 255, 255], !effect.is_empty(), "{axis} {effect}");
        }
    }
}

#[test]
fn a_spinner_wakes_the_page_only_when_the_display_does_not_turn_it() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled("VStack { Spinner().frame(width: 20, height: 20) Text(\"A\") }");
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
    assert!(page.step(&[], &[], surface(1.2), &mut Room).unwrap().moves_on);
    page.set_native_loops();
    page.set_host_insets(Some([1., 0.])).unwrap();
    assert!(!page.step(&[], &[], surface(1.4), &mut Room).unwrap().moves_on);
    let revision = page.snapshot().unwrap().revision;
    assert_eq!(page.step(&[], &[], surface(9.), &mut Room).unwrap().revision, revision);
}

#[test]
fn a_spinner_uses_foreground_then_tint_without_an_accent_fallback() {
    use loom_runtime::{display::Step, page::{Page, Surface}};
    let surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., ..Surface::default() };
    for (source, token) in [
        ("VStack { Spinner() }", "text"),
        ("VStack { Spinner().color(.red) }", "red"),
        ("VStack { Spinner().tint(.red) }", "red"),
        ("VStack { Spinner().color(.red).tint(.blue) }", "red"),
    ] {
        let bytes = compiled(source);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snapshot = page.snapshot().unwrap();
        let expected = snapshot.layout.theme.token(token);
        let scene = snapshot.display.drawing().unwrap();
        let strokes = scene.commands.iter().filter_map(|command| match command.step {
            Step::Path { stroke: Some(stroke), .. } => Some(stroke.color),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(strokes.len(), 12, "{source}");
        for color in strokes {
            assert_eq!(color[..3], expected[..3], "{source}");
        }
    }
}

#[test]
fn a_spinner_names_the_colors_of_its_lines_and_the_page_can_rest_without_it() {
    use loom_runtime::{display::{Fin, Step}, page::{Page, Surface}};
    let bytes = compiled("VStack { Spinner().frame(width: 20, height: 20) Text(\"A\") }");
    let surface = |now, inactive| Surface { viewport: Size { width: 100., height: 100. }, now, inactive, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1., false), &mut Room).unwrap();
    let lines = |page: &Page<'_>| -> Vec<(Option<Fin>, [f32; 4])> {
        let view = page.snapshot().unwrap();
        let scene = view.display.drawing().unwrap();
        let color = |at: usize| match scene.commands[at].step {
            Step::Path { stroke: Some(stroke), .. } => stroke.color.map(|v| v as f32),
            _ => [0.; 4],
        };
        (0..scene.commands.len()).map(|at| (scene.fin_at(at), color(at))).filter(|(_, color)| *color != [0.; 4]).collect()
    };
    let mut kept = Vec::new();
    for (now, inactive) in [(1.01, false), (1.05, false), (1.3, false), (7., false), (7.01, true), (30.3, true), (30.31, false), (37., false)] {
        page.step(&[], &[], surface(now, inactive), &mut Room).unwrap();
        let shown = lines(&page);
        assert_eq!((shown.len(), page.schedule_without(true)), (12, (false, f64::INFINITY)));
        let colors: Vec<_> = shown.iter().map(|line| line.1).collect();
        assert!(!(7.005..30.35).contains(&now) || colors == kept, "a jump at {now}");
        kept = colors;
        let (is_moving, due) = page.motion_schedule();
        assert!(!is_moving && if inactive { due.is_infinite() } else { due > now && due <= now + 0.041 }, "{now} {due}");
        for (fin, color) in shown {
            assert_eq!(fin.is_none(), inactive);
            if let Some(fin) = fin {
                let turn = ((now + fin.ahead) / fin.every).floor().rem_euclid(12.) as usize;
                assert_eq!(fin.colors[turn].map(|v| v as f32), color);
            }
        }
    }
    page.set_native_loops();
    page.set_host_insets(Some([1., 0.])).unwrap();
    page.step(&[], &[], surface(38., false), &mut Room).unwrap();
    assert!(lines(&page).iter().all(|(fin, _)| fin.is_none()));
}

#[test]
fn a_radial_progress_wakes_the_page_only_when_the_display_does_not_turn_it() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled("VStack { RadialProgress(\"fetching\", progress: 0.4).frame(width: 32, height: 32) Text(\"A\") }");
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
    assert!(page.step(&[], &[], surface(1.2), &mut Room).unwrap().moves_on);
    page.set_native_loops();
    page.set_host_insets(Some([1., 0.])).unwrap();
    assert!(!page.step(&[], &[], surface(1.4), &mut Room).unwrap().moves_on);
    assert_eq!(page.motion_schedule(), (false, f64::INFINITY));
    let revision = page.snapshot().unwrap().revision;
    assert_eq!(page.step(&[], &[], surface(9.), &mut Room).unwrap().revision, revision);
}

#[test]
fn a_light_wakes_the_page_only_when_the_display_does_not_move_it() {
    use loom_runtime::display::{Scene, Step};
    use loom_runtime::page::{Page, Surface};
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    let moves = |colors: &str, more: &str, is_native: bool, now: f64| {
        let bytes = compiled(&format!(
            "VStack {{ Rect().frame(width: 80, height: 20).gradient(type: \"shimmer\", colors: {colors}{more}) Text(\"A\") }}"
        ));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.2), &mut Room).unwrap();
        if is_native {
            page.set_native_loops();
            page.set_host_insets(Some([1., 0.])).unwrap();
        }
        page.step(&[], &[], surface(now), &mut Room).unwrap();
        page.ensure_display().unwrap();
        let (is_moving, due) = page.motion_schedule();
        let (shot, mut scene) = (page.snapshot().unwrap(), Scene::default());
        let scene = shot.layout.native_display_scene(shot.display, &mut scene).unwrap();
        let has_light = scene.commands.iter().any(|c| matches!(c.step, Step::Fill { .. } | Step::Shade { .. }));
        (has_light, is_moving || due.is_finite())
    };
    let (gray, clear) = ("[\"#303030\", \"#ffffff40\"]", "[\"clear\", \"#ffffff40\"]");
    for now in [1.3, 2.4, 2.49] {
        assert_eq!(moves(gray, "", false, now), (true, true), "{now}");
        assert_eq!(moves(gray, "", true, now), (true, false), "{now}");
        assert_eq!(moves(clear, "", true, now), (true, false), "{now}");
        assert_eq!(moves(clear, ", vertical: true", true, now), (true, false), "{now}");
    }
    assert_eq!(moves(clear, ", static: true", true, 2.9), (true, false));
    assert_eq!(moves(gray, ", outside: \"#ff0000\"", true, 1.3), (true, false));
}

#[test]
fn a_radial_progress_cuts_its_glyph_and_its_badge_out_of_its_own_group() {
    use loom_runtime::display::{Effect, Mixing, Scene, Step};
    let drawn = |options: &str, is_native: bool| {
        let bytes = drawing_document(&format!(
            "VStack {{ RadialProgress(\"play\", progress: 0{options}).background(\"#ffffff\").color(\"#22aa44\").frame(width: 44, height: 44) }}"
        ));
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.set_native_loops(is_native);
        let size = Size { width: 100., height: 100. };
        page.show(&mut session, &mut Lines, size).unwrap();
        let mut scene = Scene::default();
        page.scene(size, Grid::default(), &mut scene);
        let steps = scene.commands.iter().enumerate().filter_map(|(at, command)| {
            Some(match command.step {
                Step::Group { effect: Effect::Composite(frame), end } => {
                    assert_eq!((frame.width, frame.height), (44., 44.));
                    format!("group {}", end as usize - at - 1)
                }
                Step::Group { effect: Effect::Mix(Mixing::DestinationOut), end } => format!("erase {}", end as usize - at - 1),
                Step::Fill { .. } => "disc".into(),
                Step::Path { fill: Some([0., 0., 0., 1.]), .. } => "black".into(),
                Step::Path { fill: Some(_), .. } => "ink".into(),
                _ => return None,
            })
        });
        steps.collect::<Vec<_>>().join(", ")
    };
    for is_native in [false, true] {
        assert_eq!(drawn("", is_native), "disc, ink");
        assert_eq!(drawn(", cutout: true", is_native), "group 3, disc, erase 1, black");
        assert_eq!(drawn(", badge: [24, 19, 22, 22]", is_native), "group 4, disc, ink, erase 1, black");
        assert_eq!(drawn(", cutout: true, badge: [24, 19, 22, 22]", is_native), "group 4, disc, erase 2, black, black");
        assert_eq!(drawn(", badge: [24, 19, 0, 22]", is_native), "group 2, disc, ink");
    }
}

#[test]
fn what_moves_gets_an_even_beat_from_a_host_that_calls_with_every_refresh() {
    assert_even_beat(r#"VStack { Text("A").keyframes(scale: [1, 1.5, 1], duration: 60) }"#, false);
    assert_even_beat(r#"VStack { Text("A").keyframes(scale: [1, 1.5, 1], width: [10, 20, 10], duration: 60) }"#, true);
}

fn assert_even_beat(source: &str, native: bool) {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(source);
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    for opened in [10., 1_798_390_000.] {
        for (rate, pictures, latest) in [(60, 60, 0.002), (75, 75, 0.0005), (90, 45, 0.002), (120, 60, 0.002), (144, 72, 0.001)] {
            for late in [0., latest] {
                let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(opened + late), &mut Room).unwrap();
                if native { page.set_native_loops(); }
                let mut last = page.snapshot().unwrap().revision;
                let mut shown = Vec::new();
                for call in 1..=rate {
                    let time = opened + f64::from(call) / f64::from(rate);
                    let (immediate, due) = page.motion_schedule();
                    if immediate || due <= time {
                        let revision = page.step(&[], &[], surface(time + late), &mut Room).unwrap().revision;
                        if revision != last { shown.push(call); }
                        last = revision;
                    }
                }
                let even: Vec<_> = (1..=pictures).map(|at| at * rate / pictures).collect();
                assert_eq!(shown, even, "{rate} calls a second, {late} s late, opened at {opened}, native: {native}");
            }
        }
    }
}

#[test]
fn a_wait_shorter_or_longer_than_a_frame_ends_exactly_when_it_is_over() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled("Spinner().frame(width: 20, height: 20)");
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(10.), &mut Room).unwrap();
    let step = page.motion_schedule().1;
    for wait in [0.002, 0.01, 0.03] {
        let now = step - wait;
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(now), &mut Room).unwrap();
        let (immediate, due) = page.motion_schedule();
        assert!(!immediate && (due - step).abs() < 1e-9, "{wait}: {due} instead of {step}");
    }
    let revision = page.snapshot().unwrap().revision;
    assert_eq!(page.step(&[], &[], surface(step - 0.001), &mut Room).unwrap().revision, revision);
    assert!(page.step(&[], &[], surface(step + 0.001), &mut Room).unwrap().revision > revision);
}

#[test]
fn delayed_keyframe_wake_reports_its_deadline_instead_of_immediate_motion() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled("VStack { Text(\"A\").keyframes(scale: [1, 1.5, 1], duration: 0.45) }");
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(10.), &mut Room).unwrap();
    assert!(page.snapshot().unwrap().moves_on);
    let (immediate, due) = page.motion_schedule();
    assert!(!immediate);
    assert!(due > 10. && due < 10.1);
}

#[test]
fn segments_with_glass_keeps_pill_radius_unless_specified() {
    use loom_runtime::display::{Scene, Step};
    let bytes = drawing_document(r#"
VStack {
    Segments(titles: ["One", "Two"], selected: 0).glass(appearance: "").frame(width: 180, height: 40)
    Segments(titles: ["One", "Two"], selected: 0).glass(radius: 10).frame(width: 180, height: 40)
}
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let size = Size { width: 200., height: 100. };
    page.show(&mut session, &mut Lines, size).unwrap();
    let mut scene = Scene::default();
    page.scene(size, Grid::default(), &mut scene);
    let radii: Vec<_> = scene.glass.iter().filter_map(|(range, _)| {
        scene.commands[range.start as usize..(range.start + range.count) as usize].iter().find_map(|c| {
            match c.step {
                Step::Fill { shell, .. } => Some(shell.radii[0]),
                _ => None,
            }
        })
    }).collect();
    assert_eq!(radii, [20., 10.]);
}

#[test]
fn the_marker_of_a_glass_tab_bar_becomes_a_highlight_and_a_lens_while_it_is_raised() {
    use loom_render::{geometry::Affine, scene_lens::{TabLayer, TabPrograms}};
    use loom_runtime::display::{Scene, Step, TabLook};
    let page_of = |items: &str| drawing_document(&format!(r#"
meta tabGroup = "tabs"
state tabGroup = ["selected": 1]
ZStack(alignment: .topLeading) {{
    ZStack(alignment: .topLeading) {{
        HStack(spacing: 0) {{
            for i in range(2) key i {{ Rect().frame(width: 92, height: 20).id("tabs.item." + str(i)) }}
        }}.frame(width: 192, height: 48).id("{items}")
    }}.id("tabs").frame(width: 192, height: 48).glass(radius: 24, lens: true, appearance: "dark")
}}.frame(width: 240, height: 80)
"#));
    let size = Size { width: 240., height: 80. };
    let look = |items: &str| {
        let bytes = page_of(items);
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        session.show(&mut page, &mut Lines, size).unwrap();
        let mut scene = Scene::default();
        page.scene(size, Grid::default(), &mut scene);
        let [look] = scene.tabs[..] else { panic!("one marker") };
        let Step::Fill { shell, color } = scene.commands[look.command as usize].step else { panic!("a flat marker") };
        assert_eq!((shell.frame, shell.radii, color[3]), (look.frame, [look.frame.height / 2.; 4], 0.08));
        assert_eq!((look.dark, look.is_raised()), (true, false));
        look
    };
    let viewport = Frame { x: 0., y: 0., width: size.width, height: size.height };
    let programs = |look: &TabLook, scale| TabPrograms::new(look, Affine::IDENTITY, viewport, scale, 1.);
    let draw = |look: &TabLook, layer| programs(look, 2.).unwrap().layer(layer).unwrap();
    let inside = look("tabs.items");
    assert!(!inside.whole);
    let rest = draw(&inside, TabLayer::Highlight);
    let up = TabLook { optics: 1., lift: 1., ..inside };
    let layers = [TabLayer::Backdrop, TabLayer::Glass, TabLayer::Bend(0), TabLayer::Bend(1), TabLayer::Edge, TabLayer::Picked];
    let raised = layers.map(|layer| draw(&up, layer));
    for (index, program) in raised.iter().enumerate() {
        assert_ne!(*program, rest);
        assert!(!raised[..index].contains(program));
    }
    let faded = draw(&TabLook { opacity: 0.5, ..inside }, TabLayer::Highlight);
    assert_ne!(faded, rest);
    assert_ne!(draw(&TabLook { dark: false, ..inside }, TabLayer::Highlight), rest);
    assert!(programs(&inside, 2.).unwrap().whole().is_none());
    let whole = look("row");
    assert!(whole.whole);
    let lens = programs(&whole, 2.).unwrap().whole().unwrap();
    assert_ne!(lens, rest);
    for scale in [0., f64::INFINITY] {
        assert!(programs(&inside, scale).is_none());
    }
    assert!(programs(&TabLook { frame: Frame { width: 0.5, ..inside.frame }, ..inside }, 2.).is_none());
}

#[test]
fn active_pager_slide_targets_pager_rest_after_raw_scroll() {
    use loom_runtime::display::Stage;
    use loom_runtime::layout::{flights::Moment, slides::Slides, tree::Kind};
    use loom_runtime::model::SlotId;
    use loom_runtime::session::{Event, Input};
    let bytes = drawing_document(r#"
state page = 1
Pager(selection: page) {
    Text("A").frame(width: 320, height: 80)
    Text("B").frame(width: 320, height: 80)
    Text("C").frame(width: 320, height: 80)
}.frame(width: 320, height: 80)
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut slides = Slides::default();
    let mut display = Display::default();
    let size = Size { width: 320., height: 80. };
    let moment = Moment { now: 0., reduces_motion: false };
    page.show(&mut session, &mut Lines, size).unwrap();
    slides.display(&mut page, Stage::at(0.0), size, Grid::default(), &mut display);

    session.step(&[Event::Set(SlotId(0), Input::Int(0))]).unwrap();
    page.show(&mut session, &mut Lines, size).unwrap();
    slides.start(&mut page, &mut session, &mut Lines, size, moment).unwrap();
    let pager = page.layout.tree.nodes.iter().position(|n| n.kind == Kind::HScroll).unwrap() as u32;
    assert_eq!(page.layout.offset(pager).x, 320.);

    page.follow_scroll(pager, 240.);
    assert_eq!(page.layout.offset(pager).x, 560.);
    slides.step(&mut page, moment);
    assert_eq!(page.layout.offset(pager).x, 320.);
}

#[test]
fn a_pager_that_the_host_scrolls_stays_there_when_it_is_placed_again() {
    use loom_runtime::{
        layout::tree::Kind,
        model::SlotId,
        page::{HostPlacement, Page, Surface},
        session::{Event, Input},
    };
    let bytes = drawing_document(r#"
state page = 1
Pager(selection: page) {
    Text("A").frame(width: 320, height: 80)
    Text("B").frame(width: 320, height: 80)
    Text("C").frame(width: 320, height: 80)
}.frame(width: 320, height: 80)
"#);
    let turn = |page| Event::Set(SlotId(0), Input::Int(page));
    for (right_to_left, first, last) in [(false, 0., 640.), (true, 640., 0.)] {
        let surface = Surface { viewport: Size { width: 320., height: 80. }, right_to_left, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let mut place = |events: &[Event], to: Option<f64>| {
            page.with_session(|session| session.step(events)).unwrap();
            let shown = page.snapshot().unwrap();
            let tree = &shown.layout.layout.tree;
            let e = tree.nodes.iter().position(|node| node.kind == Kind::HScroll).unwrap() as u32;
            let (at, state) = (shown.layout.instance(e).unwrap() as usize, tree.scroll(e).unwrap());
            let item = &shown.session.instances()[at];
            let values = [to.unwrap_or(state.offset.x), 0., state.pager_shown as f64, state.pager_keep as f64, state.pager_offset, state.reveal_from];
            let previous = [(item.node.0, Some(item.identity.0), values, state.elastic, state.sticks_to_bottom)];
            let options = HostPlacement {
                heights: Vec::new(), curve: None, holds_hidden_pages: false, resize: false, reflow: false, fractional: false,
                margin: 250., least_pass_limit: 16_384, measures_per_view: 64,
            };
            page.place_host_frames(&mut Lines, surface, options, &previous, Vec::new(), (false, 0, None)).unwrap();
            page.snapshot().unwrap().layout.layout.offset(e).x
        };
        assert_eq!(place(&[], None), 320.);
        for moved in [560., 80., 320., 400.] {
            assert_eq!(place(&[], Some(moved)), moved);
            assert_eq!(place(&[], None), moved);
        }
        assert_eq!(place(&[turn(2)], None), last);
        assert_eq!(place(&[], Some(240.)), 240.);
        assert_eq!(place(&[turn(0)], None), first);
    }
}

#[test]
fn a_strip_that_glides_far_has_every_row_it_shows() {
    use loom_runtime::{
        layout::tree::Kind,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = drawing_document(r##"
state selected = "r0"
state x = 0
VStack(alignment: .leading, spacing: 0) {
    ScrollView(.horizontal, offset: $x, reveal: "tab." + selected, justify: .center) {
        List(.horizontal, spacing: 0) {
            for row in range(40) key row {
                Rect().fill("#33cc66").frame(width: 36, height: 36).id("tab.r" + row)
            }.rowHeight(36)
        }.frame(height: 36)
    }.frame(width: 360, height: 36)
    Rect().fill("#003399").frame(width: x / 4, height: 4)
}
"##);
    let mut surface = Surface { viewport: Size { width: 360., height: 40. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let (mut offsets, mut widths) = (Vec::new(), Vec::new());
    for (now, pick) in [(1., None), (2., Some("r39")), (2.05, None), (2.15, None), (3., None), (4., Some("r0")), (4.05, None), (5., None)] {
        surface.now = now;
        let events: Vec<_> = pick.iter().map(|&row| Event::Set(SlotId(0), Input::Text(row))).collect();
        let shown = page.step(&events, &[], surface, &mut Lines).unwrap();
        let tree = &shown.layout.layout.tree;
        let strip = tree.nodes.iter().position(|node| node.kind == Kind::HScroll).unwrap() as u32;
        let offset = tree.offset(strip).x;
        let built: Vec<_> = shown.session.instances().iter().filter_map(|item| item.row_index).collect();
        for row in (offset / 36.).floor() as usize..((offset + 360.) / 36.).ceil().min(40.) as usize {
            assert!(built.iter().any(|&index| index as usize == row), "row {row} at {now}, offset {offset}");
        }
        offsets.push(offset);
        let mark = tree.nodes.iter().find(|node| node.kind == Kind::Rect && node.frame.height == 4.).unwrap();
        widths.push(mark.frame.width);
    }
    assert_eq!([offsets[0], offsets[1], offsets[4], offsets[5], offsets[7]], [0., 0., 1080., 1080., 0.]);
    assert!(0. < offsets[2] && offsets[2] < offsets[3] && offsets[3] < 1080.);
    assert!(0. < offsets[6] && offsets[6] < 1080.);
    assert!([2, 3, 6].iter().all(|&at| (widths[at] - offsets[at] / 4.).abs() <= 1.), "{offsets:?} {widths:?}");
    assert_eq!([widths[0], widths[1], widths[4], widths[5], widths[7]], [0., 270., 270., 0., 0.]);
}

#[test]
fn a_wheel_takes_a_strip_out_of_its_glide() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input as Touch, TimedInput}, wheel::Phase},
        layout::tree::Kind,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = drawing_document(r##"
state selected = "r0"
ScrollView(.horizontal, reveal: selected, justify: .center) {
    HStack(spacing: 0) {
        for row in range(40) key row { Rect().frame(width: 36, height: 36).id("r" + row) }
    }.frame(height: 36)
}.frame(width: 360, height: 36)
"##);
    let mut surface = Surface { viewport: Size { width: 360., height: 36. }, now: 1., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let place = |page: &Page<'_>| {
        let shown = page.snapshot().unwrap();
        let tree = &shown.layout.layout.tree;
        let strip = tree.nodes.iter().position(|node| node.kind == Kind::HScroll).unwrap() as u32;
        tree.offset(strip).x
    };
    page.step(&[Event::Set(SlotId(0), Input::Text("r39"))], &[], surface, &mut Lines).unwrap();
    surface.now = 1.1;
    page.step(&[], &[], surface, &mut Lines).unwrap();
    let caught = place(&page);
    assert!(0. < caught && caught < 1000., "{caught}");
    let (point, phase, momentum) = (Point { x: 180., y: 18. }, Phase::None, Phase::None);
    let event = Touch::Wheel { point, dx: -30., dy: 0., phase, momentum, precise: true, modifiers: 0, inverted: false };
    page.step_inputs(&[], &[TimedInput { time: surface.now, event }], surface, &mut Lines, |_, _, _| Tap::default()).unwrap();
    assert_eq!(place(&page), caught + 30.);
    surface.now = 3.;
    page.step(&[], &[], surface, &mut Lines).unwrap();
    assert_eq!(place(&page), caught + 30.);
}

#[test]
fn child_of_fractional_parent_snaps_local_size_and_stays_visible_at_edge() {
    use loom_runtime::{
        display::{Grid, Scene, Step},
        page::{Page, Surface},
    };
    let source = r##"
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Circle().fill("#ff0000").frame(width: 2.6, height: 2.6)
    }.frame(width: 2.6, height: 2.6).margin(leading: 5.3, top: 0).offset(y: -2.8).pixelSnap(false)
}.frame(width: 40, height: 40)
"##;
    let bytes = compiled(source);
    let viewport = Size { width: 40., height: 40. };
    let surface = |backing| Surface { viewport, grid: Grid { factor: 1., backing }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
    let mut scene = Scene::default();
    let snap = page.snapshot().unwrap();
    assert!(snap.layout.display_scene(snap.display, &mut scene));
    let shell = scene
        .commands
        .iter()
        .find_map(|c| match c.step {
            Step::Fill { shell, .. } => Some(shell),
            _ => None,
        })
        .expect("snapped child circle crossing y=0 must not be culled");
    assert!((shell.frame.x - 5.3).abs() < 1e-6);
    assert!(shell.frame.y.abs() < 1e-6);
    assert_eq!([shell.frame.width, shell.frame.height], [3., 3.]);
    assert_eq!(shell.radii, [1.5; 4]);
    page.step(&[], &[], surface(2.), &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    assert!(snap.layout.display_scene(snap.display, &mut scene));
    assert!(scene.commands.iter().all(|c| !matches!(c.step, Step::Fill { .. })));
}

#[test]
fn fractional_children_get_their_own_anchor_only_when_needed() {
    use loom_runtime::{display::{Effect, Grid, Step}, page::{Page, Surface}};
    for (child, separate) in [
        (r#"Rect().fill("red").frame(width: 24, height: 18).pixelSnap(false)"#, true),
        (r#"Image("photo").frame(width: 24, height: 18).pixelSnap(false)"#, true),
        (r#"Text("Rating").pixelSnap(false)"#, true),
        (r#"Rect().fill("red").frame(width: 24, height: 18)"#, false),
        (r#"Rect().fill("red").frame(width: 24, height: 18).pixelSnap(false).contentTransition("slide")"#, false),
        (r#"Spinner().frame(width: 24, height: 18).pixelSnap(false)"#, false),
    ] {
        let bytes = compiled(&format!("ZStack {{ {child} }}.frame(width: 40, height: 30).offset(y: 0.5)"));
        for backing in [1., 1.25, 1.5, 2.] {
            let surface = Surface {
                viewport: Size { width: 40., height: 30. },
                grid: Grid { factor: 1., backing },
                ..Surface::default()
            };
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
            let scene = page.snapshot().unwrap().display.drawing().unwrap();
            let anchors = scene.commands.iter().filter(|c| matches!(c.step,
                Step::Group { effect: Effect::Transform(t), .. } if t.tx == 0. && t.ty == 0.
            )).count();
            assert_eq!(anchors, usize::from(separate && backing != 2.), "{child} at {backing}");
        }
    }
}

#[test]
fn fractional_path_keeps_its_origin_when_its_parent_only_changes_the_grid() {
    use loom_render::scene_strokes::AnchoredPaths;
    use loom_runtime::{display::{Grid, Step}, page::{Page, Surface}};
    let bytes = compiled(r#"
ZStack {
    ZStack {
        Path("M0 0 L12 6 L0 12 Z").fill("red").frame(width: 12, height: 12).pixelSnap(false)
    }.frame(width: 21, height: 17).background("white").pixelSnap(false)
}.frame(width: 30.6, height: 30.6).background("orange")
"#);
    for backing in [1., 2.] {
        let surface = Surface {
            viewport: Size { width: 30.6, height: 30.6 },
            grid: Grid { factor: 1., backing },
            ..Surface::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let scene = snap.display.drawing().unwrap();
        let paths = AnchoredPaths::new(scene, RuntimeFrame { display: snap.display, resources: snap.layout });
        let (at, frame) = scene.commands.iter().enumerate().find_map(|(at, c)| match c.step {
            Step::Path { frame, .. } => Some((at, frame)),
            _ => None,
        }).unwrap();
        assert_eq!(paths.frame(at, frame), frame);
        assert_eq!([frame.x, frame.y], [9.3, 9.3]);
    }
}

#[test]
fn fractional_layers_reset_the_grid_when_the_inner_origin_lands_on_a_pixel() {
    use loom_runtime::{display::{Effect, Step}, page::{Page, Surface}, session::Event};
    let bytes = compiled(r#"
state wide = false
on grow() { wide = true }
ZStack(alignment: .topLeading) {
    ZStack {
        ZStack {
            ZStack { Rect().fill("red").frame(width: 7, height: 7) }
                .frame(width: 21.3, height: 15.7).background("white").pixelSnap(false)
        }.frame(width: 31.4, height: 23.4).background("orange").pixelSnap(false)
    }.frame(width: wide ? 61.3 : 40, height: wide ? 43.7 : 30).background("gray").animation(duration: 0.3)
}.frame(width: 100, height: 70)
"#);
    let surface = |now| Surface { viewport: Size { width: 100., height: 70. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
    let groups = |display: &Display| display.drawing().unwrap().commands.iter().filter(|c| {
        matches!(c.step, Step::Group { effect: Effect::Transform(_), .. })
    }).count();
    assert_eq!(groups(page.snapshot().unwrap().display), 1);
    page.step(&[Event::Handler("grow", &[])], &[], surface(2.), &mut Room).unwrap();
    let snap = page.step(&[], &[], surface(2.07), &mut Room).unwrap();
    assert_eq!(groups(snap.display), 2);
}

#[test]
fn fractional_origin_follows_the_shown_frame_during_a_move() {
    use loom_runtime::{display::Step, page::{Page, Surface}, session::Event};
    let bytes = compiled(r#"
state wide = false
on grow() { wide = true }
HStack(spacing: 1.3) {
    Rect().fill("orange").frame(width: wide ? 23.7 : 3, height: 10).animation(duration: 0.3)
    Rect().fill("red").frame(width: 12.4, height: 12.4).padding(leading: 2.4, top: 1.7).pixelSnap(false).animation(duration: 0.3)
}.offset(x: 1.4, y: 2.6)
"#);
    let surface = |now| Surface { viewport: Size { width: 100., height: 70. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
    page.step(&[Event::Handler("grow", &[])], &[], surface(2.), &mut Room).unwrap();
    let snap = page.step(&[], &[], surface(2.07), &mut Room).unwrap();
    let (e, frame) = snap.display.drawing().unwrap().commands.iter().find_map(|c| match c.step {
        Step::Fill { shell, .. } if snap.layout.is_fractional(c.element) => Some((c.element, shell.frame)),
        _ => None,
    }).unwrap();
    assert_ne!(frame.x, snap.layout.layout.tree.n(e).frame.x);
    assert_eq!(snap.layout.fractional_origin(e, [frame.x, frame.y]), Some([0., 0.]));
}

#[test]
fn a_fractional_matched_view_uses_the_arriving_frame_without_an_extra_anchor() {
    use loom_runtime::{display::{Effect, Step}, page::{Page, Surface}, session::Event};
    let bytes = compiled(r#"
state wide = false
on grow() { wide = true }
ZStack {
    if wide {
        Rect().fill("red").frame(width: 27.6, height: 15.3).pixelSnap(false).matchedGeometry("mark").animation(duration: 0.3)
    } else {
        Rect().fill("red").frame(width: 12.4, height: 12.4).pixelSnap(false).matchedGeometry("mark")
    }
}.frame(width: 50.2, height: 35.6).offset(x: 0.3, y: 0.7)
"#);
    let surface = |now| Surface { viewport: Size { width: 50.2, height: 35.6 }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Room).unwrap();
    let anchored = |display: &Display| display.drawing().unwrap().commands.iter().any(|c| {
        matches!(c.step, Step::Group { effect: Effect::Transform(t), .. } if t.tx == 0. && t.ty == 0.)
    });
    assert!(anchored(page.snapshot().unwrap().display));
    page.step(&[Event::Handler("grow", &[])], &[], surface(2.), &mut Room).unwrap();
    assert!(!anchored(page.step(&[], &[], surface(2.1), &mut Room).unwrap().display));
    assert!(anchored(page.step(&[], &[], surface(2.5), &mut Room).unwrap().display));
}

#[test]
fn only_an_element_with_a_layer_keeps_a_place_between_pixels() {
    use loom_runtime::page::{Page, Surface};
    for (paint, expected) in [("", false), (".background(\"#00ff00\")", true), (".opacity(0.5)", true)] {
        let source = format!(
            "ZStack(alignment: .topLeading) {{\n    ZStack {{ Circle().frame(width: 3, height: 3) }}.margin(leading: 5.3){paint}.pixelSnap(false)\n}}.frame(width: 40, height: 40)\n"
        );
        let bytes = compiled(&source);
        let surface = Surface { viewport: Size { width: 40., height: 40. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let layout = page.snapshot().unwrap().layout;
        let found = (0..layout.layout.tree.nodes.len() as u32).any(|e| loom_render::clip::is_fractional(layout, e));
        assert_eq!(found, expected, "{paint}");
    }
}

#[test]
fn only_what_stands_between_pixels_leaves_the_flat_list() {
    use loom_runtime::{
        display::{Grid, Op, Step},
        page::{Page, Surface},
    };
    let shapes = [
        "Rect().fill(\"#ff0000\")",
        "Circle().fill(\"#ff0000\")",
        "Image(\"source\").contentMode(\"stretch\")",
    ];
    for shape in shapes {
        for right_to_left in [false, true] {
            for (offset, snap, uneven) in [
                (0.5, ".pixelSnap(false)", [true, true, true, false]),
                (7.3, ".pixelSnap(false)", [true; 4]),
                (4., ".pixelSnap(false)", [false; 4]),
                (0.5, "", [false; 4]),
                (0.5, ".pixelSnap(false).opacity(0)", [false; 4]),
            ] {
                let source = format!(
                    "ZStack(alignment: .topLeading) {{ {shape}.frame(width: 24, height: 20).offset(x: 0, y: {offset}){snap} }}.frame(width: 120, height: 100)\n"
                );
                let bytes = compiled(&source);
                for (backing, uneven) in [1., 1.25, 1.5, 2.].into_iter().zip(uneven) {
                    let surface = Surface {
                        viewport: Size { width: 120., height: 100. },
                        grid: Grid { factor: 1., backing },
                        right_to_left,
                        ..Surface::default()
                    };
                    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
                    let drawing = page.snapshot().unwrap().display.drawing();
                    let context = format!("{shape} {right_to_left} {offset}{snap} at {backing}");
                    assert_eq!(drawing.is_some(), uneven, "{context}");
                    let Some(scene) = drawing else { continue };
                    let top = scene.commands.iter().find_map(|command| match command.step {
                        Step::Fill { shell, .. } => Some(shell.frame.y),
                        Step::Content(Op::Picture { frame, .. }) => Some(frame.y),
                        _ => None,
                    });
                    assert!(top.is_some(), "{context}");
                }
            }
        }
    }
}

#[test]
fn a_shape_without_ink_between_pixels_stays_on_the_flat_list() {
    use loom_runtime::page::{Page, Surface};
    for (ink, visible) in [("", false), (".fill(\"#ff000000\")", false), (".fill(\"#ff000001\")", true)] {
        for shape in ["Rect()", "Circle()"] {
            let source = format!("ZStack {{ {shape}{ink}.frame(width: 24, height: 20).offset(x: 0, y: 7.3).pixelSnap(false) }}\n");
            let bytes = compiled(&source);
            let surface = Surface { viewport: Size { width: 120., height: 100. }, ..Surface::default() };
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            assert_eq!(page.snapshot().unwrap().display.drawing().is_some(), visible, "{shape}{ink}");
        }
    }
}

#[test]
fn a_shadow_with_the_colour_clear_or_none_is_black_like_swift() {
    use loom_render::runtime::packed;
    use loom_runtime::{
        display::{Scene, Step},
        page::{Page, Surface},
    };
    let shadow = |color: &str| {
        let source = format!(r##"
ZStack {{
    Rect().fill("#ffffff").frame(width: 20, height: 20).shadow(color: "{color}", radius: 6)
}}.frame(width: 40, height: 40)
"##);
        let surface = Surface { viewport: Size { width: 40., height: 40. }, ..Surface::default() };
        let bytes = compiled(&source);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut scene = Scene::default();
        let snap = page.snapshot().unwrap();
        assert!(snap.layout.display_scene(snap.display, &mut scene));
        scene.commands.iter().find_map(|command| match command.step {
            Step::Shadow { color, .. } => Some(packed(color, 1.)),
            _ => None,
        })
    };
    let black = Some(0x0000002e);
    assert_eq!(shadow("#000000"), black);
    assert_eq!(shadow("clear"), black);
    assert_eq!(shadow("none"), black);
    assert_eq!(shadow("#00000000"), None);
}

#[test]
fn the_shader_tints_the_view_inside_its_shadow() {
    use loom_runtime::{display::{Effect, Step}, page::{Page, Surface}};
    let square = r##"Rect().fill("#FF0000").frame(width: 60, height: 40)"##;
    let group = format!("HStack {{ {square} }}.frame(width: 100, height: 60)");
    for (view, shadow, path) in [
        (group.as_str(), ".shadow(radius: 4, y: 12, opacity: 1, path: false)", false),
        (group.as_str(), ".shadow(radius: 4, y: 12, opacity: 1, path: true)", true),
        (square, ".shadow(radius: 6)", true),
    ] {
        let source = format!(r##"ZStack {{ {view}.colorEffect("tint", "#0000FF"){shadow} }}.fillWidth().fillHeight()"##);
        let bytes = compiled(&source);
        let surface = Surface { viewport: Size { width: 160., height: 100. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let order: Vec<_> = scene.commands.iter().filter_map(|command| match command.step {
            Step::Shadow { .. } => Some("box"),
            Step::Group { effect: Effect::Shadow { .. }, .. } => Some("content"),
            Step::Group { effect: Effect::Shader { .. }, .. } => Some("shader"),
            Step::Fill { .. } => Some("fill"),
            _ => None,
        }).collect();
        assert_eq!(order, [if path { "box" } else { "content" }, "shader", "fill"], "{source}");
    }
}

#[test]
fn shadow_opacity_uses_single_precision_like_swift() {
    use loom_render::runtime::packed;
    use loom_runtime::{
        display::{Effect, Scene, Step},
        page::{Page, Surface},
    };
    let source = r##"
ZStack {
    Path("M0 0L20 0L20 20L0 20Z").fill("#ffffff")
        .frame(width: 20, height: 20)
        .shadow(radius: 5, color: "#ffffff", x: 0, y: 0, opacity: 0.9)
    Rect().fill("#ffffff").frame(width: 20, height: 20).shadow(6)
}.frame(width: 40, height: 40)
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 40., height: 40. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut scene = Scene::default();
    let snap = page.snapshot().unwrap();
    assert!(snap.layout.display_scene(snap.display, &mut scene));
    let effect_alpha = scene.commands.iter().find_map(|c| match c.step {
        Step::Group { effect: Effect::Shadow { color, .. }, .. } => Some(packed(color, 1.) & 0xff),
        _ => None,
    });
    let box_alpha = scene.commands.iter().find_map(|c| match c.step {
        Step::Shadow { color, .. } => Some(packed(color, 1.) & 0xff),
        _ => None,
    });
    assert_eq!(effect_alpha, Some(229));
    assert_eq!(box_alpha, Some(46));
}

#[test]
fn a_plain_shadow_of_a_path_is_the_shadow_of_its_box_like_swift() {
    use loom_runtime::{
        display::{Effect, Scene, Step},
        page::{Page, Surface},
    };
    let shadows = |shadow: &str| {
        let source = format!(r##"
ZStack {{
    Path("M0 0L20 0L10 20Z").fill("#ffffff").frame(width: 20, height: 20){shadow}
}}.frame(width: 40, height: 40)
"##);
        let surface = Surface { viewport: Size { width: 40., height: 40. }, ..Surface::default() };
        let bytes = compiled(&source);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut scene = Scene::default();
        let snap = page.snapshot().unwrap();
        assert!(snap.layout.display_scene(snap.display, &mut scene));
        let found = scene.commands.iter().filter_map(|command| match command.step {
            Step::Shadow { radius, .. } => Some(("box", radius)),
            Step::Group { effect: Effect::Shadow { radius, .. }, .. } => Some(("outline", radius)),
            _ => None,
        });
        found.collect::<Vec<_>>()
    };
    assert_eq!(shadows(".shadow(6)"), [("box", 6.)]);
    assert_eq!(shadows(".shadow(radius: 5)"), [("outline", 5.)]);
    assert_eq!(shadows(".shadow(6).shadow(radius: 5)"), [("outline", 5.)]);
}

#[test]
fn emitter_sprites_are_loaded_for_3d_scenes_and_paint_particles() {
    use loom_render::scene_pictures::{PanelTexture, ScenePictures};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), paused: true) {
    Emitter3D(image: "resource:particles.png", frames: [1, 1], rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)
}.frame(width: 96, height: 96)
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 96., height: 96. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let mut pictures = ScenePictures::default();
    let mut asked = Vec::new();
    pictures
        .prepare_with_sprites(
            &snap,
            1.,
            true,
            |_, _| Ok(None),
            |name| {
                asked.push(name.to_owned());
                PanelTexture::sprite(2, 2, vec![255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255]).ok()
            },
            |_| Ok(None),
        )
        .unwrap();
    assert_eq!(asked, ["resource:particles.png"]);
    let image = pictures.images().first().expect("scene image");
    let center = (image.height / 2 * image.width + image.width / 2) * 4;
    assert!(image.pixels[center] > 200 && image.pixels[center + 3] > 200);
}

#[test]
fn a_material_updates_both_inputs_but_only_asks_for_an_asset_in_the_app() {
    use loom_render::scene_pictures::{FillPicture, ScenePictures, ShownTexture};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r##"
shader glaze """
LOOM_MATERIAL(glaze) {
    return half4(inputs.sample0(float2(0.5, 0.5)).r, inputs.sample1(float2(0.5, 0.5)).g, 0, 1);
}
"""
Scene3D(camera: ["position": [0, 0, 3], "target": [0, 0, 0]]) {
    Mesh(.box).size([9, 9, 1]).material(.shader("glaze", textures: [
        ["width": 1, "height": 1, "values": [1]],
        ["asset": "paint", "filter": "trilinear"]
    ]))
}.frame(width: 20, height: 20)
"##);
    let surface = Surface { viewport: Size { width: 20., height: 20. }, ..Surface::default() };
    for trust in [Trust::App, Trust::User] {
        let page = Page::open_bytes(&bytes, trust, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let mut pictures = ScenePictures::default();
        for green in [0, 255, 0] {
            pictures.await_sprite();
            let mut asked = 0;
            pictures.prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| None, |texture| {
                assert_eq!(texture.id, "paint");
                assert_eq!(texture.asset, Some([20., 20.]));
                assert!(texture.is_reduced);
                asked += 1;
                let picture = FillPicture::new(1, 1, &[0, green, 0, 255], true);
                Ok(Some(ShownTexture { picture, ..Default::default() }))
            }).unwrap();
            assert_eq!(asked, usize::from(trust == Trust::App));
            let image = &pictures.images()[0];
            let at = (10 * image.width + 10) * 4;
            let expected = if trust == Trust::App { green } else { 0 };
            assert_eq!(&image.pixels[at..at + 4], &[255, expected, 0, 255], "{trust:?}");
        }
    }
}

#[test]
fn a_rebuilt_material_drops_a_picture_that_has_become_hidden() {
    use loom_render::scene_pictures::{FillPicture, ScenePictures, ShownTexture};
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = compiled(r##"
state hidden = false
shader glaze """
LOOM_MATERIAL(glaze) { return half4(inputs.sample0(float2(0.5, 0.5)).rgb, 1); }
"""
HStack(spacing: 0) {
    ZStack {
        Rect().fill("#00FF00").frame(width: 20, height: 20).id("art").hidden(hidden)
    }.frame(width: 20, height: 20)
    Scene3D(camera: ["position": [0, 0, 3], "target": [0, 0, 0]]) {
        Mesh(.box).size([9, 9, 1]).material(.shader("glaze", textures: [["element": "art"]]))
    }.frame(width: 20, height: 20)
}.frame(width: 40, height: 20)
"##);
    let surface = Surface { viewport: Size { width: 40., height: 20. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let green = FillPicture::new(1, 1, &[0, 255, 0, 255], false).unwrap();
    let mut draw = |page: &Page<'_>| {
        let snap = page.snapshot().unwrap();
        pictures.prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| None, |texture| {
            let source = loom_render::runtime::texture_source(&snap, texture.consumer, texture.id);
            Ok(source.map(|_| ShownTexture { picture: Some(green.clone()), ..Default::default() }))
        }).unwrap();
        let image = &pictures.images()[0];
        let at = (10 * image.width + 10) * 4;
        <[u8; 4]>::try_from(&image.pixels[at..at + 4]).unwrap()
    };
    assert_eq!(draw(&page), [0, 255, 0, 255]);
    let first = page.revision().unwrap();
    for hidden in [true, false, true] {
        page.step(&[Event::Set(SlotId(0), Input::Bool(hidden))], &[], surface, &mut Room).unwrap();
    }
    assert!(page.revision().unwrap() > first + 1);
    assert_eq!(draw(&page), [0, 0, 0, 255]);
}

#[test]
fn glossy_mesh_binds_a_named_texture_only_in_a_trusted_scene() {
    use loom_render::scene_pictures::{PanelTexture, ScenePictures};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r##"
Scene3D(camera: .ortho(size: 2, position: [0, 0, 10], target: [0, 0, 0]), background: "#336699", linear: true) {
    Light(.ambient, intensity: 1)
    Mesh(.plane).size([4, 1, 2]).rotation([90, 0, 0]).material(.gloss("#ffffff", texture: ["asset": "two", "filter": "nearest"]))
}.frame(width: 64, height: 32)
"##);
    let surface = Surface { viewport: Size { width: 64., height: 32. }, ..Surface::default() };
    for trust in [Trust::App, Trust::User] {
        let page = Page::open_bytes(&bytes, trust, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let mut pictures = ScenePictures::default();
        let mut asked = Vec::new();
        pictures.prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |name| {
            asked.push(name.to_owned());
            PanelTexture::sprite(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).ok()
        }, |_| Ok(None)).unwrap();
        let image = pictures.images().first().unwrap();
        if trust == Trust::App {
            assert_eq!(asked, ["two"]);
            for row in image.pixels.chunks_exact(64 * 4) {
                assert_eq!(&row[..32 * 4], [0, 0, 0, 255].repeat(32));
                assert_eq!(&row[32 * 4..], [255; 32 * 4]);
            }
        } else {
            assert!(asked.is_empty());
            assert!(image.pixels.chunks_exact(4).all(|pixel| pixel == [51, 102, 153, 255]));
        }
    }
}

#[test]
fn glass_and_baked_glass_panels_never_clip_children() {
    use loom_runtime::{
        display::{Effect, Scene, Step},
        page::{Page, Surface},
    };
    let clipped = |glass: &str| {
        let source = format!(
            r##"
ZStack {{
    Rect().fill("#ff0000").frame(width: 80, height: 80)
}}.frame(width: 40, height: 40).glass({glass}).cornerRadius(12).clip()
"##
        );
        let bytes = compiled(&source);
        let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut scene = Scene::default();
        let snap = page.snapshot().unwrap();
        assert!(snap.layout.display_scene(snap.display, &mut scene));
        scene.commands.iter().any(|c| matches!(c.step, Step::Group { effect: Effect::Clip(_), .. }))
    };
    assert!(!clipped(r##"radius: 12, tint: "#334455", tintAlpha: 0.7"##));
    assert!(!clipped(r#"radius: 12, look: "baked""#));
    assert!(!clipped(r#"radius: 12, clip: true"#));
    assert!(!clipped(r#"radius: 12, look: "baked", clip: true"#));
    assert!(clipped(r#"radius: 12, forceBlur: true"#));
}

#[test]
fn glass_shown_as_a_blur_clips_children_only_when_told_and_to_the_corners_of_the_view() {
    use loom_runtime::{
        display::{Effect, Scene, Step},
        page::{Page, Surface},
    };
    let bytes = compiled(
        r##"
HStack {
    ZStack { Rect().fill("#ff0000") }.frame(width: 40, height: 40).glass(radius: 4, forceBlur: true, clip: true).cornerRadius(12)
    ZStack { Rect().fill("#ff0000") }.frame(width: 40, height: 40).glass(radius: 4, forceBlur: true, clip: true).cornerRadius(12).clip()
}
"##,
    );
    let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut scene = Scene::default();
    let snap = page.snapshot().unwrap();
    assert!(snap.layout.display_scene(snap.display, &mut scene));
    let corners = scene.commands.iter().filter_map(|c| match c.step {
        Step::Group { effect: Effect::Clip(shell), .. } => Some(shell.radii),
        _ => None,
    });
    assert_eq!(corners.collect::<Vec<_>>(), [[12.; 4]]);
}

#[test]
fn a_background_lies_under_real_glass_and_over_a_flat_panel() {
    use loom_runtime::{
        display::Step,
        page::{Page, Surface},
    };
    let order = |panel: &str| {
        let bytes = compiled(&format!(
            r##"
ZStack {{ Text("2") }}.frame(width: 40, height: 40).background("#3388cc").{panel}
"##
        ));
        let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let scene = page.snapshot().unwrap().display.drawing().unwrap();
        let blue = [51. / 255., 136. / 255., 204. / 255., 1.];
        let own = scene.commands.iter().position(|c| {
            matches!(c.step, Step::Fill { color, .. } if (0..4).all(|i| (color[i] - blue[i]).abs() < 1e-6))
        });
        match scene.glass[..] {
            [] => {
                let backdrop = scene.commands.iter().position(|c| matches!(c.step, Step::Backdrop { .. })).unwrap();
                (own.unwrap(), backdrop, backdrop + 1)
            }
            [(range, _)] => (own.unwrap(), range.start as usize, (range.start + range.count) as usize),
            _ => panic!("one panel"),
        }
    };
    for panel in ["glass(radius: 12, interactive: false)", r#"glass(radius: 12, look: "baked")"#, "glass(radius: 12, forceBlur: true)"] {
        let (own, start, _) = order(panel);
        assert!(own < start, "{panel}");
    }
    let (own, _, end) = order(r#"backdrop(material: "menu", radius: 12)"#);
    assert!(own >= end);
}

#[test]
fn a_physics_page_hears_ticks_sensors_collisions_and_rest() {
    use loom_runtime::page::{Page, Surface};
    let bytes = drawing_document(r#"
state ticks = 0
state entered = ""
state hits = 0
state settled = 0
state left = 0
on fixedTick(dt) { ticks += dt }
on sensor(zone, other) { entered = entered + zone + ":" + other + " " }
on physicsSensorExit(zone, other) { left += 1 }
on collide(a, b, speed) { if speed > 0 && (a == "ball" || b == "ball") { hits += 1 } }
on settle() { settled += 1 }
Physics(gravity: [0, 900]) {
    Rect().frame(width: 100, height: 10).offset(x: 0, y: 90).body(.static).id("floor")
    Rect().frame(width: 100, height: 20).offset(x: 0, y: 30).body(.sensor).id("gate")
    Rect().frame(width: 10, height: 10).offset(x: 40, y: 0).body(.dynamic).id("ball")
}.frame(width: 100, height: 100)
"#);
    let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    for frame in 1..=240 {
        page.step(&[], &[], Surface { now: f64::from(frame) / 60., ..surface }, &mut Lines).unwrap();
    }
    let shown = page.snapshot().unwrap();
    let (state, values) = (shown.session.state(), shown.session.values());
    assert!((values.double(state[0]).unwrap() - 4.).abs() < 0.02);
    assert_eq!(values.text(state[1]).as_deref(), Ok("gate:ball "));
    assert!(values.double(state[2]).unwrap() >= 1.);
    assert_eq!(values.double(state[3]), Some(1.));
    assert_eq!(values.double(state[4]), Some(1.));
}

#[test]
fn progressive_3d_refinement_survives_root_offset_and_sibling_shifts() {
    use loom_render::{
        bindings::{PageScene, Prepared},
        scene_pictures::ScenePictures,
    };
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state shift = 0
state prefix = false
ZStack {
    if prefix { Text("before") }
    Scene3D(camera: .ortho(size: 2, position: [0, 0, 5]), paused: true) {
        Mesh(.box).size([4, 4, 0.2]).material(.shader("stripe"))
    }.frame(width: 96, height: 96).offset(x: shift)
}.frame(width: 120, height: 120)
shader stripe """
LOOM_MATERIAL(stripe) {
    float v = 0.0;
    for (int i = 0; i < 128; i++) {
        float t = surface.local.x * float(i + 1) * 19.0 + surface.local.y * 7.0;
        v += (sin(t) + cos(t) + sin(t * 2.0) + cos(t * 2.0) + sin(t * 3.0) + cos(t * 3.0) + sin(t * 4.0) + cos(t * 4.0)) * 0.0004;
    }
    return half4(half3(0.5 + v, 0.2, 0.8), 1.0);
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 120., height: 120. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let snap = page.snapshot().unwrap();
    let base_rev = PageScene::new(&snap, Prepared::default()).revision();
    let next_rev = PageScene::new(&snap, Prepared::default()).with_scene_generation(1).revision();
    assert_ne!(base_rev.resources, next_rev.resources);
    assert!(pictures.prepare(&snap, 1.).unwrap());
    assert!(pictures.refining());
    let first = pictures.images()[0].pixels.clone();
    let snap = page.step(&[Event::Set(SlotId(0), Input::Int(12)), Event::Set(SlotId(1), Input::Bool(true))], &[], surface, &mut Room).unwrap();
    assert!(pictures.prepare(&snap, 1.).unwrap());
    let mut steps = 1;
    while pictures.refining() {
        assert!(pictures.prepare(&snap, 1.).unwrap());
        steps += 1;
        assert!(steps <= 64);
    }
    assert_ne!(pictures.images()[0].pixels, first);
}

#[test]
fn a_captured_3d_picture_starts_in_blocks_and_sharpens_a_band_per_frame() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let source = r##"
Scene3D(camera: .ortho(size: 2, position: [0, 0, 5]), paused: true) {
    Mesh(.box).size([4, 4, 0.2]).material(.shader("stripe"))
}.frame(width: 96, height: 96)
shader stripe """
LOOM_MATERIAL(stripe) {
    float v = 0.0;
    for (int i = 0; i < 128; i++) {
        float t = surface.local.x * float(i + 1) * 19.0 + surface.local.y * 7.0;
        v += (sin(t) + cos(t) + sin(t * 2.0) + cos(t * 2.0) + sin(t * 3.0) + cos(t * 3.0) + sin(t * 4.0) + cos(t * 4.0)) * 0.0004;
    }
    return half4(half3(0.5 + v, 0.2, 0.8), 1.0);
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 96., height: 96. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let (mut shown, mut captured) = (ScenePictures::default(), ScenePictures::default());
    let mut frames = Vec::new();
    for frame in 0..=6 {
        assert!(shown.prepare_frame(&snap, 1., false).unwrap());
        assert!(captured.prepare_frame(&snap, 1., true).unwrap());
        let pixels = captured.images()[0].pixels.clone();
        assert!(pixels == shown.images()[0].pixels, "frame {frame} is not the one of a window");
        assert_eq!(captured.refining(), frame < 6, "frame {frame}");
        frames.push(pixels);
    }
    let row = 96 * 4;
    for rows in frames[0].chunks_exact(2 * row) {
        assert!(rows[..row] == rows[row..]);
        assert!(rows[..row].chunks_exact(8).all(|block| block[..4] == block[4..]));
    }
    for (band, frame) in frames.windows(2).enumerate() {
        let [before, after] = [0, 1].map(|i| frame[i].chunks_exact(16 * row));
        let changed: Vec<_> = before.zip(after).map(|(a, b)| a != b).collect();
        assert_eq!(changed, std::array::from_fn::<_, 6, _>(|i| i == band));
    }
}

#[test]
fn a_model_wears_the_gloss_and_shows_the_meshes_that_the_page_names() {
    use loom_render::scene_pictures::{ModelLibrary, PanelTexture, ScenePictures, Trust as SceneTrust};
    use loom_runtime::page::{Page, Surface};
    let mut words = vec![0x334d4754, 2, 1, 0, 1, 0, 0, 0, 1f32.to_bits(), 0, 0, 1f32.to_bits(), 0, 0.5f32.to_bits(), u32::MAX, 1, 1];
    words.extend([3, 1, 8, 0, 4, u32::from_le_bytes(*b"Flag")]);
    words.extend([-1f32, -1., 0., 1., -1., 0., 0., 1., 0.].map(f32::to_bits));
    words.extend([0, 1, 2]);
    let data: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let model = ModelLibrary::default().asset("flag.glb", None, Some(&data), SceneTrust::App).unwrap();
    let drawn = |look: &str| {
        let bytes = compiled(&format!(r##"
Scene3D(camera: .ortho(size: 2, position: [0, 0, 10], target: [0, 0, 0]), background: "#336699", linear: true) {{
    Light(.ambient, intensity: 1)
    Model("flag.glb"){look}
}}.frame(width: 32, height: 32)
"##));
        let mut surface = Surface { viewport: Size { width: 32., height: 32. }, now: 1., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.models.push(("flag.glb".into(), model.clone()));
        [1., 1.1].map(|now| {
            surface.now = now;
            let snap = page.step(&[], &[], surface, &mut Room).unwrap();
            pictures.prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| {
                PanelTexture::sprite(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).ok()
            }, |_| Ok(None)).unwrap();
            let pixel = (16 * 32 + 16) * 4;
            <[u8; 4]>::try_from(&pictures.images()[0].pixels[pixel..pixel + 4]).unwrap()
        })
    };
    let (red, black, ground) = ([255, 0, 0, 255], [0, 0, 0, 255], [51, 102, 153, 255]);
    assert_eq!(drawn(""), [red; 2]);
    let flag = r##".material(.gloss("#ffffff", texture: ["asset": "two", "filter": "nearest", "slide": ["by": [0.5, 0], "span": 0.05, "every": 9]]))"##;
    assert_eq!(drawn(flag), [black, red]);
    let glow = r##".material(.gloss("#000000", emissive: ["asset": "two", "filter": "nearest", "offset": [0.5, 0]]))"##;
    assert_eq!(drawn(glow), [[255; 4]; 2]);
    assert_eq!(drawn(r#".meshes(hide: ["*"])"#), [ground; 2]);
    assert_eq!(drawn(r#".meshes(hide: ["*"], show: ["flag"])"#), [red; 2]);
}

#[test]
fn a_3d_scene_is_drawn_again_only_when_its_picture_changes() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    use std::sync::Arc;
    let clock = "shader made \"\"\"\nLOOM_MATERIAL(made) { return half4(half3(fract(u.time), 0.2, 0.8), 1.0); }\n\"\"\"\n";
    let still = clock.replace("fract(u.time)", "surface.normal.y");
    for (material, shader, clouds, reads_time) in [
        ("", "", "", false),
        (".material(.pbr(\"#cc7744\", roughness: 0.4))", "", "", false),
        (".material(.shader(\"made\"))", still.as_str(), "", false),
        (".material(.shader(\"made\"))", clock, "", true),
        ("", "", ", cloudShadows: true", true),
    ] {
        let source = format!(r##"
state width = 10
state tint = "#cc7744"
VStack {{
    Scene3D(camera: .perspective(fov: 40, position: [0, 2, 9], target: [0, 0, 0]){clouds}) {{
        Light(.ambient, intensity: 0.4)
        Light(.directional, intensity: 0.8, direction: [-0.4, -1, -0.5])
        Mesh(.sphere).size(3).color(tint){material}
        Mesh(.plane).size([9, 1, 9]).position([0, -2, 0])
    }}.frame(width: 96, height: 72)
    Rect().fill("#ff0000").frame(width: width, height: 10)
}}
{shader}"##);
        let bytes = compiled(&source);
        let mut surface = Surface { viewport: Size { width: 96., height: 96. }, now: 1., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut pictures = ScenePictures::default();
        let mut last = None;
        let mut draw = |now, scale, event: Option<(u32, Input<'_>)>| {
            surface.now = now;
            let events: Vec<_> = event.map(|(slot, value)| Event::Set(SlotId(slot), value)).into_iter().collect();
            let snap = page.step(&events, &[], surface, &mut Room).unwrap();
            pictures.prepare_frame(&snap, scale, true).unwrap();
            let pixels = pictures.images()[0].pixels.clone();
            let is_kept = last.as_ref().is_some_and(|last| Arc::ptr_eq(last, &pixels));
            if !reads_time {
                let mut fresh = ScenePictures::default();
                fresh.prepare_frame(&snap, scale, true).unwrap();
                assert!(fresh.images()[0].pixels == pixels, "{material} at {now}");
            }
            last = Some(pixels);
            is_kept
        };
        assert!(!draw(1., 1., None));
        assert_eq!(draw(1.1, 1., Some((0, Input::Int(20)))), !reads_time, "{material}{clouds}");
        assert!(draw(1.1, 1., Some((0, Input::Int(30)))), "{material}{clouds}");
        assert!(!draw(1.1, 1., Some((1, Input::Text("#44cc77")))));
        assert_eq!(draw(1.2, 1., Some((0, Input::Int(40)))), !reads_time);
        assert!(!draw(1.2, 2., Some((0, Input::Int(50)))));
        assert!(draw(1.2, 2., Some((0, Input::Int(60)))));
    }
}

#[test]
fn a_panel_at_rest_is_not_drawn_again() {
    use loom_render::scene_pictures::{PanelTexture, ScenePictures};
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let bytes = compiled(r##"
state shown = true
state x = 0.0
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000") {
    if shown { Panel3D(.texture, width: 2) { Rect() }.frame(width: 100, height: 100).position([x, 0, 0]) }
}.frame(width: 100, height: 100)
"##);
    let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let mut asked = 0;
    let mut draw = |event: Option<Event<'_>>| {
        surface.now += 0.1;
        let snap = page.step(event.as_slice(), &[], surface, &mut Room).unwrap();
        let is_drawn = pictures.prepare_panels(&snap, 1., true, |_, _| {
            asked += 1;
            Ok(Some(PanelTexture::new(1, 1, vec![255, 0, 0, 255]).unwrap()))
        }).unwrap();
        let center = (50 * 100 + 50) * 4;
        (is_drawn, pictures.images()[0].pixels[center..center + 4] != [0, 0, 0, 255], asked)
    };
    assert_eq!(draw(None), (true, true, 1));
    assert_eq!(draw(None), (false, true, 1));
    assert_eq!(draw(Some(Event::Set(SlotId(0), Input::Bool(false)))), (true, false, 1));
}

#[test]
fn a_surface_that_waits_for_its_picture_is_drawn_again_only_when_it_comes() {
    use loom_render::scene_pictures::{PanelTexture, ScenePictures};
    use loom_runtime::page::{Page, Surface};
    use std::sync::Arc;
    let bytes = compiled(r##"
Scene3D(camera: .perspective(fov: 45, position: [0, 0, 5], target: [0, 0, 0]), shadows: false, linear: true) {
    Light(.ambient, intensity: 1)
    Mesh(.plane).size(3).rotation([90, 0, 0]).material(.gloss("#ffffff", texture: "late", emissive: "half"))
}.frame(width: 80, height: 80)
"##);
    let picture = |side: usize, color: fn(usize) -> [u8; 4]| {
        PanelTexture::sprite(side, side, (0..side * side).flat_map(|i| color(i % side)).collect()).unwrap()
    };
    let half = picture(32, |x| if x < 16 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
    let green = picture(4, |_| [0, 255, 0, 255]);
    let mut surface = Surface { viewport: Size { width: 80., height: 80. }, now: 1., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let frames = [false, false, true, true].map(|has_come| {
        surface.now += 0.1;
        let snap = page.step(&[], &[], surface, &mut Room).unwrap();
        pictures.await_sprite();
        let shown = |name: &str| match name {
            "half" => Some(half.clone()),
            "late" if has_come => Some(green.clone()),
            _ => None,
        };
        pictures.prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), shown, |_| Ok(None)).unwrap();
        pictures.images()[0].pixels.clone()
    });
    let kept: Vec<_> = frames.windows(2).map(|pair| Arc::ptr_eq(&pair[0], &pair[1])).collect();
    assert_eq!(kept, [true, false, true]);
    let at = |frame: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&frame[(y * 80 + x) * 4..][..4]).unwrap();
    assert_eq!(at(&frames[0], 40, 40), [0; 4]);
    assert!(at(&frames[2], 30, 40).iter().zip([255, 255, 0, 255]).all(|(a, b)| a.abs_diff(b) <= 1));
}

#[test]
fn a_moving_3d_scene_is_drawn_once_for_each_step_of_its_clock() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    use std::sync::Arc;
    let bytes = compiled(r##"
state width = 10
state turn = 0
VStack {
    Scene3D(camera: .perspective(fov: 40, position: [0, 2, 9], target: [0, 0, 0])) {
        Light(.directional, intensity: 0.8, direction: [-0.4, -1, -0.5])
        Mesh(.box).size(3).rotation([0, turn, 0]).animation(.easeInOut(1))
    }.frame(width: 96, height: 72)
    Rect().fill("#ff0000").frame(width: width, height: 10)
}
"##);
    let mut surface = Surface { viewport: Size { width: 96., height: 96. }, now: 1., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let mut frames = Vec::new();
    let steps = [(1., 0, 10), (1.1, 1, 80), (1.2, 0, 11), (1.3, 0, 12), (1.3, 0, 13), (1.301, 0, 14), (1.4, 0, 15)];
    let rest = (15..30).map(|i| (f64::from(i) / 10., 0, i64::from(i) + 1));
    for (now, slot, value) in steps.into_iter().chain(rest) {
        surface.now = now;
        let snap = page.step(&[Event::Set(SlotId(slot), Input::Int(value))], &[], surface, &mut Room).unwrap();
        pictures.prepare_frame(&snap, 1., true).unwrap();
        frames.push(pictures.images()[0].pixels.clone());
    }
    let kept: Vec<_> = frames.windows(2).map(|pair| Arc::ptr_eq(&pair[0], &pair[1])).collect();
    assert_eq!(kept[..6], [false, false, false, true, true, false]);
    assert_eq!(kept[kept.len() - 5..], [true; 5]);
    assert!(kept[6..12].iter().all(|kept| !kept));
    assert!(frames[2] != frames[3] && frames[3] != frames[6] && frames[6] != frames[7]);
}

#[test]
fn matched_geometry_departs_from_the_animated_scene_frame() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state tall = true
state open = true
ZStack(alignment: .bottom) {
    if open {
        Rect().fill("#336699").frame(width: 200, height: tall ? 120 : 60)
            .matchedGeometry("panel").animation(duration: 0.4, curve: "linear")
    }
    if !open {
        Rect().fill("#996633").frame(width: 80, height: 40)
            .matchedGeometry("panel").animation(duration: 0.4, curve: "linear")
    }
}.frame(width: 200, height: 200)
"##;
    let bytes = compiled(source);
    let mut surface = Surface { viewport: Size { width: 200., height: 200. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    surface.now = 0.05;
    let _ = page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
    surface.now = 0.15;
    let _ = page.step(&[], &[], surface, &mut Room).unwrap();
    let snap = page.step(&[Event::Set(SlotId(1), Input::Bool(false))], &[], surface, &mut Room).unwrap();
    let frame = snap.display.drawing().unwrap().commands.iter().find_map(|c| match c.step {
        Step::Fill { shell, .. } => Some(shell.frame),
        _ => None,
    }).expect("arriving matched fill");
    assert!((frame.height - 105.).abs() < 1e-6, "got {frame:?}");
    assert!((frame.y - 95.).abs() < 1e-6, "got {frame:?}");
}

#[test]
fn a_view_that_leaves_shrinks_around_its_anchor_where_it_is_shown() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    for (look, anchor) in [
        ("", [50., 40.]),
        (".offset(x: 6, y: -4)", [56., 36.]),
        (".anchor(x: 0, y: 0).scale(0.5)", [40., 30.]),
        (".anchor(x: 1, y: 0.5).scale(0.5).offset(x: 6, y: -4)", [66., 36.]),
        (".keyframes(scale: [0, 1], duration: 1)", [50., 40.]),
        (".offset(x: 6, y: -4).keyframes(scale: [0, 1], duration: 1)", [56., 36.]),
    ] {
        let source = format!(r##"
meta structuralAnimation = 0
state shown = true
ZStack(alignment: .topLeading) {{
    ZStack(alignment: .topLeading) {{
        if shown {{
            Rect().fill("#ff0000").frame(width: 20, height: 20){look}.transition("|shrink@0.5/1/linear")
        }}
    }}.frame(width: 40, height: 40).margin(leading: 40, top: 30)
}}.frame(width: 100, height: 100)
"##);
        let bytes = compiled(&source);
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.5;
        page.step(&[], &[], surface, &mut Room).unwrap();
        page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
        surface.now = 1.75;
        let shown = page.step(&[], &[], surface, &mut Room).unwrap();
        let [sample] = &shown.display.drawing().unwrap().exits.samples[..] else { panic!("{look}") };
        let (frame, [across, down]) = (sample.frame, sample.anchor);
        assert!(sample.pose.scale < 1., "{look}");
        assert_eq!([frame.x + frame.width * across, frame.y + frame.height * down], anchor, "{look}");
        assert_eq!(sample.zoom, look.contains("keyframes").then_some((1.5, anchor)), "{look}");
    }
}

#[test]
fn a_view_with_a_transition_comes_and_goes_the_same_with_reduced_motion() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    for transition in ["fade", "fade/1/linear|fade/1/linear", "none|fade/1/linear", "grow@0.5/1/linear|shrink@0.5/1/linear"] {
        let source = format!(r##"
meta structuralAnimation = 0
state shown = false
ZStack(alignment: .topLeading) {{
    if shown {{ Rect().fill("#ff0000").frame(width: 20, height: 20).transition("{transition}").animation(duration: 1, curve: "linear") }}
}}.frame(width: 100, height: 100)
"##);
        let bytes = compiled(&source);
        let [usual, calm] = [false, true].map(|reduces_motion| {
            let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., reduces_motion, ..Surface::default() };
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            let mut frames = Vec::new();
            for shown in [true, false] {
                surface.now += 2.;
                page.step(&[Event::Set(SlotId(0), Input::Bool(shown))], &[], surface, &mut Room).unwrap();
                for step in [0.25, 0.25, 1.] {
                    surface.now += step;
                    let next = page.step(&[], &[], surface, &mut Room).unwrap();
                    let scene = next.display.drawing();
                    let commands = scene.map_or(Vec::new(), |scene| scene.commands.clone());
                    let leaving: Vec<_> = scene.iter().flat_map(|scene| &scene.exits.samples).map(|sample| (sample.frame, sample.pose.opacity, sample.pose.scale)).collect();
                    frames.push((commands, leaving, next.moves_on));
                }
            }
            frames
        });
        assert_eq!(usual[4].1.iter().map(|leaving| leaving.1).collect::<Vec<_>>(), [0.5], "{transition}");
        assert_eq!(calm, usual, "{transition}");
    }
}

#[test]
fn keyframes_and_flights_stand_still_with_reduced_motion_while_a_transition_plays() {
    use loom_runtime::{display::{Effect, Step}, page::{Page, Surface}, session::{Event, Input}};
    let looping = r##"if shown { Rect().fill("#ff0000").frame(width: 20, height: 20).transition("fade/1/linear").keyframes(x: [10, 0], duration: 2, repeat: true, curve: "linear") }"##;
    let flight = r##"if shown { Rect().fill("#ff0000").frame(width: 20, height: 20).margin(leading: 60).matchedGeometry("mark").transition("fade/1/linear").animation(duration: 1, curve: "linear") }
    else { Rect().fill("#ff0000").frame(width: 20, height: 20).matchedGeometry("mark") }"##;
    for (source, motionless) in [(looping, "keyframes"), (flight, "flight")] {
        let bytes = compiled(&format!("meta structuralAnimation = 0\nstate shown = false\nZStack(alignment: .topLeading) {{ {source} }}.frame(width: 100, height: 100)"));
        let [usual, calm] = [false, true].map(|reduces_motion| {
            let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., reduces_motion, ..Surface::default() };
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            surface.now = 3.;
            page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
            [3.5, 5.].map(|now| {
                surface.now = now;
                let shown = page.step(&[], &[], surface, &mut Room).unwrap();
                let mut steps: Vec<_> = shown.display.drawing().unwrap().commands.iter().map(|command| command.step.clone()).collect();
                let mut opacity = None;
                steps.retain(|step| match step {
                    Step::Group { effect: Effect::Opacity(shown), .. } => {
                        opacity = Some(*shown);
                        false
                    }
                    _ => true,
                });
                (opacity, steps)
            })
        });
        let [middle, rest] = calm;
        assert_eq!((middle.0, rest.0), (Some(0.5), None), "{motionless}");
        assert_eq!(middle.1, rest.1, "{motionless}");
        assert_ne!(usual[0].1, rest.1, "{motionless}");
    }
}

#[test]
fn a_transition_goes_on_when_the_page_gets_another_size_or_scale() {
    use loom_runtime::{display::Grid, page::{Page, Surface}, session::{Event, Input}};
    let old = ([200., 200.], 1.);
    let changes: [[([f64; 2], f64); 3]; 5] = [
        [([300., 260.], 1.); 3],
        [([120., 140.], 1.); 3],
        [([199., 200.], 1.), ([180., 190.], 1.), ([150., 170.], 1.)],
        [([200., 200.], 2.); 3],
        [([200., 200.], 1.), ([300., 260.], 2.), ([300., 260.], 2.)],
    ];
    for transition in ["fade/1/linear|fade/1/linear", "grow@0.5/1/linear|shrink@0.5/1/linear", "slide|fade/1/linear", "slideLeading|fade/1/linear", "slideTop/1/linear|slideBottom/1/linear", "fade/1/linear+x30|fade/1/linear+x30"] {
        for place in [".topLeading", ".center", ".bottomTrailing"] {
            let bytes = compiled(&format!(r##"
meta structuralAnimation = 0
state shown = false
ZStack(alignment: {place}) {{
    if shown {{ Rect().fill("#ff0000").frame(width: 40, height: 40).transition("{transition}") }}
}}.fillWidth().fillHeight()
"##));
            let set = |surface: &mut Surface, ([width, height], scale): ([f64; 2], f64)| {
                surface.viewport = Size { width, height };
                surface.grid = Grid { factor: 1., backing: scale };
            };
            let frame = |page: &mut Page, surface: Surface, events: &[Event]| {
                let next = page.step(events, &[], surface, &mut Room).unwrap();
                let scene = next.display.drawing();
                let commands = scene.map_or(Vec::new(), |scene| scene.commands.clone());
                let leaving: Vec<_> = scene.iter().flat_map(|scene| &scene.exits.samples).map(|sample| (sample.frame, sample.pose)).collect();
                (commands, leaving, next.moves_on)
            };
            let open = |start| {
                let mut surface = Surface { now: 0., ..Surface::default() };
                set(&mut surface, start);
                (Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap(), surface)
            };
            let (show, hide) = ([Event::Set(SlotId(0), Input::Bool(true))], [Event::Set(SlotId(0), Input::Bool(false))]);
            for change in changes {
                let [(mut page, mut surface), (mut unchanged, mut steady)] = [open(old), open(old)];
                (surface.now, steady.now) = (1., 1.);
                frame(&mut page, surface, &show);
                frame(&mut unchanged, steady, &show);
                for (passed, next) in [0.0625, 0.125, 0.5].into_iter().zip(change) {
                    surface.now = 1. + passed;
                    set(&mut surface, next);
                    let shown = frame(&mut page, surface, &[]);
                    let (mut still, mut calm) = open(next);
                    calm.now = 1.;
                    frame(&mut still, calm, &show);
                    (calm.now, steady.now) = (surface.now, surface.now);
                    let mut expected = frame(&mut still, calm, &[]);
                    let begun = frame(&mut unchanged, steady, &[]).0;
                    if transition.starts_with("slideLeading") {
                        let last = begun.len() - 1;
                        expected.0[..last].clone_from_slice(&begun[..last]);
                    }
                    assert_eq!(shown, expected, "{transition} {place} {next:?} in");
                }

                let [(mut page, mut surface), (mut still, _)] = [open(old), open(old)];
                for (now, event) in [(1., &show[..]), (2.5, &[]), (3., &hide)] {
                    surface.now = now;
                    assert_eq!(frame(&mut page, surface, event), frame(&mut still, surface, event));
                }
                for (passed, next) in [0.0625, 0.125, 0.5].into_iter().zip(change) {
                    let mut calm = surface;
                    set(&mut calm, old);
                    (surface.now, calm.now) = (3. + passed, 3. + passed);
                    set(&mut surface, next);
                    let shown = frame(&mut page, surface, &[]);
                    assert_eq!(shown.1.len(), 1, "{transition} {place} {next:?} out");
                    assert_eq!(shown, frame(&mut still, calm, &[]), "{transition} {place} {next:?} out");
                }
                surface.now = 4.5;
                assert_eq!(frame(&mut page, surface, &[]), (Vec::new(), Vec::new(), false), "{transition} {place}");

                let changed = change.into_iter().find(|next| *next != old).unwrap();
                let (mut page, mut surface) = open(old);
                surface.now = 1.;
                set(&mut surface, changed);
                let shown = frame(&mut page, surface, &show);
                surface.now = 3.;
                assert_eq!(shown, frame(&mut page, surface, &[]), "{transition} {place} {changed:?} at once");
                surface.now = 4.;
                set(&mut surface, old);
                assert_eq!(frame(&mut page, surface, &hide), (Vec::new(), Vec::new(), false), "{transition} {place} {changed:?} at once");
            }
        }
    }
}

#[test]
fn a_growing_view_keeps_its_center_inside_moved_stacks_when_it_or_its_parent_leaves() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    for (inner, outer, center) in [
        ("", "", [50., 40.]),
        (".offset(x: 6, y: -4)", "", [56., 36.]),
        (".offset(x: 6, y: -4)", ".offset(x: 8, y: 8)", [64., 44.]),
        (".offset(x: 6, y: -4)", ".scale(0.5)", [56., 36.]),
        (".offset(x: 6, y: -4)", ".scale(0.5).offset(x: 8, y: 8)", [64., 44.]),
    ] {
        let source = format!(r##"
meta structuralAnimation = 0
state shown = true
ZStack(alignment: .topLeading) {{
    ZStack(alignment: .topLeading) {{
        if shown {{
            Rect().fill("#ff0000").frame(width: 20, height: 20).keyframes(scale: [0, 1], duration: 1).transition("|fade/1/linear")
        }}
    }}.frame(width: 40, height: 40){inner}.margin(leading: 40, top: 30)
    ZStack(alignment: .topLeading) {{
        ZStack(alignment: .topLeading) {{
            Rect().fill("#00ff00").frame(width: 20, height: 20).keyframes(scale: [0, 1], duration: 1)
        }}.frame(width: 40, height: 40).transition("|fade/1/linear")
    }}.frame(width: 40, height: 40){inner}.margin(leading: 40, top: 30)
}}.frame(width: 100, height: 100){outer}
"##);
        let bytes = compiled(&source);
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 1., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.5;
        let shown = page.step(&[], &[], surface, &mut Room).unwrap();
        let sources = &shown.display.drawing().unwrap().exits.sources;
        let children: Vec<_> = sources.iter().flat_map(|source| &source.scales).map(|(_, scale)| scale.sample(1.75)).collect();
        assert_eq!(children, [Some((1.5, center))], "{inner} {outer}");
        page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
        surface.now = 1.75;
        let shown = page.step(&[], &[], surface, &mut Room).unwrap();
        let [sample] = &shown.display.drawing().unwrap().exits.samples[..] else { panic!("{inner} {outer}") };
        assert_eq!(sample.zoom, Some((1.5, center)), "{inner} {outer}");
    }
}

#[test]
fn last_transitioning_element_keeps_its_follower_order_while_exiting() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
meta structuralAnimation = 0
state shown = true
ZStack(alignment: .topLeading) {
    if shown {
        Rect().fill("#111111").frame(width: 40, height: 40).transition("fade|fade")
    }
    Rect().fill("#cccccc").frame(width: 80, height: 2).margin(top: 20)
}.frame(width: 80, height: 80)
"##;
    let bytes = compiled(source);
    let mut surface = Surface { viewport: Size { width: 80., height: 80. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    surface.now = 0.05;
    let snap = page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
    let scene = snap.display.drawing().unwrap();
    assert_eq!(scene.exits.samples.len(), 1);
    assert_eq!(scene.exits.samples[0].before, Some(0));
    assert_eq!(scene.exits.samples[0].scope, Some(0));
}

#[test]
fn a_leaving_view_is_drawn_below_what_comes_after_it() {
    use loom_runtime::{
        display::{Command, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let old = r##"ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.transition("fade/0.4|fade/0.4")"##;
    let new = r##"Rect().fill("#003399").frame(width: 30, height: 60)"##;
    let hint = r##"Rect().fill("#33cc66").frame(width: 5, height: 5)"##;
    for (name, body, below) in [
        ("a later branch", format!("if shown {{ {old} }}\nif !shown {{ {new} }}"), true),
        ("an earlier branch", format!("if !shown {{ {new} }}\nif shown {{ {old} }}"), false),
        ("the other side", format!("if shown {{ {old} }} else {{ {new} }}"), false),
        ("a branch inside of a later one", format!("if shown {{ {old} }}\nif true {{ if !shown {{ {new} }} }}"), true),
        ("a later branch that loses a view", format!("if shown {{ {old} }}\nif shown {{ {hint} }} else {{ {new} }}"), false),
        ("a view that was hidden", format!("if shown {{ {old} }}\n{new}.hidden(shown)"), true),
        ("a lower view", format!("if shown {{ {old} }}\nif !shown {{ {new}.zIndex(-1) }}"), false),
        ("a higher view", format!("if !shown {{ {new}.zIndex(1) }}\nif shown {{ {old} }}"), true),
        ("a branch that goes with the view", format!("if shown {{ if true {{ {old} }} }}\nif !shown {{ {new} }}"), true),
        ("a branch outside of its stack", format!("VStack {{ if shown {{ {old} }} }}\nif !shown {{ {new} }}"), true),
        ("a branch before its stack", format!("if !shown {{ {new} }}\nVStack {{ if shown {{ {old} }} }}"), false),
        ("a view inside of a new stack", format!("if shown {{ {old} }}\nif !shown {{ VStack {{ {new} }} }}"), true),
        ("a view that is higher, but less", format!("if shown {{ {old}.zIndex(2) }}\nif !shown {{ {new}.zIndex(1) }}"), false),
        ("a lifted group", format!("Group {{ if shown {{ {old} }} }}.zIndex(3)\nif !shown {{ {new}.zIndex(1) }}"), false),
        ("another new branch", format!("if shown {{ {old} }} else if true {{ {new} }}"), false),
        ("a new view between two", format!("if shown {{ {old} }}\nif !shown {{ {new} }}\n{hint}"), true),
        ("a new view before another in a later stack", format!("if shown {{ {old} }}\nVStack {{ if !shown {{ {new} }}\n{hint} }}"), true),
        ("a view that is clear at first", format!("if shown {{ {old} }}\nif !shown {{ ZStack {{ {new} }}.transition(\"fade/0.4|fade/0.4\") }}"), true),
        ("a view that is clear at first, before", format!("if !shown {{ ZStack {{ {new} }}.transition(\"fade/0.4|fade/0.4\") }}\nif shown {{ {old} }}"), false),
        ("a row before one that gains a view", format!("for i in range(shown ? 0 : 1, 3) key i {{ VStack {{ if !shown && i == 1 {{ {new} }}\n{hint} }}.transition(\"|fade/0.4\") }}"), true),
        ("a row before one that swaps its view", format!("for i in range(shown ? 0 : 1, 3) key i {{ VStack {{ if shown || i != 1 {{ {hint} }} else {{ {new} }} }}.transition(\"|fade/0.4\") }}"), true),
        ("a row after one that gains a view", format!("for i in range(0, shown ? 3 : 2) key i {{ VStack {{ if !shown && i == 1 {{ {new} }}\n{hint} }}.transition(\"|fade/0.4\") }}"), false),
        ("a new row in place of the last", format!("for i in range(shown ? 0 : 1, shown ? 1 : 2) key i {{ ZStack {{ if i == 0 {{ {hint} }} else {{ {new} }} }}.transition(\"|fade/0.4\") }}"), false),
        ("a row whose neighbours change places", format!("for i in (shown ? [0, 1, 2, 3] : [3, 0, 2]) key i {{ VStack {{ if !shown && i == 3 {{ {new} }} else {{ {hint} }} }}.transition(\"|fade/0.4\") }}"), false),
        ("a view before a lifted group", format!("if shown {{ {old} }}\nGroup {{ VStack {{ {hint} }}.zIndex(2)\nVStack {{ if !shown {{ {new} }}\n{hint} }}.zIndex(1) }}.zIndex(3)"), true),
        ("a row before one that swaps its view and moves back", format!("for i in (shown ? [0, 1, 2] : [2, 1]) key i {{ VStack {{ if i == 2 {{ {new} }} else if shown {{ {hint} }} else {{ {hint} }} }}.transition(\"|fade/0.4\") }}"), false),
        ("a view inside of a card with a border", format!("VStack {{ if shown {{ {old} }} }}.frame(width: 80, height: 80).background(\"#003399\").border(\"#33cc66\", width: 2)"), false),
        ("a view inside of a border with two sides", format!("ZStack {{ {hint}\nif shown {{ {old} }} }}.frame(width: 60, height: 40).border(\"#003399\", top: 4, bottom: 4)"), true),
        ("a view alone on a card with two sides", format!("ZStack {{ if shown {{ {old} }} }}.frame(width: 60, height: 40).background(\"#242424\").border(\"#003399\", top: 4, bottom: 4)"), true),
        ("a view that leaves with many", format!("if shown {{ {old}\nVStack {{ for i in range(70) {{ {hint} }} }} }}\nif !shown {{ {new} }}"), true),
    ] {
        let bytes = compiled(&format!("state shown = true\nZStack {{\n{body}\n}}.frame(width: 100, height: 100)\n"));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        for (now, events) in [(1., vec![Event::Set(SlotId(0), Input::Bool(false))]), (1.1, vec![])] {
            surface.now = now;
            let snap = page.step(&events, &[], surface, &mut Room).unwrap();
            let scene = snap.display.drawing().unwrap();
            let [sample] = scene.exits.samples[..] else { panic!("{name}: {} views leave", scene.exits.samples.len()) };
            let blue = |c: &Command| matches!(c.step, Step::Fill { color, .. } if (color[2] - 0.6).abs() < 1e-6);
            let Some(at) = scene.commands.iter().position(blue) else {
                assert!(now == 1. && sample.before.is_none(), "{name} at {now}");
                continue;
            };
            assert_eq!(sample.before.is_some_and(|before| before <= at), below, "{name} at {now}");
            assert!(sample.before.is_none_or(|before| !below || !scene.commands[..before].iter().any(blue)), "{name} at {now}");
        }
    }
}

#[test]
fn a_view_that_leaves_below_others_lies_under_the_first_with_its_name() {
    use loom_runtime::{
        display::{Command, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let view = |color: &str, more: &str| format!(r##"Rect().fill("{color}").frame(width: 20, height: 20){more}"##);
    let old = |id: &str| view("#cc6633", &format!(r#".transition("|fade/0.4+below").id("{id}")"#));
    let (plain, tip) = (view("#33cc66", ""), view("#003399", r#".id("tip_2")"#));
    for (name, body, below) in [
        ("the view after it", format!("{plain}\nif shown {{ {} }}\nif !shown {{ {tip} }}", old("tip_1")), 1),
        ("the view before it", format!("{plain}\nif !shown {{ {tip} }}\n{plain}\nif shown {{ {} }}", old("tip_1")), 1),
        ("a view that was there", format!("{plain}\n{tip}\n{plain}\nif shown {{ {} }}", old("tip_1")), 1),
        ("a name cut at a dash", format!("{plain}\n{tip}\n{plain}\nif shown {{ {} }}", old("tip-1")), 1),
        ("a name without a mark", format!("{plain}\n{tip}\n{plain}\nif shown {{ {} }}", old("tip")), 1),
        ("no name", format!("{plain}\n{tip}\n{plain}\nif shown {{ {} }}", old("")), 0),
        ("another name", format!("{plain}\n{tip}\n{plain}\nif shown {{ {} }}\n{plain}", old("hint_1")), 3),
        ("a longer name", format!("{plain}\n{tip}\n{plain}\nif shown {{ {} }}\n{plain}", old("tip_2_1")), 1),
        ("a higher view", format!("{}\n{plain}\n{plain}\nif shown {{ {} }}\n{plain}", view("#003399", r#".id("tip_2").zIndex(1)"#), old("tip_1")), 0),
        ("a view in a group", format!("{plain}\nGroup {{ {tip} }}\n{plain}\nif shown {{ {} }}", old("tip_1")), 1),
        ("a view in a stack", format!("{plain}\nVStack {{ {tip} }}\n{plain}\nif shown {{ {} }}\n{plain}", old("tip_1")), 3),
    ] {
        let bytes = compiled(&format!("state shown = true\nZStack {{\n{body}\n}}.frame(width: 100, height: 100)\n"));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        for (now, events) in [(1., vec![Event::Set(SlotId(0), Input::Bool(false))]), (1.1, vec![])] {
            surface.now = now;
            let snap = page.step(&events, &[], surface, &mut Room).unwrap();
            let scene = snap.display.drawing().unwrap();
            let [sample] = scene.exits.samples[..] else { panic!("{name}: {} views leave", scene.exits.samples.len()) };
            let fills = |commands: &[Command]| commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count();
            assert_eq!(fills(&scene.commands[..sample.before.unwrap_or(scene.commands.len())]), below, "{name} at {now}");
        }
    }
}

#[test]
fn a_view_that_leaves_below_another_stays_below_it_when_that_one_leaves_too() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    for rest in ["", "Rect().fill(\"#33cc66\").frame(width: 5, height: 5)"] {
        let bytes = compiled(&format!(r##"
state step = 0
ZStack {{
    Rect().fill("#ffffff").frame(width: 9, height: 9)
    for i in (step < 2 ? [step] : []) key i {{
        Rect().fill("#cc6633").frame(width: 20 + i * 10, height: 20).transition("|fade/0.4+below").id("tip_\(i)")
    }}
    {rest}
}}.frame(width: 100, height: 100)
"##));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        for (now, step, widths) in [(1., 1, &[20.][..]), (1.1, 2, &[20., 30.]), (1.2, 2, &[20., 30.]), (1.45, 2, &[30.])] {
            surface.now = now;
            let snap = page.step(&[Event::Set(SlotId(0), Input::Int(step))], &[], surface, &mut Room).unwrap();
            let samples = &snap.display.drawing().unwrap().exits.samples;
            assert_eq!(samples.iter().map(|sample| sample.frame.width).collect::<Vec<_>>(), widths, "{rest} at {now}");
            assert!(samples.windows(2).all(|pair| pair[0].before == pair[1].before), "{rest} at {now}");
        }
    }
}

#[test]
fn views_that_leave_below_another_one_after_another_keep_the_order_they_left_in() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = compiled(r##"
state step = 0
ZStack {
    for i in (step == 0 ? [1, 2, 3, 4] : step == 1 ? [1, 2, 3] : step == 2 ? [1, 2] : [1]) key i {
        Rect().fill("#cc6633").frame(width: i * 10, height: 20).transition(i == 3 ? "|fade/0.4" : "|fade/0.4+below").id("tip_\(i)")
    }
}.frame(width: 100, height: 100)
"##);
    let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.step(&[], &[], surface, &mut Room).unwrap();
    for (now, step, under, over) in [(1., 1, &[40.][..], &[][..]), (1.1, 2, &[40.], &[30.]), (1.2, 3, &[40., 20.], &[30.])] {
        surface.now = now;
        let snap = page.step(&[Event::Set(SlotId(0), Input::Int(step))], &[], surface, &mut Room).unwrap();
        let samples = &snap.display.drawing().unwrap().exits.samples;
        let widths = |is_under| samples.iter().filter(|sample| sample.before.is_some() == is_under).map(|sample| sample.frame.width).collect::<Vec<_>>();
        assert_eq!((&widths(true)[..], &widths(false)[..]), (under, over), "at {now}");
    }
}

#[test]
fn a_view_that_leaves_second_finds_its_place_in_a_container_that_changed() {
    use loom_runtime::{
        display::{Command, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let old = r##"if step == 0 { ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.transition("|fade/0.8") }
        if step < 3 { ZStack { Rect().fill("#cc3366").frame(width: 30, height: 60) }.transition("|fade/0.8") }"##;
    for (name, body) in [
        ("no longer clipped", format!("ZStack {{ ZStack {{ {old} }}\nRect().fill(\"#33cc66\").frame(width: 5, height: 5) }}.clip(step < 2)")),
        ("no longer see-through", format!("ZStack {{ {old} }}.frame(width: 80, height: 80).border(\"#003399\", top: 4, bottom: 4).opacity(step < 2 ? 0.5 : 1)")),
    ] {
        let bytes = compiled(&format!("state step = 0\nZStack {{\n{body}\n}}.frame(width: 100, height: 100)\n"));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        for step in 1..=3 {
            surface.now = 1. + step as f64 / 10.;
            let snap = page.step(&[Event::Set(SlotId(0), Input::Int(step))], &[], surface, &mut Room).unwrap();
            if step < 3 {
                continue;
            }
            let scene = snap.display.drawing().unwrap();
            let sample = scene.exits.samples.iter().find(|sample| sample.frame.width == 30.).expect(name);
            let fills = |commands: &[Command]| commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count();
            assert!(fills(&scene.commands) > 0, "{name}");
            assert_eq!(sample.before.map(|before| fills(&scene.commands[..before])), Some(0), "{name}");
        }
    }
}

#[test]
fn a_leaving_row_stays_below_the_next_row_that_changes_later() {
    use loom_runtime::{
        display::{Command, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    for (name, rows, gains, below) in [
        ("gains a view", "range(step > 0 ? 1 : 0, 3)", 1, [0, 0]),
        ("another moves to the front", "(step == 0 ? [1, 0, 2, 3] : step == 1 ? [1, 2, 3] : [3, 1, 2])", 9, [1, 2]),
    ] {
        let bytes = compiled(&format!(r##"
state step = 0
ZStack {{
    for i in {rows} key i {{
        VStack {{
            if step == 2 && i == {gains} {{ Rect().fill("#003399").frame(width: 30, height: 60) }}
            Rect().fill("#33cc66").frame(width: 5, height: 5)
        }}.transition("|fade/0.4")
    }}
}}.frame(width: 100, height: 100)
"##));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        for (now, step) in [(1., 1), (1.1, 2)] {
            surface.now = now;
            let snap = page.step(&[Event::Set(SlotId(0), Input::Int(step))], &[], surface, &mut Room).unwrap();
            let scene = snap.display.drawing().unwrap();
            let [sample] = scene.exits.samples[..] else { panic!("{name}: {} views leave", scene.exits.samples.len()) };
            let fills = |commands: &[Command]| commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count();
            assert_eq!(sample.before.map(|before| fills(&scene.commands[..before])), Some(below[step as usize - 1]), "{name}, step {step}");
        }
    }
    for (name, body, count, below) in [
        ("a view of the row before a row that leaves", r##"for i in (step < 2 ? [0, 1, 2, 3] : [0, 2, 3]) key i {
            VStack {
                if step == 2 && i == 2 { Rect().fill("#003399").frame(width: 30, height: 60) }
                Rect().fill("#33cc66").frame(width: 5, height: 5)
                if step == 0 && i == 0 { ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.transition("|fade/0.4") }
            }.transition("|fade/0.4")
        }"##, 2, 1),
        ("a view alone in its stack", r##"VStack { if step == 0 { ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.transition("|fade/0.4") } }
        if step == 2 { Rect().fill("#003399").frame(width: 30, height: 60) }"##, 1, 0),
    ] {
        let bytes = compiled(&format!("state step = 0\nZStack {{\n{body}\n}}.frame(width: 100, height: 100)\n"));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        let snap = page.step(&[Event::Set(SlotId(0), Input::Int(1))], &[], surface, &mut Room).unwrap();
        let first = snap.display.drawing().unwrap().exits.samples[0].id;
        drop(snap);
        surface.now = 1.1;
        let snap = page.step(&[Event::Set(SlotId(0), Input::Int(2))], &[], surface, &mut Room).unwrap();
        let scene = snap.display.drawing().unwrap();
        assert_eq!(scene.exits.samples.len(), count, "{name}");
        let sample = scene.exits.samples.iter().find(|sample| sample.id == first).unwrap();
        let fills = |commands: &[Command]| commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count();
        assert_eq!(sample.before.map(|before| fills(&scene.commands[..before])), Some(below), "{name}");
    }
}

#[test]
fn a_view_that_leaves_a_pinned_header_stays_above_the_rows() {
    use loom_runtime::{
        display::{Display, Grid, Stage, Step},
        layout::tree::Kind,
        model::SlotId,
        session::{Event, Input},
    };
    let bytes = drawing_document(r##"
state shown = true
ScrollView { List(spacing: 0) {
    for i in range(50) key i {
        if i == 0 {
            HStack { if shown { ZStack { Rect().fill("#cc6633").frame(width: 60, height: 10) }.transition("|fade/0.4") } }.frame(width: 100, height: 20).background("#003399").sticky()
        } else {
            Rect().fill("#33cc66").frame(width: 100, height: 20)
        }
    }
} }.frame(width: 100, height: 100)
"##);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut display) = (PageLayout::default(), Display::default());
    let size = Size { width: 100., height: 100. };
    page.show(&mut session, &mut Lines, size).unwrap();
    page.display_at(Stage::at(0.), size, Grid::default(), &mut display);
    let scroll = page.layout.tree.nodes.iter().position(|n| n.kind == Kind::Scroll).unwrap() as u32;
    assert!(page.scroll_by(scroll, 10.));
    for (now, shown) in [(1., true), (2., false), (2.1, false)] {
        session.step(&[Event::Set(SlotId(0), Input::Bool(shown))]).unwrap();
        page.show(&mut session, &mut Lines, size).unwrap();
        page.display_at(Stage::at(now), size, Grid::default(), &mut display);
        let scene = display.drawing().unwrap();
        assert_eq!(scene.exits.samples.len(), usize::from(!shown), "{now}");
        let header = scene.commands.iter().position(|c| matches!(c.step, Step::Fill { color, .. } if (color[2] - 0.6).abs() < 1e-6)).unwrap();
        let row = scene.commands.iter().rposition(|c| matches!(c.step, Step::Fill { color, .. } if (color[1] - 0.8).abs() < 1e-6)).unwrap();
        assert!(row < header, "{now}");
        assert!(scene.exits.samples.iter().all(|sample| sample.before.is_none_or(|before| before > header)), "{now}");
    }
}

fn check_leaving_from_a_scrolled_list(bytes: &[u8], [before, meanwhile]: [f64; 2], leaving: usize) {
    use loom_render::hosted_exit::{Exits, MediaFrame};
    use loom_runtime::{page::{Page, Scroll, Surface}, session::{Event, Input}};
    let mut surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    surface.now = 0.5;
    page.step(&[], &[], surface, &mut Room).unwrap();
    let instance = page.scroll_instance(None).unwrap();
    surface.now = 1.;
    page.step(&[], &[Scroll { instance, distance: before }], surface, &mut Room).unwrap();
    surface.now = 2.;
    let shown = page.step(&[], &[], surface, &mut Room).unwrap();
    let picture = (0..shown.session.instances().len())
        .find(|&at| shown.layout.element(at).is_some_and(|e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Media))
        .unwrap();
    let (departure, owner_parent) = shown.layout.media_departure(picture).unwrap();
    assert!(owner_parent.is_some());
    let mut exits = Exits::default();
    exits.begin(&shown).unwrap();
    exits.remember(departure, MediaFrame {
        element: shown.session.instances()[picture].identity.0,
        source: "cat".into(),
        mode: "fill".into(),
        current: 0xffffffff,
        width: 20.,
        height: 10.,
        picture: None,
        followers: Vec::new(),
        owner_parent,
    }).unwrap();
    for (now, distance) in [(3., meanwhile), (3.1, 0.)] {
        surface.now = now;
        let next = page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[Scroll { instance, distance }], surface, &mut Room).unwrap();
        let views = next.display.drawing().map_or(0, |scene| scene.exits.samples.len());
        assert_eq!(views, leaving, "views, {before} and {meanwhile} at {now}");
        exits.begin(&next).unwrap();
        let mut pictures = 0;
        exits.sample(|_, _| {
            pictures += 1;
            Ok::<_, ()>(())
        }).unwrap();
        assert_eq!(pictures, leaving, "pictures, {before} and {meanwhile} at {now}");
    }
}

#[test]
fn a_view_that_leaves_a_header_whose_row_is_scrolled_away_is_gone_at_once() {
    let bytes = compiled(r##"
state shown = true
ScrollView { List(spacing: 0) {
    for i in range(50) key i {
        if i == 0 {
            HStack(spacing: 0) {
                if shown {
                    Rect().fill("#cc6633").frame(width: 20, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
                    Media("cat").frame(width: 20, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
                }
            }.frame(width: 100, height: 20).background("#003399").sticky()
        } else {
            Rect().fill("#33cc66").frame(width: 100, height: 20)
        }
    }
} }.frame(width: 100, height: 100)
"##);
    for (before, meanwhile, leaving) in [(0., 0., 1), (19., 0., 1), (20., 0., 0), (50., 0., 0), (0., 20., 0), (50., -50., 1)] {
        check_leaving_from_a_scrolled_list(&bytes, [before, meanwhile], leaving);
    }
}

#[test]
fn a_header_that_is_removed_while_its_row_is_scrolled_away_is_gone_at_once() {
    let bytes = compiled(r##"
state shown = true
ScrollView { List(spacing: 0) {
    for i in range(shown ? 50 : 49) key (shown ? i : i + 1) {
        if shown && i == 0 {
            HStack(spacing: 0) {
                Media("cat").frame(width: 20, height: 10)
            }.frame(width: 100, height: 20).background("#003399").sticky().transition("|fade/0.4")
        } else {
            Rect().fill("#33cc66").frame(width: 100, height: 20)
        }
    }
} }.frame(width: 100, height: 100)
"##);
    for (before, meanwhile, leaving) in [(10., 0., 1), (19., 0., 1), (20., 0., 0), (50., 0., 0), (10., 15., 1), (50., -50., 0)] {
        check_leaving_from_a_scrolled_list(&bytes, [before, meanwhile], leaving);
    }
}

#[test]
fn a_leaving_view_stays_for_one_frame_below_the_view_that_takes_its_place() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = compiled(r##"
state shown = true
ZStack {
    if shown { ZStack { Rect().fill("#cc6633").frame(width: 60, height: 40) }.matchedGeometry("mark").animation(duration: 0.4, curve: "linear").transition("fade/0.4|fade/0.4") }
    if !shown { ZStack { Rect().fill("#003399").frame(width: 30, height: 60) }.matchedGeometry("mark").animation(duration: 0.4, curve: "linear").transition("|fade/0.4") }
}.frame(width: 100, height: 100)
"##);
    let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.step(&[], &[], surface, &mut Room).unwrap();
    let mut left = Vec::new();
    for (now, events) in [(1., vec![Event::Set(SlotId(0), Input::Bool(false))]), (1.1, vec![])] {
        surface.now = now;
        let snap = page.step(&events, &[], surface, &mut Room).unwrap();
        left.push(snap.display.drawing().unwrap().exits.samples.iter().map(|sample| sample.before.is_some()).collect::<Vec<_>>());
    }
    assert_eq!(left, [vec![true], vec![]]);
}

#[test]
fn a_leaving_view_stays_below_what_follows_the_next_one_that_leaves() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let green = |more: &str| format!(r##"ZStack {{ Rect().fill("#33cc66").frame(width: 50, height: 50) }}{more}"##);
    for (meta, second, below) in [
        ("", format!("if shown == 1 {{ {} }}", green(".transition(\"fade/0.4|fade/0.4\")")), true),
        ("", format!("if shown == 1 {{ {} }}", green(".transition(\"|fade/0.4\")")), true),
        ("", format!("if shown < 2 {{ {} }}", green(".transition(\"|fade/0.4\")")), true),
        ("", format!("if shown < 2 {{ Group {{ {} }}.transition(\"|fade/0.4\") }}", green("")), true),
        ("", format!("if shown < 2 {{ {} }}", green(".transition(\"fade\").animation(duration: 0.4, curve: \"linear\")")), true),
        ("", format!("if shown == 1 {{ {} }}", green(".transition(\"fade/0.4|none\")")), false),
        ("", format!("if shown < 2 {{ {} }}", green("")), false),
        ("meta structuralAnimation = 0.4", format!("if shown < 2 {{ {} }}", green("")), true),
    ] {
        let bytes = compiled(&format!(r##"
{meta}
state shown = 0
ZStack {{
    if shown == 0 {{ ZStack {{ Rect().fill("#cc6633").frame(width: 60, height: 40) }}.transition("|fade/0.4") }}
    {second}
    if shown == 2 {{ Rect().fill("#003399").frame(width: 30, height: 60) }}
}}.frame(width: 100, height: 100)
"##));
        let mut surface = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.step(&[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        let snap = page.step(&[Event::Set(SlotId(0), Input::Int(1))], &[], surface, &mut Room).unwrap();
        let first = snap.display.drawing().unwrap().exits.samples[0].id;
        drop(snap);
        for (now, events) in [(1., vec![Event::Set(SlotId(0), Input::Int(2))]), (1.1, vec![])] {
            surface.now = now;
            let snap = page.step(&events, &[], surface, &mut Room).unwrap();
            let samples = &snap.display.drawing().unwrap().exits.samples;
            let sample = samples.iter().find(|sample| sample.id == first).unwrap();
            let is_clear = now == 1. && !meta.is_empty();
            assert_eq!(sample.before.is_some(), below && !is_clear, "{meta} {second} at {now}");
        }
    }
}

#[test]
fn voice_waves_go_on_while_their_element_leaves() {
    use loom_runtime::{
        display::{Outline, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state shown = true
ZStack {
    if shown {
        VoiceBlob(level: 0.5, max: 1, animated: true).color("#cc6633").frame(width: 60, height: 60).transition("fade/0.4|fade/0.4")
    }
}.frame(width: 100, height: 100)
"##;
    let bytes = compiled(source);
    let start = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
    let points = |scene: &loom_runtime::display::Scene, path: u32| match scene.outline(path).unwrap() {
        Outline::Drawn { points, .. } => points.to_vec(),
        Outline::Text(_) => panic!("a wave is drawn"),
    };
    let stays = |times: &[f64]| {
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
        let mut last = Vec::new();
        for &now in times {
            let snap = page.step(&[], &[], Surface { now, ..start }, &mut Room).unwrap();
            let scene = snap.display.drawing().unwrap();
            assert!(scene.waves_leaving.is_empty());
            let paths = scene.commands.iter().filter_map(|c| match c.step {
                Step::Path { path, .. } => Some(points(scene, path)),
                _ => None,
            });
            last = paths.collect();
        }
        last
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
    let _ = page.step(&[], &[], Surface { now: 1., ..start }, &mut Room).unwrap();
    let before = stays(&[1.]);
    assert_eq!(before.len(), 2);
    let mut times = vec![1.];
    for (now, leaves) in [(1.05, true), (1.2, false), (1.35, false)] {
        times.push(now);
        let events = [Event::Set(SlotId(0), Input::Bool(false))];
        let events = if leaves { &events[..] } else { &[] };
        let snap = page.step(events, &[], Surface { now, ..start }, &mut Room).unwrap();
        let scene = snap.display.drawing().unwrap();
        assert!(!scene.commands.iter().any(|c| matches!(c.step, Step::Path { .. })));
        assert_eq!(scene.waves_leaving.len(), 1);
        let shown: Vec<_> = scene.waves_leaving[0].paths.iter().map(|path| points(scene, path.unwrap())).collect();
        assert_ne!(shown, before);
        assert_eq!(shown, stays(&times));
    }
    for now in [1.6, 1.7] {
        let snap = page.step(&[], &[], Surface { now, ..start }, &mut Room).unwrap();
        assert!(snap.display.drawing().unwrap().waves_leaving.is_empty());
    }
}

#[test]
fn a_glass_wave_out_of_sight_asks_for_no_frames_and_a_new_one_starts_over() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let look = |body: &str| {
        let bytes = compiled(&format!("state on = true\n{body}"));
        let start = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
        [(0., true), (0.05, true), (0.1, true), (0.15, false), (0.2, false), (0.25, true)].map(|(now, on)| {
            let events = [Event::Set(SlotId(0), Input::Bool(on))];
            let snap = page.step(&events, &[], Surface { now, ..start }, &mut Room).unwrap();
            let Some(scene) = snap.display.drawing() else { return (None, false) };
            let shape = scene.commands.iter().find_map(|c| scene.wave(c.instance))
                .map(|wave| wave.crests.iter().map(|crest| format!("{:?}", crest.arcs)).collect::<Vec<_>>());
            (shape, scene.wake.is_some())
        })
    };
    let wave = "GlassWave(level: 0.5, seed: 5).frame(width: 80, height: 70)";
    let gone = look(&format!("ZStack {{ if on {{ {wave} }} }}.frame(width: 100, height: 100)"));
    assert_eq!(gone.each_ref().map(|(shape, wakes)| (shape.is_some(), *wakes)), [(true, true), (true, true), (true, true), (false, false), (false, false), (true, true)]);
    assert_ne!(gone[0].0, gone[2].0);
    assert_eq!(gone[5].0, gone[0].0);

    let clear = format!("ZStack {{ {wave}.opacity(on ? 1 : 0) }}.frame(width: 100, height: 100)");
    let below = format!("ScrollView {{ VStack(spacing: 0) {{ Rect().frame(width: 10, height: on ? 1 : 900) {wave} }} }}.frame(width: 100, height: 100)");
    for source in [clear, below] {
        let seen = look(&source);
        assert_eq!(seen.each_ref().map(|(_, wakes)| *wakes), [true, true, true, false, false, true], "{source}");
        assert_ne!(seen[5].0, seen[0].0, "a wave that was only out of sight goes on from its shape");
    }
    let empty = look("ZStack { GlassWave(level: 0.5, seed: 5).frame(width: 0, height: 70) }.frame(width: 100, height: 100)");
    assert!(empty.iter().all(|(_, wakes)| !wakes));
}

#[test]
fn a_glass_wave_asks_for_frames_only_while_it_moves_or_changes_color() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    const RED: [f64; 4] = [1., 0., 0., 1.];
    const BLUE: [f64; 4] = [0., 0., 1., 1.];
    let calm = Surface { reduces_motion: true, ..Surface::default() };
    let run = |arguments: &str, surface: Surface, times: &[f64]| {
        let source = format!(r##"
state on = true
ZStack {{ GlassWave(level: 0.5, seed: 5, {arguments}).color("#00f").frame(width: 80, height: 70) }}.frame(width: 100, height: 100)
"##);
        let bytes = compiled(&source);
        let start = Surface { viewport: Size { width: 100., height: 100. }, ..surface };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
        let mut seen = Vec::new();
        for (i, &now) in times.iter().enumerate() {
            let events = [Event::Set(SlotId(0), Input::Bool(false))];
            let events = if i == 1 { &events[..] } else { &[] };
            let snap = page.step(events, &[], Surface { now, ..start }, &mut Room).unwrap();
            let scene = snap.display.drawing().unwrap();
            let wave = scene.commands.iter().find_map(|c| scene.wave(c.instance));
            seen.push((wave.map(|wave| wave.colors), scene.wake.is_some()));
        }
        seen
    };
    let moves = |arguments: &str, surface: Surface| run(arguments, surface, &[0.])[0].1;
    assert!(moves("", Surface::default()));
    assert!(!moves("", calm));
    assert!(!moves("flat: true", Surface::default()));
    assert!(!moves("animated: false", Surface::default()));

    let colors = |list: &str| run(&format!("animated: false, {list}"), Surface::default(), &[0.])[0].0;
    assert_eq!(colors("colors: [\"#f00\", \"#00f\"]"), Some([RED, BLUE]));
    assert_eq!(colors("colors: [\"#f00\"]"), Some([RED; 2]));
    assert_eq!(colors("rest: 30"), Some([BLUE; 2]));

    let steps: Vec<_> = (0..10).map(|i| f64::from(i) * 0.05).collect();
    let disc = run("disc: 40, animated: on", Surface::default(), &steps);
    assert_eq!([disc[0].1, disc[1].1, disc[9].1], [true, true, false], "a resting disc needs no frames");

    let recolored = r##"animated: false, colors: [on ? "#f00" : "#00f"]"##;
    let fade = run(recolored, Surface::default(), &steps);
    assert_eq!(fade[1], (Some([RED; 2]), true));
    let half = fade[4].0.unwrap()[0];
    assert!((half[0] - 0.5).abs() < 1e-9 && fade[4].1, "{half:?}");
    assert_eq!(fade[8], (Some([BLUE; 2]), false));
    assert_eq!(run(recolored, calm, &steps)[1], (Some([BLUE; 2]), false), "a colour changes at once under Reduce Motion");
}

#[test]
fn a_wave_goes_on_only_with_its_own_exit_and_outside_of_layers() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let leaving = |wave: &str| {
        let source = format!(r##"
meta structuralAnimation = 0
state shown = true
ZStack {{
    if shown {{
        Rect().fill("#111111").frame(width: 40, height: 40).transition("fade/0.4|fade/0.4")
    }}
    if shown {{
        {wave}
    }}
}}.frame(width: 100, height: 100)
"##);
        let bytes = compiled(&source);
        let start = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
        let _ = page.step(&[], &[], Surface { now: 1., ..start }, &mut Room).unwrap();
        let events = [Event::Set(SlotId(0), Input::Bool(false))];
        let snap = page.step(&events, &[], Surface { now: 1.1, ..start }, &mut Room).unwrap();
        let scene = snap.display.drawing().unwrap();
        (scene.exits.samples.len(), scene.waves_leaving.len())
    };
    let blob = "VoiceBlob(level: 0.5, max: 1, animated: true).frame(width: 60, height: 60)";
    assert_eq!(leaving(blob), (1, 0));
    let inside = |changes: &str| leaving(&format!(r#"ZStack {{ {blob}{changes} }}.transition("fade/0.4|fade/0.4")"#));
    assert_eq!(inside(""), (2, 1));
    assert_eq!(inside(".opacity(0.8)"), (2, 0));
    let clipped = format!(r#"ZStack {{ ZStack {{ {blob} }}.cornerRadius(20).clip() }}.transition("fade/0.4|fade/0.4")"#);
    assert_eq!(leaving(&clipped), (2, 0));
}

#[test]
fn a_recorded_color_follows_the_fill_that_goes_on_changing() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
meta structuralAnimation = 0
state shown = true
state ink = "#cc6633"
ZStack {
    if shown {
        ZStack { Rect().fill(ink).frame(width: 40, height: 40).colorAnimation(duration: 0.4) }.transition("fade/0.4|fade/0.4")
    }
}.frame(width: 100, height: 100)
"##;
    let bytes = compiled(source);
    let start = Surface { viewport: Size { width: 100., height: 100. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
    let _ = page.step(&[], &[], Surface { now: 1., ..start }, &mut Room).unwrap();
    let blue = [Event::Set(SlotId(1), Input::Text("#3366cc"))];
    let _ = page.step(&blue, &[], Surface { now: 1.1, ..start }, &mut Room).unwrap();
    let snap = page.step(&[], &[], Surface { now: 1.2, ..start }, &mut Room).unwrap();
    let color = snap.display.drawing().unwrap().exits.sources[0].colors[0].1.clone();
    for now in [1.25, 1.4, 1.6] {
        let snap = page.step(&[], &[], Surface { now, ..start }, &mut Room).unwrap();
        let drawn = snap.display.drawing().unwrap().commands.iter().find_map(|c| match c.step {
            Step::Fill { color, .. } => Some(color),
            _ => None,
        });
        assert_eq!(packed(color.at(now, 1.), 1.), packed(drawn.unwrap(), 1.));
        assert_eq!(color.at(now, 0.5)[3], 0.5);
    }
}

#[test]
fn instanced_metal_view_renders_with_glyph_atlas() {
    use loom_render::scene_pictures::{AtlasCell, GlyphAtlas, ScenePictures, ShaderGlyphAtlas};
    use loom_runtime::page::{Page, Surface};
    use std::{collections::HashMap, sync::Arc};
    let source = r##"
ZStack {
    let atlas = ["glyphs": "A", "size": 14, "weight": "medium", "outline": true]
    let items = [["glyph": "A", "x": 16, "y": 16, "width": 16, "height": 16, "opacity": 1, "args": [16, 16, 1, 0]]]
    MetalView("glyphFill", [1], instances: items, textures: [atlas]).frame(width: 32, height: 32)
}.frame(width: 32, height: 32)

shader glyphFill """
LOOM_INSTANCE(glyphFill) {
    float alpha = float(inputs.sample0(instance.cellRect.xy + instance.uv * instance.cellRect.zw).a) * instance.opacity;
    return half4(half(alpha * u.args[0].x), 0, 0, half(alpha));
}
"""
"##;
    fn build_atlas(spec: &ShaderGlyphAtlas, _: f64) -> Option<GlyphAtlas> {
        let cell = AtlasCell {
            uv: [0.0, 0.0, 1.0, 1.0],
            size: [8.0, 8.0],
            offset: [0.0, 0.0],
        };
        let mut by_glyph = HashMap::new();
        for g in spec.glyphs.iter() {
            by_glyph.insert(g.clone(), cell.clone());
        }
        Some(GlyphAtlas {
            width: 2,
            height: 2,
            alpha: Arc::from([255_u8, 255, 255, 255]),
            by_glyph,
            ordered: vec![cell],
        })
    }
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 32., height: 32. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let mut pictures = ScenePictures::default();
    pictures.glyph_atlas = Some(build_atlas);
    pictures.prepare_frame(&snap, 1., true).unwrap();
    let image = pictures.images().first().expect("instanced shader image");
    let center = (image.height / 2 * image.width + image.width / 2) * 4;
    assert_eq!(&image.pixels[center..center + 4], &[255, 0, 0, 255]);
    assert_eq!(&image.pixels[0..4], &[0, 0, 0, 0]);
}

#[test]
fn a_shader_clock_speeds_up_when_a_value_inside_its_key_changes() {
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let played = |key: &str| {
        let source = r##"
state chat = 1
state shade = 0
MetalView("waves", shade, animated: true, clock: ["speed": 0.5, "boost": 1, "boostDuration": 1, "boostCurve": "linear", "key": KEY])
    .frame(width: 10, height: 10)
"##;
        let bytes = compiled(&source.replace("KEY", key));
        let start = Surface { viewport: Size { width: 10., height: 10. }, now: 10., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], start, &mut Room).unwrap();
        let mut seconds = Vec::new();
        for step in 1..=12 {
            let events: &[Event<'_>] = match step {
                3 => &[Event::Set(SlotId(1), Input::Int(1))],
                6 => &[Event::Set(SlotId(0), Input::Int(2))],
                _ => &[],
            };
            let shot = page.step(events, &[], Surface { now: 10. + f64::from(step) * 0.1, ..start }, &mut Room).unwrap();
            seconds.push(shot.display.drawing().unwrap().shaders[0].seconds);
        }
        seconds
    };
    let number = played("chat");
    assert!((number[4] - 0.25).abs() < 1e-5, "{number:?}");
    assert!((number[7] - 0.49).abs() < 1e-5, "{number:?}");
    for key in ["[\"chat\", chat]", "[\"id\": chat, \"kind\": \"chat\"]", "[[\"id\": [0, chat]]]"] {
        assert_eq!(played(key), number, "{key}");
    }
}

#[test]
fn a_place_shader_puts_the_instances_of_a_fill_where_it_says() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let source = r##"
MetalView("spark", [0.5, 0.25, 0, 1], instances: 3, place: "sparkPlace").frame(width: 24, height: 8)

shader spark """
LOOM_INSTANCE(spark) {
    return half4(half3(u.args[0].rgb), 1) * half(instance.opacity * instance.args.x);
}
"""
shader sparkPlace """
LOOM_PLACE(sparkPlace) {
    return float4x4(float4(4 + instance.index * 8, 4, 4, 0), float4(1), float4(0), float4(1 - instance.index * 0.25, 0, 0, 0));
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 24., height: 8. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let shot = page.snapshot().unwrap();
    assert!(shot.display.drawing().unwrap().missing.is_empty());
    for scale in [1., 2.] {
        let mut pictures = ScenePictures::default();
        pictures.prepare_frame(&shot, scale, true).unwrap();
        let image = pictures.images().first().expect("a picture of the placed instances");
        let (width, height) = (24 * scale as usize, 8 * scale as usize);
        assert_eq!((image.width, image.height), (width, height));
        for (at, pixel) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
            let [x, y] = [at % width, at / width].map(|side| side / scale as usize);
            let expected = match x {
                2..6 if (2..6).contains(&y) => [128, 64, 0, 255],
                10..14 if (2..6).contains(&y) => [96, 48, 0, 191],
                18..22 if (2..6).contains(&y) => [64, 32, 0, 128],
                _ => [0; 4],
            };
            assert_eq!(*pixel, expected, "({x}, {y}) at {scale}x");
        }
    }
}

#[test]
fn the_passes_after_instances_read_what_they_left_even_without_an_alpha() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let row = |passes: &str| {
        let source = r##"
MetalView("mark", instances: [["x": 3, "y": 1, "width": 2, "height": 2, "opacity": 0.6]], passes: PASSES)
    .frame(width: 8, height: 2)

shader mark """
LOOM_INSTANCE(mark) { return half4(half(instance.opacity), 0, 0, 0); }
"""
shader aside """
LOOM_LAYER_EFFECT(aside) { return half4(0, layer.sample(position - float2(u.args[0].x, 0)).r, 0, 0); }
"""
shader swap """
LOOM_COLOR_EFFECT(swap) { return half4(color.g, color.r, 0, 0); }
"""
shader mirror """
LOOM_DISTORTION_EFFECT(mirror) { return float2(u.size.x - position.x, position.y); }
"""
shader cover """
LOOM_LAYER_EFFECT(cover) { return half4(0, 0, 0, layer.sample(position).g); }
"""
"##;
        let bytes = compiled(&source.replace("PASSES", passes));
        let surface = Surface { viewport: Size { width: 8., height: 2. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
        let image = pictures.images().first().unwrap();
        assert_eq!((image.width, image.height), (8, 2));
        assert_eq!(image.pixels[..32], image.pixels[32..]);
        assert!(image.pixels[..32].chunks(4).all(|pixel| pixel[..3] == [0; 3]));
        <[u8; 8]>::try_from(image.pixels[..32].chunks(4).map(|pixel| pixel[3]).collect::<Vec<_>>()).unwrap()
    };
    let cover = r#"["shader": "cover"]"#;
    let aside = |by: f64| format!(r#"["shader": "aside", "args": [{by}]]"#);
    assert_eq!(row(&format!("[{}, {cover}]", aside(0.))), [0, 0, 153, 153, 0, 0, 0, 0]);
    assert_eq!(row(&format!("[{}, {cover}]", aside(3.))), [0, 0, 0, 0, 0, 153, 153, 0]);
    assert_eq!(row(&format!("[{}, {cover}]", aside(4.5))), [0, 0, 0, 0, 0, 0, 77, 153]);
    assert_eq!(row(&format!(r#"[["shader": "swap"], {cover}]"#)), [0, 0, 153, 153, 0, 0, 0, 0]);
    assert_eq!(row(&format!(r#"[["shader": "swap"], ["shader": "mirror"], {cover}]"#)), [0, 0, 0, 0, 153, 153, 0, 0]);
    assert_eq!(row("[]"), [0; 8]);
}

#[test]
fn a_colour_and_a_layer_effect_after_a_fill_read_the_one_before_in_order() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let ends = |passes: &str| {
        let source = r##"
MetalView("halves", passes: PASSES).frame(width: 40, height: 20)

shader halves """
LOOM_FILL(halves) { return position.x < u.size.x * 0.5 ? half4(1, 0, 0, 1) : half4(0, 0, 1, 1); }
"""
shader swap """
LOOM_COLOR_EFFECT(swap) { return half4(color.b, color.g, color.r, color.a) * half(loom_arg(u, 0, 1.0)); }
"""
shader mirror """
LOOM_LAYER_EFFECT(mirror) { return layer.sample(float2(u.size.x - position.x, position.y)); }
"""
"##;
        let bytes = compiled(&source.replace("PASSES", passes));
        let surface = Surface { viewport: Size { width: 40., height: 20. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
        let image = pictures.images().first().unwrap();
        [5, 35].map(|x| <[u8; 4]>::try_from(&image.pixels[(5 * 40 + x) * 4..][..4]).unwrap())
    };
    assert_eq!(ends(r#"[["shader": "swap"]]"#), [[0, 0, 255, 255], [255, 0, 0, 255]]);
    assert_eq!(ends(r#"[["shader": "swap", "args": [0.6]], ["shader": "mirror"]]"#), [[153, 0, 0, 153], [0, 0, 153, 153]]);
}

#[test]
fn passes_after_instances_keep_the_resolution_that_the_rounds_of_their_loops_allow() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state radius = 1
state seconds = 0
ZStack {
    MetalView("mark", instances: [["x": 48, "y": 32, "width": 64, "height": 32]], passes: [["shader": "soft", "args": [radius]]])
        .frame(width: 96, height: 64)
    Text("\(seconds)")
}

shader mark """
LOOM_INSTANCE(mark) { return half4(0, 0, 0, 1); }
"""
shader soft """
LOOM_LAYER_EFFECT(soft) {
    int radius = int(u.args[0].x);
    float alpha = 0;
    for (int x = -radius; x <= radius; x++) { alpha += float(layer.sample(position + float2(x, 0) / u.scale).a); }
    return half4(0, 0, 0, half(alpha / float(2 * radius + 1)));
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 96., height: 64. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let mut shown = |events: &[Event<'_>]| {
        let snap = page.step(events, &[], surface, &mut Room).unwrap();
        pictures.prepare_frame(&snap, 2., true).unwrap();
        let image = pictures.images().first().unwrap();
        ([image.width, image.height], image.pixels.clone())
    };
    let (sides, first) = shown(&[]);
    assert_eq!(sides, [192, 128]);
    let edge = 64 * 192 + 32;
    let alphas: Vec<_> = (edge - 2..edge + 2).map(|at| first[at * 4 + 3]).collect();
    assert_eq!(alphas, [0, 85, 170, 255]);
    let (_, same) = shown(&[Event::Set(SlotId(1), Input::Int(1))]);
    assert!(std::sync::Arc::ptr_eq(&same, &first));
    let sides = [200, 201, 1, 2].map(|radius| shown(&[Event::Set(SlotId(0), Input::Int(radius))]).0);
    assert_eq!(sides, [[192, 128], [163, 109], [161, 108], [192, 128]]);
}

#[test]
fn a_shader_reads_the_picture_of_the_element_it_names() {
    use loom_render::scene_pictures::{FillPicture, ScenePictures, ShownTexture};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
ZStack {
    Rect().fill("#ffffff").frame(width: 2, height: 1).id("art:1").opacity(0)
    MetalView("copied", textures: [["element": "art:1", "wrap": "clamp", "filter": "trilinear"]])
        .frame(width: 8, height: 8)
}.frame(width: 8, height: 8)

shader copied """
LOOM_FILL(copied) {
    return half4(inputs.sample0(position / u.targetSize));
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 8., height: 8. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let picture = FillPicture::new(2, 1, &[red, blue].concat(), false).unwrap();
    let mut asked = Vec::new();
    let mut pictures = ScenePictures::default();
    pictures
        .prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| None, |texture| {
            asked.push((texture.consumer, texture.id.to_string(), texture.is_reduced));
            Ok(Some(ShownTexture { picture: Some(picture.clone()), ..Default::default() }))
        })
        .unwrap();
    let tree = &snap.layout.layout.tree;
    let consumer = tree.nodes.iter().position(|node| node.frame.width == 8. && node.kids.count == 0).unwrap();
    assert_eq!(asked, [(consumer as u32, "art:1".to_string(), true)]);
    let image = pictures.images().first().unwrap();
    assert_eq!((image.width, image.height), (8, 8));
    let row = &image.pixels[4 * 8 * 4..5 * 8 * 4];
    assert_eq!((&row[4..8], &row[24..28]), (&red[..], &blue[..]));
}

#[test]
fn a_shader_over_an_element_is_quick_while_it_moves_and_is_drawn_sharp_once_when_it_rests() {
    use loom_render::scene_pictures::{FillPicture, ScenePictures, ShownTexture};
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state turn = 0
component Turned() {
    MetalView("turned", [turn], textures: [["element": "art"]]).frame(width: 400, height: 400)
}
ZStack {
    Rect().fill("#ffffff").frame(width: 2, height: 1).id("art").opacity(0)
    if turn == 2 { ZStack { Turned() } } else { Turned() }
}.frame(width: 400, height: 400)

shader turned """
LOOM_FILL(turned) {
    float2 uv = position / u.targetSize;
    float wave = 0;
    for (int i = 0; i < 24; i++) { wave += sin(uv.x * i + u.args[0].x); }
    return half4(inputs.sample0(uv + wave * 0.001));
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 400., height: 400. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let art = FillPicture::new(2, 1, &[255; 8], false).unwrap();
    let mut pictures = ScenePictures::default();
    let mut shown = |turn: i64| {
        let events: &[_] = &[Event::Set(SlotId(0), Input::Int(turn))];
        let snap = page.step(events, &[], surface, &mut Room).unwrap();
        pictures
            .prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| None, |_| {
                Ok(Some(ShownTexture { picture: Some(art.clone()), ..Default::default() }))
            })
            .unwrap();
        let image = pictures.images().first().unwrap();
        (image.width, image.pixels.clone(), pictures.refining())
    };
    let first = shown(0);
    let moving = [1, 2, 3].map(&mut shown);
    let sharp = shown(3);
    let resting = shown(3);
    assert!(moving.iter().all(|frame| frame.0 < first.0 && frame.2), "{:?} {}", moving.map(|frame| frame.0), first.0);
    assert_eq!((sharp.0, first.2, sharp.2), (first.0, false, false));
    assert!(std::sync::Arc::ptr_eq(&sharp.1, &resting.1));
}

#[test]
fn a_shader_reads_the_picture_of_the_app_that_it_names() {
    use loom_render::scene_pictures::{FillPicture, ScenePictures, ShownTexture};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
MetalView("copied", textures: [["asset": "giftSymbol:7"], ["asset": "nowhere", "filter": "trilinear"]])
    .frame(width: 8, height: 4)

shader copied """
LOOM_FILL(copied) {
    float2 uv = position / u.targetSize;
    return half4(inputs.sample0(uv) + inputs.sample1(uv));
}
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 8., height: 4. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let picture = FillPicture::new(2, 1, &[red, blue].concat(), false).unwrap();
    let mut asked = Vec::new();
    let mut pictures = ScenePictures::default();
    pictures
        .prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| None, |texture| {
            asked.push((texture.id.to_string(), texture.asset, texture.is_reduced));
            let is_known = texture.id == "giftSymbol:7";
            Ok(Some(ShownTexture { picture: is_known.then(|| picture.clone()), is_awaited: !is_known, ..Default::default() }))
        })
        .unwrap();
    assert!(pictures.awaits());
    let size = Some([8., 4.]);
    assert_eq!(asked, [("giftSymbol:7".to_string(), size, false), ("nowhere".to_string(), size, true)]);
    let image = pictures.images().first().unwrap();
    assert_eq!((image.width, image.height), (8, 4));
    let row = &image.pixels[2 * 8 * 4..3 * 8 * 4];
    assert_eq!((&row[4..8], &row[24..28]), (&red[..], &blue[..]));
    let mut again = |is_there: bool| {
        pictures
            .prepare_with_sprites(&snap, 1., true, |_, _| Ok(None), |_| None, |_| {
                Ok(Some(ShownTexture { picture: Some(picture.clone()), is_awaited: !is_there, ..Default::default() }))
            })
            .unwrap()
    };
    assert_eq!([again(false), again(true), again(true)], [true, true, false]);
    assert!(!pictures.awaits());
}

#[test]
fn a_texture_shows_the_element_with_its_name_but_never_a_hidden_or_protected_one() {
    use loom_runtime::page::{Page, Surface};
    let source = r##"
VStack(spacing: 0) {
    ZStack { Rect().fill("#ff0000").frame(width: 10, height: 5).id("art") }.opacity(0)
    ZStack { Rect().frame(width: 10, height: 5).id("in hidden") }.hidden(true)
    ZStack { Rect().frame(width: 10, height: 5).id("in protected") }.preventsCapture()
    ZStack { Rect().frame(width: 10, height: 5).preventsCapture() }.id("with protected")
    ZStack { MetalView("copied").frame(width: 8, height: 8).id("consumer") }.id("around")
}.frame(width: 40, height: 60)

shader copied """
LOOM_FILL(copied) { return half4(1); }
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 40., height: 60. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let nodes = &snap.layout.layout.tree.nodes;
    let consumer = nodes.iter().position(|node| node.frame.width == 8. && node.kids.count == 0).unwrap() as u32;
    let source = |id| snap.layout.texture_source(consumer, id);
    let art = source("art").unwrap();
    assert_eq!((nodes[art as usize].frame.width, nodes[art as usize].frame.height), (10., 5.));
    for id in ["in hidden", "in protected", "with protected", "consumer", "around", "nowhere"] {
        assert_eq!(source(id), None, "{id}");
    }
}

#[test]
fn an_element_is_drawn_alone_for_a_texture_without_its_own_place_and_opacity() {
    use loom_render::drawing::{Effect, Step};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").frame(width: 4, height: 5).opacity(0.25)
    }.frame(width: 10, height: 5).id("art").opacity(0.5).blur(3).rotation(30).offset(x: 7, y: 9)
    MetalView("copied").frame(width: 8, height: 8)
}.frame(width: 40, height: 60)

shader copied """
LOOM_FILL(copied) { return half4(1); }
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 40., height: 60. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let nodes = &snap.layout.layout.tree.nodes;
    let consumer = nodes.iter().position(|node| node.frame.width == 8. && node.kids.count == 0).unwrap() as u32;
    let art = snap.layout.texture_source(consumer, "art").unwrap();
    let mut display = Display::default();
    let size = display.show_texture(snap.layout, art, Grid::default()).unwrap();
    assert_eq!((size.width, size.height), (10., 5.));
    let steps: Vec<_> = display.drawing().unwrap().commands.iter().map(|command| command.step).collect();
    let effects: Vec<_> = steps
        .iter()
        .filter_map(|step| if let Step::Group { effect, .. } = step { Some(*effect) } else { None })
        .collect();
    assert!(matches!(effects[..], [Effect::Opacity(0.25)]), "{effects:?}");
    let fills: Vec<_> = steps
        .iter()
        .filter_map(|step| if let Step::Fill { shell, .. } = step { Some(shell.frame) } else { None })
        .collect();
    assert_eq!(fills, [Frame { x: 0., y: 0., width: 4., height: 5. }]);
}

#[test]
fn a_cube_drawn_alone_keeps_its_turned_sides_and_a_side_drawn_alone_lies_flat() {
    use loom_render::drawing::{Effect, Step};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
ZStack(alignment: .topLeading) {
    ZStack {
        Rect().fill("#ff0000").frame(width: 20, height: 10).id("front")
        Rect().fill("#0000ff").frame(width: 20, height: 10).id("next")
    }.cube(["progress": 0.5, "direction": "right"]).id("cube").opacity(0.5).rotation(30)
    MetalView("copied").frame(width: 8, height: 8)
}.frame(width: 40, height: 60)

shader copied """
LOOM_FILL(copied) { return half4(1); }
"""
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 40., height: 60. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let nodes = &snap.layout.layout.tree.nodes;
    let consumer = nodes.iter().position(|node| node.frame.width == 8. && node.kids.count == 0).unwrap() as u32;
    for (id, turned, filled) in [("cube", 2, 2), ("front", 0, 1), ("next", 0, 1)] {
        let element = snap.layout.texture_source(consumer, id).unwrap();
        let mut display = Display::default();
        display.show_texture(snap.layout, element, Grid::default()).unwrap();
        let steps = &display.drawing().unwrap().commands;
        let count = |matches: fn(&Step) -> bool| steps.iter().filter(|command| matches(&command.step)).count();
        let projected = count(|step| matches!(step, Step::Group { effect: Effect::Project { .. }, .. }));
        assert_eq!((projected, count(|step| matches!(step, Step::Fill { .. }))), (turned, filled), "{id}");
        assert_eq!(count(|step| matches!(step, Step::Group { effect: Effect::Opacity(_), .. })), turned, "{id}");
    }
}

#[test]
fn step_slider_draws_markers_and_off_tint() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
StepSlider(value: 1, steps: ["Off", "On", "Max"], markers: [11, 15]).offTint("#123456").frame(width: 240, height: 70)
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 240., height: 70. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let mut items = Vec::new();
    StepFills::prepare(&mut items, &snap, |text, size, _| {
        Ok(Label {
            block: if text == "A" { size as u32 } else { 1 },
            width: f64::from(size),
            height: 14.,
            ascent: 11.,
        })
    })
    .unwrap();
    assert_eq!(items.len(), 1);
    let list = items[0].1.list();
    assert_eq!(list.text.len(), 5);
    assert_eq!(list.text[0].block, 11);
    assert_eq!(list.text[0].x, 0.);
    assert_eq!(list.text[1].block, 15);
    assert_eq!(list.text[1].x, 225.);
    assert!(list.text[2].x >= 23.);
    assert_eq!(list.quads[1].color, 0x123456ff);
    assert_ne!(list.text[2].tint, Some(0x123456ff));
}

#[test]
fn the_edited_field_of_a_time_picker_is_filled() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{
        controls::{actions::Tap, batch::{Input, TimedInput}},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input as Value},
    };
    let source = r##"
state off = false
VStack(spacing: 0) {
    TimePicker(time: ["hours": 9, "minutes": 30, "seconds": 5]).disabled(off).frame(width: 140, height: 30)
    TimePicker(time: ["hours": 1, "minutes": 2]).frame(width: 140, height: 30)
    TimePicker(time: ["hours": 1, "minutes": 2]).disabled(true).frame(width: 140, height: 30)
    TimePicker(time: ["hours": 1, "minutes": 2]).busy(true).frame(width: 140, height: 30)
}
"##;
    let bytes = compiled(source);
    for right_to_left in [false, true] {
        let surface = Surface { viewport: Size { width: 140., height: 120. }, right_to_left, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let shown = |page: &Page| {
            let mut items = Vec::new();
            let line = |_: &str, _, _| Ok(Label { block: 1, width: 16., height: 14., ascent: 11. });
            StepFills::prepare(&mut items, &page.snapshot().unwrap(), line).unwrap();
            items.iter().map(|(_, fills)| {
                let list = fills.list();
                let inks: Vec<_> = list.text.iter().map(|text| text.tint.unwrap()).collect();
                let quads: Vec<_> = list.quads.iter().map(|quad| (quad.shape.frame, quad.shape.radii[0], quad.color)).collect();
                (quads, inks)
            }).collect::<Vec<_>>()
        };
        let still = shown(&page);
        assert!(still.iter().all(|(quads, _)| quads.is_empty()));
        let pickers = page.snapshot().unwrap().display.drawing().unwrap().commands.iter().map(|c| c.instance).collect::<Vec<_>>();
        let theme = |page: &Page, name| loom_render::runtime::packed(page.snapshot().unwrap().layout.theme.token(name), 1.);
        let (accent, selected) = (theme(&page, "accent"), theme(&page, "accentText"));
        let mut send = |event| {
            let inputs = [TimedInput { time: 0., event }];
            let (before, frame) = (shown(&page), page.snapshot().unwrap().revision);
            page.step_inputs(&[], &inputs, surface, &mut Room, |_, _, _| Tap::default()).unwrap();
            let after = shown(&page);
            assert_eq!(page.snapshot().unwrap().revision != frame, after != before);
            after
        };
        let filled = |shown: &[(Vec<(Frame, f32, u32)>, Vec<u32>)], picker: usize, field: usize| {
            let (quads, inks) = &shown[picker];
            let [(frame, radius, color)] = quads[..] else { panic!("{quads:?}") };
            assert_eq!((frame.width, frame.height, radius, color), (22., 18., 4., accent));
            for (index, &ink) in inks.iter().enumerate() {
                assert_eq!(ink, if index == field { selected } else { still[picker].1[index] });
            }
            assert!((0..4).all(|other| other == picker || shown[other] == still[other]));
            frame.x
        };
        let hours = filled(&send(Input::Focus(Some(pickers[0]))), 0, 0);
        let minutes = filled(&send(Input::Key("right")), 0, 1);
        let seconds = filled(&send(Input::Key("right")), 0, 2);
        assert!(hours < minutes && minutes < seconds);
        assert_eq!(filled(&send(Input::Key("right")), 0, 0), hours);
        assert_eq!(filled(&send(Input::Key("left")), 0, 2), seconds);
        filled(&send(Input::Focus(Some(pickers[1]))), 1, 0);
        filled(&send(Input::Key("left")), 1, 1);
        filled(&send(Input::Focus(Some(pickers[3]))), 3, 0);
        filled(&send(Input::Key("right")), 3, 0);
        assert_eq!(send(Input::Focus(None)), still);
        assert_eq!(send(Input::Focus(Some(pickers[2]))), still);
        assert_eq!(send(Input::Key("right")), still);
        filled(&send(Input::Focus(Some(pickers[0]))), 0, 0);
        page.step(&[Event::Set(SlotId(0), Value::Bool(true))], &[], surface, &mut Room).unwrap();
        assert!(shown(&page).iter().all(|(quads, _)| quads.is_empty()));
        page.step(&[Event::Set(SlotId(0), Value::Bool(false))], &[], surface, &mut Room).unwrap();
        assert_eq!(shown(&page), still);
        let inputs = [TimedInput { time: 0., event: Input::Key("right") }];
        page.step_inputs(&[], &inputs, surface, &mut Room, |_, _, _| Tap::default()).unwrap();
        assert_eq!(shown(&page), still);
    }
}

#[test]
fn a_disabled_field_loses_the_focus_and_a_disabled_button_keeps_it() {
    use loom_runtime::{
        controls::{actions::Tap, batch::{Input, TimedInput}, field::TextEdit, field_display::FieldUpdate},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input as Value},
    };
    for (control, is_field) in [
        ("TextField(\"Name\", text: $words)", true),
        ("SearchField(\"Search\", text: $words)", true),
        ("TokenField(\"Find\", text: $words, tokens: [])", true),
        ("Button(\"Go\") { }", false),
    ] {
        let source = format!("state off = false\nstate words = \"ab\"\n{control}.disabled(off).frame(width: 140, height: 30)\n");
        let bytes = compiled(&source);
        let surface = Surface { viewport: Size { width: 140., height: 30. }, accessibility: true, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let focused = |page: &Page| page.snapshot().unwrap().access.iter().find(|node| node.focused).map(|node| node.instance);
        let send = |page: &mut Page, event| {
            page.step_inputs(&[], &[TimedInput { time: 0., event }], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
        };
        let mut edit = TextEdit::new("ab", 0, false);
        edit.select(0, 2);
        edit.mark("cd", Some(0..1));
        send(&mut page, Input::Traverse { forward: true });
        let instance = focused(&page).unwrap();
        let identity = page.snapshot().unwrap().session.instances()[instance as usize].identity;
        let typed = |page: &mut Page| {
            send(page, Input::Field(FieldUpdate { identity, edit: &edit, key_window: true }));
            let layout = page.snapshot().unwrap().layout;
            layout.active_field(instance).is_some_and(|field| field.edit.marked().is_some())
        };
        assert_eq!(typed(&mut page), is_field, "{control}");
        for off in [true, false] {
            page.step(&[Event::Set(SlotId(0), Value::Bool(off))], &[], surface, &mut Room).unwrap();
            assert_eq!(focused(&page), (!is_field).then_some(instance), "{control}, disabled: {off}");
            assert!(!typed(&mut page), "{control}, disabled: {off}");
        }
    }
}

#[test]
fn only_a_symbol_with_its_own_style_names_a_fallback() {
    use loom_runtime::{model::Value, page::{Page, Surface}};
    for (style, fallback) in [
        (".symbol(size: 24, fallback: \"sparkles\")", Some("sparkles")),
        (".symbol(size: 24)", Some("")),
        ("", None),
    ] {
        let bytes = compiled(&format!("Image(\"nosuch.symbol\"){style}.frame(width: 40, height: 40)\n"));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface::default(), &mut Room).unwrap();
        let session = page.snapshot().unwrap().session;
        let symbol = session.properties().iter().find(|p| p.key == 270).map_or(Value::Null, |p| p.value);
        assert_eq!(loom_render::page_font::symbol_fallback(session.values(), symbol), fallback);
    }
}

#[test]
fn a_symbol_keeps_its_size_inside_its_limits_and_drops_empty_names() {
    use loom_render::page_font::{symbol, symbol_fallback};
    use loom_runtime::{model::Value, page::{Page, Surface}};
    let source = |size: &str, weight: &str, fallback: &str| {
        format!("state look = [\"size\": {size}, \"weight\": \"{weight}\", \"fallback\": \"{fallback}\"]\nText(look.fallback)")
    };
    for (source, style, fallback) in [
        ("state look = \"invalid\"\nText(look)".to_owned(), None, None),
        (source("5000.0", "", "arrow.right"), Some((1024., None)), Some("arrow.right")),
        (source("-12.0", "semibold", ""), Some((0., Some(600.))), Some("")),
        (source("16.0", "", "fallback.icon"), Some((16., None)), Some("fallback.icon")),
        ("state look = [\"size\": 16.0]\nText(str(look.size))".to_owned(), Some((16., None)), Some("")),
        ("state look = [\"weight\": \"bold\"]\nText(look.weight)".to_owned(), Some((0., Some(700.))), Some("")),
    ] {
        let bytes = compiled(&source);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface::default(), &mut Room).unwrap();
        let session = page.snapshot().unwrap().session;
        let look: Value = session.state()[0];
        assert_eq!(symbol(session.values(), look), style, "{source}");
        assert_eq!(symbol_fallback(session.values(), look), fallback, "{source}");
    }
}

mod step_slider {
    use super::{Frame, Room, Size, Trust, compiled, packed};
    use loom_render::{
        geometry::Affine,
        page_images::{ImageAsset, PageImages},
        step_fills::{Label, StepFills},
    };
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };

    fn draw(page: &Page<'_>) -> StepFills {
        let snapshot = page.snapshot().unwrap();
        let mut images = PageImages::default();
        images.prepare(&snapshot, Affine::IDENTITY, |request| {
            assert!(request.optional);
            let (handle, width, height) = match request.name.as_ref() {
                "sun" => (1, 16., 16.),
                "moon" => (2, 12., 12.),
                "star" => (3, 12., 10.),
                "missing" => return Ok(None),
                name => panic!("{name}"),
            };
            Ok(Some(ImageAsset { handle, size: Size { width, height }, tint: None, time: 0., grows: 1., viewport: None }))
        }).unwrap();
        let mut items = Vec::new();
        StepFills::prepare_pictured(&mut items, &snapshot, &images, |_, text, size, _| {
            let width = match text {
                "A" => f64::from(size),
                "Caption" => 81.,
                "5GB" => 28.,
                "16GB" | "32GB" => 34.,
                "No Limit" => 100.,
                _ => 30.,
            };
            Ok(Label { block: text.as_bytes()[0] as u32, width, height: 14., ascent: 11. })
        }).unwrap();
        assert_eq!(items.len(), 1);
        items.pop().unwrap().1
    }

    fn slider(steps: &str, width: f64, height: f64, extra: &str) -> StepFills {
        let bytes = compiled(&format!("StepSlider(value: 1, steps: {steps}).padding(h: 14, v: 12).fillWidth(){extra}"));
        let surface = Surface { viewport: Size { width, height }, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snapshot = page.snapshot().unwrap();
        let frame = snapshot.display.drawing().unwrap().commands.iter().find_map(|command| {
            if let Step::Control { frame, .. } = command.step { Some(frame) } else { None }
        }).unwrap();
        assert_eq!(frame, Frame { x: 0., y: 0., width, height });
        let drawing = draw(&page);
        let list = drawing.list();
        let color = |key| packed(snapshot.layout.theme.token(key), 1.);
        if extra.is_empty() {
            assert_eq!(list.quads[0].color, color("accent"));
            assert_eq!(list.quads[1].color, color("secondary"));
        }
        assert_eq!(list.quads[2].color, color("card"));
        assert_eq!(list.quads.last().unwrap().border_color, color("separator"));
        drawing
    }

    #[test]
    fn track_dots_and_thumb_share_the_step_centers_and_colors() {
        let choices = r#"["1h", "1d", "1w", "Never"]"#;
        for tint in ["", r##".tint("#112233").offTint("#445566")"##] {
            let drawing = slider(choices, 400., 70., tint);
            let list = drawing.list();
            let q = list.quads;
            assert_eq!(q.len(), 11);
            let (accent, gray) = (q[0].color, q[1].color);
            assert_ne!(accent, gray);
            if !tint.is_empty() {
                assert_eq!((accent, gray), (0x112233ff, 0x445566ff));
            } else {
                assert!(list.text.iter().all(|title| title.tint == Some(gray)));
            }
            assert_eq!(q[0].shape.frame, Frame { x: 30., y: 46., width: 113., height: 2. });
            assert_eq!(q[1].shape.frame, Frame { x: 143., y: 46., width: 226., height: 2. });
            for (i, color) in [accent, accent, gray, gray].into_iter().enumerate() {
                let x = 30. + 113. * i as f64;
                assert_eq!(q[2 + i].shape.frame, Frame { x: x - 5., y: 42., width: 10., height: 10. });
                assert_eq!(q[6 + i].shape.frame, Frame { x: x - 2., y: 45., width: 4., height: 4. });
                assert_eq!(q[6 + i].color, color);
            }
            assert_eq!(q[10].shape.frame, Frame { x: 127., y: 37., width: 32., height: 20. });
            assert_eq!(list.text.len(), 4);
            assert!(list.text[0].x >= 14. && list.text[3].x + 30. <= 386.);
            assert_eq!(list.text[0].baseline + 3., 27.);
        }
        let drawing = slider(r#"[["label":"11"], ["label":"12"], ["label":"13"]], markers: [11, 15]"#, 400., 40., "");
        let list = drawing.list();
        assert_eq!(list.text.len(), 2);
        assert_eq!((list.text[0].x, list.text[1].x), (14., 371.));
        assert_eq!(list.quads[0].shape.frame.y, 19.);
        assert!(list.quads[0].shape.frame.x - 16. >= 14. + 11. + 12.);
        let gray = list.quads[1].shape.frame;
        assert!(gray.x + gray.width + 16. <= 371. - 12.);
        assert_eq!(list.quads.last().unwrap().shape.frame.y + 10., 20.);
    }

    #[test]
    fn right_to_left_keeps_titles_readable_and_reverses_asymmetric_padding() {
        let bytes = compiled(r#"StepSlider(value: 1, steps: ["One", "Two", "Three", "Four"])
            .padding(leading: 60, top: 12, bottom: 12, trailing: 20).fillWidth()"#);
        let surface = Surface { viewport: Size { width: 400., height: 70. }, right_to_left: true, ..Default::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let drawing = draw(&page);
        let list = drawing.list();
        assert_eq!(list.text.len(), 4);
        assert!(list.text.iter().all(|t| t.scale == 1.));
        assert!(list.text.windows(2).all(|pair| pair[0].x > pair[1].x));
        let (accent, gray) = (list.quads[0].shape.frame, list.quads[1].shape.frame);
        assert_eq!(gray.x, 36.);
        assert_eq!(400. - accent.x - accent.width, 76.);
    }

    #[test]
    fn title_picture_color_and_scale_edits_invalidate_the_cached_slider() {
        let bytes = compiled(r##"
state items = ["One", "Two"]
state ink = "#112233"
StepSlider(value: 0, steps: items).fillWidth().tint(ink)
"##);
        let mut surface = Surface { viewport: Size { width: 400., height: 70. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut cache = PageImages::default();
        let mut refresh = |page: &Page<'_>| {
            let frame = page.snapshot().unwrap();
            assert!(cache.prepare(&frame, Affine::IDENTITY, |_| Ok(None)).unwrap());
            assert!(!cache.prepare(&frame, Affine::IDENTITY, |_| panic!()).unwrap());
        };
        refresh(&page);
        let icon = Input::Record(&[("title", Input::Text("One")), ("image", Input::Text("sun"))]);
        let plain = [Input::Text("One"), Input::Text("Three")];
        let pictured = [icon, Input::Text("Three")];
        let edits = [
            Event::Set(SlotId(0), Input::List(&plain)),
            Event::Set(SlotId(0), Input::List(&pictured)),
            Event::Set(SlotId(1), Input::Text("#445566")),
        ];
        for edit in edits {
            page.step(&[edit], &[], surface, &mut Room).unwrap();
            refresh(&page);
        }
        surface.grid.backing = 2.;
        page.step(&[], &[], surface, &mut Room).unwrap();
        refresh(&page);
        let drawing = draw(&page);
        assert_eq!(drawing.list().pictures[0].handle, 1);
        assert_eq!(drawing.list().quads[0].color, 0x445566ff);
    }

    #[test]
    fn returning_titles_replace_an_empty_draw_list() {
        let bytes = compiled("state items = [\"1h\", \"1d\"]\nStepSlider(value: 0, steps: items).fillWidth()");
        let surface = Surface { viewport: Size { width: 400., height: 70. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        assert_eq!(draw(&page).list().text.len(), 2);
        for items in [&[][..], &[Input::Text("1h"), Input::Text("1d")][..]] {
            let event = Event::Set(SlotId(0), Input::List(items));
            page.step(&[event], &[], surface, &mut Room).unwrap();
            let drawing = draw(&page);
            let list = drawing.list();
            assert_eq!(list.text.len(), items.len());
            assert!(list.text.iter().all(|text| text.opacity == 1. && text.tint.is_some()));
        }
    }

    #[test]
    fn pictures_follow_their_own_title_and_never_a_caption() {
        let caption = slider(r#"[["title":"Caption", "image":"sun"]]"#, 400., 70., "");
        let list = caption.list();
        assert_eq!(list.text.len(), 1);
        assert_eq!((list.text[0].x, list.text[0].baseline - 11.), (160., 12.));
        assert!(list.pictures.is_empty());
        let drawing = slider(r#"["One", ["title":"Two","image":"sun"], "Three", ["title":"Four","image":"moon"]]"#, 400., 70., "");
        let list = drawing.list();
        assert_eq!(list.text.len(), 4);
        assert_eq!(list.pictures.len(), 2);
        for (i, step, handle, size) in [(0, 1, 1, 16.), (1, 3, 2, 12.)] {
            let icon = list.pictures[i];
            assert_eq!(icon.handle, handle);
            let frame = icon.shape.frame;
            assert_eq!((frame.width, frame.height), (size, size));
            assert_eq!(frame.x + size + 2., f64::from(list.text[step].x));
        }
        let missing = slider(r#"[["title":"One", "image":"missing"], "Two", "Three", "Four"]"#, 400., 70., "");
        assert!(missing.list().pictures.is_empty());
        assert_eq!(missing.list().text[0].x, 16.);
    }

    #[test]
    fn a_long_end_title_displaces_or_hides_its_neighbour_with_its_picture() {
        for width in [480., 330., 290., 250.] {
            let drawing = slider(r#"["5GB", "16GB", "32GB", "No Limit"]"#, width, 70., "");
            let text = drawing.list().text;
            assert_eq!(text[0].x, if width == 290. { 17. } else { 16. });
            assert_eq!(f64::from(text.last().unwrap().x) + 100., width - 14.);
            for pair in text.windows(2) {
                let width = if pair[0].block == u32::from(b'5') { 28. } else { 34. };
                assert!(pair[0].x + width <= pair[1].x);
            }
        }
        let steps = r#"[["title":"5GB","image":"star"], ["title":"16GB","image":"star"],
            ["title":"32GB","image":"star"], ["title":"No Limit","image":"star"]]"#;
        let drawing = slider(steps, 290., 70., "");
        let list = drawing.list();
        assert_eq!(list.text.iter().map(|t| t.block as u8).collect::<Vec<_>>(), b"51N");
        assert_eq!(list.pictures.len(), 3);
        for (title, picture) in list.text.iter().zip(list.pictures) {
            assert_eq!(picture.shape.frame.x + 14., f64::from(title.x));
        }
    }
}

#[test]
fn a_held_step_slider_draws_its_thumb_under_the_finger() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
    };
    let source = r##"
state step = 0
StepSlider(value: step, steps: ["A", "B", "C"]).onChange { step = newValue }.frame(width: 240, height: 40)
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 240., height: 40. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let knob = |page: &Page| {
        let mut items = Vec::new();
        let line = |_: &str, _, _| Ok(Label { block: 1, width: 8., height: 14., ascent: 11. });
        StepFills::prepare(&mut items, &page.snapshot().unwrap(), line).unwrap();
        let frame = items[0].1.list().quads.last().unwrap().shape.frame;
        frame.x + frame.width / 2.
    };
    let first = knob(&page);
    let point = |x| Point { x, y: 34. };
    let events = [
        Input::ClickPress { point: point(first), clicks: 1 },
        Input::MovePress { point: point(first + 60.), threshold: 3. },
    ];
    let inputs = events.map(|event| TimedInput { time: 0., event });
    let tap = |_, _, _| Tap { local: point(0.), window: point(0.), modifiers: 0 };
    page.step_inputs(&[], &inputs, surface, &mut Room, tap).unwrap();
    let held = knob(&page);
    assert!((held - first - 60.).abs() < 0.01, "{first} {held}");
}

fn seek_fill(frame: &loom_runtime::page::Snapshot<'_, '_>) -> f64 {
    frame.display.drawing().unwrap().commands.iter().find_map(|command| match command.step {
        loom_runtime::display::Step::Fill { shell, color } if color == [1., 0., 0., 1.] => Some(shell.frame.width),
        _ => None,
    }).unwrap_or(0.)
}

#[test]
fn a_non_live_seek_bar_displays_the_drag_without_committing_it() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        model::Value,
        page::{Page, Surface},
        session::{Event, Input as State},
    };
    for backing in [1., 2.] {
        for (playback, after_drag) in [
            ("", None),
            (r#".playback(["duration": 100, "begin": 1000, "speed": 0])"#, Some(0.)),
            (r#".playback(["duration": 100, "begin": 1000, "speed": 1])"#, Some(25.)),
            (r#".playback(["duration": 100, "speed": 1])"#, Some(0.)),
        ] {
            let bytes = compiled(&format!(r##"
state at = 0.25
state marker = false
ZStack(alignment: .topLeading) {{
    Slider(at, min: 0, max: 1, lineWidth: 4).linear(["live": false]){playback}.padding(h: 50)
        .frame(width: 200, height: 40).tint("#ff0000")
        .onChange {{ at = newValue; emit("seek", newValue) }}
    if marker {{ Rect().fill("#0000ff").frame(width: 1, height: 1) }}
}}"##));
            for cancelled in [false, true] {
                let surface = Surface { viewport: Size { width: 200., height: 40. }, grid: Grid { factor: 1., backing }, now: 1000., ..Default::default() };
                let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
                let at = |x| Point { x, y: 20. };
                let initial = if playback.is_empty() { 25. } else { 0. };
                let end = if cancelled { 0.25 } else { 0.75 };
                let end_width = after_drag.unwrap_or(end * 100.);
                for (time, event, width, value, emits) in [
                    (1000., None, initial, 0.25, 0),
                    (1005., Some(Input::Press { point: at(100.) }), 50., 0.25, 0),
                    (1010., Some(Input::MovePress { point: at(125.), threshold: 3. }), 75., 0.25, 0),
                    (1020., None, 75., 0.25, 0),
                    (1025., Some(Input::Release { point: at(125.), window_local: None, cancelled }), end_width, end, usize::from(!cancelled)),
                ] {
                    let surface = Surface { now: time, ..surface };
                    let input = event.map(|event| TimedInput { time: surface.now, event });
                    let redraw = (time == 1020.).then_some(Event::Set(SlotId(1), State::Bool(true)));
                    let (frame, _) = page.step_inputs(redraw.as_slice(), input.as_slice(), surface, &mut Room, |_, _, _| Tap::default()).unwrap();
                    assert_eq!(seek_fill(&frame), width, "scale={backing} playback={playback} cancel={cancelled}");
                    assert_eq!(frame.session.state()[0], Value::Double(value));
                    if time == 1020. {
                        assert!(frame.display.drawing().unwrap().commands.iter().any(|command| matches!(command.step, loom_runtime::display::Step::Fill { color, .. } if color == [0., 0., 1., 1.])));
                    }
                    let effects = frame.session.effects();
                    if emits == 0 {
                        assert!(effects.is_empty());
                    } else {
                        assert!(matches!(effects, [loom_runtime::host::Effect::Emit { args, .. }] if args.as_slice() == [Value::Double(end)]));
                    }
                }
            }
        }
    }
}

#[test]
fn removing_a_held_seek_bar_does_not_lend_its_preview_to_a_replacement() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
        session::{Event, Input as State},
    };
    let bytes = compiled(r##"
state visible = true
state at = 0.25
VStack(spacing: 0) {
    if visible {
        Slider(at, lineWidth: 4).linear(["live": false]).frame(width: 100, height: 40)
            .tint("#ff0000").onChange { at = newValue }
    } else {
        Slider(0.1, lineWidth: 4).linear(["live": false]).frame(width: 100, height: 40)
            .tint("#ff0000")
    }
}"##);
    let surface = Surface { viewport: Size { width: 100., height: 40. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let point = Point { x: 80., y: 20. };
    let input = TimedInput { time: 0., event: Input::Press { point } };
    let (pressed, _) = page.step_inputs(&[], &[input], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
    assert_eq!(seek_fill(&pressed), 80.);
    for (visible, want) in [(false, 10.), (true, 25.)] {
        let changed = page.step(&[Event::Set(SlotId(0), State::Bool(visible))], &[], surface, &mut Room).unwrap();
        assert_eq!(seek_fill(&changed), want);
    }
}

#[test]
fn a_seek_bar_can_become_live_while_held_without_leaving_a_preview() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
        session::{Event, Input as State},
    };
    for live in [true, false] {
        let bytes = compiled(&format!(r##"
state streams = {live}
state at = 0.25
VStack(spacing: 0) {{
    Slider(at, lineWidth: 4).linear(["live": streams]).padding(h: 50)
        .frame(width: 200, height: 40).tint("#ff0000")
        .onChange {{ at = newValue }}
}}"##));
        for backing in [1., 2.] {
            let surface = Surface { viewport: Size { width: 200., height: 40. }, grid: Grid { factor: 1., backing }, ..Default::default() };
            let pixel = |width: f64| (width * backing).floor() / backing;
            let at = |x| Point { x, y: 20. };
            for cancelled in [true, false] {
                let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
                let send = |page: &mut Page<'_>, event| {
                    let (frame, _) = page.step_inputs(&[], &[TimedInput { time: 0., event }], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
                    seek_fill(&frame)
                };
                assert_eq!(send(&mut page, Input::Press { point: at(100.75) }), if live { 25. } else { pixel(50.75) });
                assert_eq!(send(&mut page, Input::MovePress { point: at(125.75), threshold: 3. }), pixel(75.75));
                page.step(&[Event::Set(SlotId(0), State::Bool(true))], &[], surface, &mut Room).unwrap();
                let finish = Input::Release { point: at(90.75), window_local: None, cancelled };
                let width = if !cancelled { 40.75 } else if live { 75.75 } else { 25. };
                assert_eq!(send(&mut page, finish), pixel(width), "initial live={live} cancelled={cancelled}");
            }
        }
    }
}

#[test]
fn hosted_media_keeps_its_order_when_a_group_hides_and_reappears() {
    use loom_render::hosted_exit::{Exits, MediaFrame};
    use loom_runtime::{page::{Page, Surface}, session::Event};
    let bytes = compiled(r#"
meta structuralAnimation = 0
state show = true
ZStack {
    if show {
        ZStack { Media("a").frame(width: 10, height: 10) }
            .keyframes(opacity: [0, 1, 0, 1, 0], duration: 1).transition("|fade/1/linear")
        ZStack { Media("b").frame(width: 10, height: 10) }.transition("|fade/1/linear")
    }
}.frame(width: 64, height: 64)
on hide() { show = false }
"#);
    let surface = Surface { viewport: Size { width: 64., height: 64. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.step(&[], &[], surface, &mut Room).unwrap();
    let sources = &snap.display.drawing().unwrap().exits.sources;
    let a = sources.iter().find(|s| s.is_unseen).unwrap();
    let b = sources.iter().find(|s| !s.is_unseen).unwrap();
    let frame = |element| MediaFrame {
        element, source: element.to_string(), mode: "fill".into(), current: 0, width: 10., height: 10.,
        picture: None, followers: Vec::new(), owner_parent: None,
    };
    let mut exits = Exits::default();
    exits.begin(&snap).unwrap();
    assert!(exits.remember_source(a, &frame(1)));
    exits.remember_group(b.id, &frame(2));
    assert!(exits.remember_source(a, &frame(3)));
    exits.remember_group(b.id, &frame(4));
    page.step(&[Event::Handler("hide", &[])], &[], surface, &mut Room).unwrap();
    let all = &[1, 2, 3, 4][..];
    let visible = &[2, 4][..];
    for (now, expected) in [(0., visible), (0.25, all), (0.5, visible), (0.75, all), (1.2, &[])] {
        let snap = page.step(&[], &[], Surface { now, ..surface }, &mut Room).unwrap();
        exits.begin(&snap).unwrap();
        assert_eq!(exits.playing().map(|f| f.element).collect::<Vec<_>>(), expected);
        assert_eq!(exits.grouped().iter().map(|(_, f)| f.element).collect::<Vec<_>>(), expected);
    }
}

#[test]
fn hosted_media_exit_follows_ancestor_transition_when_ancestor_leaves() {
    let picture = loom_render::list::Picture {
        handle: 1,
        time: 0.,
        shape: Default::default(),
        image: Default::default(),
        tint: None,
        opacity: 1.,
        grows: 0.,
    };
    leaves_with_its_ancestor(None, &["anim"]);
    leaves_with_its_ancestor(Some(picture), &[]);
}

fn leaves_with_its_ancestor(picture: Option<loom_render::list::Picture>, expected: &[&str]) {
    use loom_render::hosted_exit::{Exits, MediaFrame};
    use loom_runtime::{
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state show = true
ZStack {
    if show {
        ZStack {
            Media("anim").frame(width: 48, height: 48)
        }.transition("|fade/0.25/easeOut")
    }
}.frame(width: 64, height: 64)
"##;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size { width: 64., height: 64. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let media_instance = snap
        .session
        .instances()
        .iter()
        .enumerate()
        .find_map(|(idx, _)| {
            let e = snap.layout.element(idx)?;
            (snap.layout.layout.tree.n(e).kind == loom_render::Kind::Media).then_some(idx)
        })
        .expect("media instance");
    let (departure, owner_parent) = snap.layout.media_departure(media_instance).expect("ancestor departure");
    assert_ne!(departure.element, departure.owner);
    assert!(owner_parent.is_some());
    let element = departure.element.0;
    let mut exits = Exits::default();
    exits.begin(&snap).unwrap();
    exits
        .remember(
            departure,
            MediaFrame {
                element,
                source: "anim".into(),
                mode: "fill".into(),
                current: 0xffffffff,
                width: 48.,
                height: 48.,
                picture,
                followers: Vec::new(),
                owner_parent,
            },
        )
        .unwrap();
    surface.now = 0.05;
    let next = page
        .step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room)
        .unwrap();
    exits.begin(&next).unwrap();
    let mut seen = Vec::new();
    exits
        .sample(|frame, _| {
            seen.push(frame.source.clone());
            Ok::<_, ()>(())
        })
        .unwrap();
    assert_eq!(seen, expected);
}

#[test]
fn only_what_leaves_by_itself_plays_its_own_fade() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state shown = true
state inner = true
state note = 1
VStack(spacing: 0) {
    if shown {
        if inner {
            Media("nested").frame(width: 10, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
            Rect().fill("#ff0000").frame(width: 10, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
        }
        Media("direct").frame(width: 20, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
        Rect().fill("#ff0000").frame(width: 20, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
    }
    if note > 0 {
        let width = note > 1 ? 40 : 30
        Media("named").frame(width: width, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
        Rect().fill("#ff0000").frame(width: width, height: 10).animation(duration: 0.4, curve: "linear").transition(.fade)
    }
}.frame(width: 64, height: 64)
"##;
    let bytes = compiled(source);
    for (slot, value, leaving) in [
        (0, Input::Bool(false), &["direct"][..]),
        (1, Input::Bool(false), &["nested"]),
        (2, Input::Int(0), &[]),
    ] {
        let mut surface = Surface { viewport: Size { width: 64., height: 64. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        let shown = page.step(&[], &[], surface, &mut Room).unwrap();
        let mut exits = loom_render::hosted_exit::Exits::default();
        exits.begin(&shown).unwrap();
        for index in 0..shown.session.instances().len() {
            let Some(e) = shown.layout.element(index).filter(|&e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Media) else { continue };
            let Some((departure, owner_parent)) = shown.layout.media_departure(index) else { continue };
            let source = match shown.layout.layout.tree.n(e).frame.width {
                10. => "nested",
                20. => "direct",
                _ => "named",
            };
            let element = departure.element.0;
            exits.remember(departure, loom_render::hosted_exit::MediaFrame {
                element,
                source: source.into(),
                mode: "fill".into(),
                current: 0xffffffff,
                width: 10.,
                height: 10.,
                picture: None,
                followers: Vec::new(),
                owner_parent,
            }).unwrap();
        }
        surface.now = 2.;
        let next = page.step(&[Event::Set(SlotId(slot), value)], &[], surface, &mut Room).unwrap();
        exits.begin(&next).unwrap();
        let mut seen = Vec::new();
        exits.sample(|frame, _| {
            seen.push(frame.source.clone());
            Ok::<_, ()>(())
        }).unwrap();
        assert_eq!(seen, leaving, "slot {slot}");
        let samples = &next.display.drawing().unwrap().exits.samples;
        let widths: Vec<_> = samples.iter().map(|sample| if sample.frame.width == 10. { "nested" } else { "direct" }).collect();
        assert_eq!(widths, leaving, "slot {slot}");
    }
}

#[test]
fn a_picture_that_leaves_below_others_knows_the_view_with_its_name() {
    use loom_render::hosted_exit::{Exits, MediaFrame, painted};
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state shown = true
ZStack {
    Rect().fill("#ff0000").border("#000000").frame(width: 40, height: 40)
    VStack { Rect().fill("#00ff00").border("#000000").frame(width: 20, height: 20) }.transition("|fade/0.4+below").id("tip_2")
    Circle().fill("#0000ff").border("#000000").frame(width: 10, height: 10)
    if shown {
        Media("cat").frame(width: 30, height: 30).transition("|fade/0.4+below").id("tip_1")
    }
}.frame(width: 64, height: 64)
"##;
    let bytes = compiled(source);
    let mut surface = Surface { viewport: Size { width: 64., height: 64. }, now: 1., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let shown = page.step(&[], &[], surface, &mut Room).unwrap();
    let ids: Vec<_> = painted(&shown).map(|(_, id)| id).collect();
    let picture = (0..shown.session.instances().len())
        .find(|&at| shown.layout.element(at).is_some_and(|e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Media))
        .unwrap();
    let element = shown.session.instances()[picture].identity.0;
    let at = ids.iter().position(|&id| id == element).unwrap();
    let after = &ids[at - 2..at];
    let (departure, owner_parent) = shown.layout.media_departure(picture).unwrap();
    let mut exits = Exits::default();
    exits.begin(&shown).unwrap();
    exits.remember(departure, MediaFrame {
        element,
        source: "cat".into(),
        mode: "fill".into(),
        current: 0xffffffff,
        width: 30.,
        height: 30.,
        picture: None,
        followers: Vec::new(),
        owner_parent,
    }).unwrap();
    exits.remember_order(&shown);
    surface.now = 1.1;
    let next = page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
    exits.begin(&next).unwrap();
    let mut seen = Vec::new();
    exits.sample(|frame, _| {
        seen.push(frame.followers.clone());
        Ok::<_, ()>(())
    }).unwrap();
    let [followers] = &seen[..] else { panic!("one picture leaves") };
    assert_eq!(painted(&next).map(|(_, id)| id).find(|id| followers.contains(id)), Some(after[0]));
    assert!(followers.contains(&after[1]));
}

#[test]
fn a_picture_that_leaves_knows_what_was_painted_after_it() {
    use loom_render::hosted_exit::{Exits, MediaFrame, painted};
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state shown = true
ZStack {
    Rect().fill("#ff0000").border("#000000").frame(width: 40, height: 40)
    if shown {
        Media("cat").frame(width: 30, height: 30).animation(duration: 0.4, curve: "linear").transition(.fade)
    }
    Rect().fill("#00ff00").border("#000000").frame(width: 20, height: 20)
    Circle().fill("#0000ff").border("#000000").frame(width: 10, height: 10)
}.frame(width: 64, height: 64)
"##;
    let bytes = compiled(source);
    let mut surface = Surface { viewport: Size { width: 64., height: 64. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    surface.now = 1.;
    let shown = page.step(&[], &[], surface, &mut Room).unwrap();
    let order: Vec<_> = painted(&shown).collect();
    let is_picture = |index: u32| shown.layout.element(index as usize).is_some_and(|e| shown.layout.layout.tree.n(e).kind == loom_render::Kind::Media);
    let at = order.iter().position(|&(index, _)| is_picture(index)).unwrap();
    let (departure, owner_parent) = shown.layout.media_departure(order[at].0 as usize).unwrap();
    let after: Vec<_> = order[at + 1..].iter().map(|&(_, id)| id).collect();
    assert_eq!(after.len(), 2);
    let mut exits = Exits::default();
    exits.begin(&shown).unwrap();
    exits.remember(departure, MediaFrame {
        element: order[at].1,
        source: "cat".into(),
        mode: "fill".into(),
        current: 0xffffffff,
        width: 30.,
        height: 30.,
        picture: None,
        followers: Vec::new(),
        owner_parent,
    }).unwrap();
    exits.remember_order(&shown);
    surface.now = 1.1;
    let next = page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
    exits.begin(&next).unwrap();
    let mut seen = Vec::new();
    exits.sample(|frame, _| {
        seen.push(frame.followers.clone());
        Ok::<_, ()>(())
    }).unwrap();
    assert_eq!(seen, [after]);
}

#[test]
fn delayed_replicate_lags_child_keyframes_per_copy() {
    use loom_render::drawing::{Effect, Step};
    use loom_runtime::page::{Page, Surface};
    let source = r##"
ZStack(alignment: .topLeading) {
    Path("M0 0L40 0").contentMode("original").border("#ffffff", 2).stroke(start: 0, end: 1)
        .frame(width: 40, height: 40)
        .keyframes(strokeStart: [0, 1], duration: 1, repeat: true, curve: "linear")
}.frame(width: 40, height: 40).replicate(count: 3, rotation: 90, delay: 0.25)
"##;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size { width: 40., height: 40. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();
    surface.now = 0.5;
    let snap = page.step(&[], &[], surface, &mut Room).unwrap();
    let drawing = snap.display.drawing().expect("drawing");
    let replicas = drawing
        .commands
        .iter()
        .filter(|c| matches!(c.step, Step::Group { effect: Effect::Replica { .. }, .. }))
        .count();
    assert_eq!(replicas, 3);
    let starts: Vec<f64> = drawing
        .commands
        .iter()
        .filter_map(|c| match c.step {
            Step::Path { stroke: Some(stroke), .. } => stroke.trim.map(|trim| trim[0]),
            _ => None,
        })
        .collect();
    assert_eq!(starts.len(), 3);
    assert!((starts[0] - 0.5).abs() < 1e-6);
    assert!((starts[1] - 0.25).abs() < 1e-6);
    assert!((starts[2] - 0.0).abs() < 1e-6);
}

#[test]
fn copies_of_a_held_loop_keep_their_delays_and_ask_for_no_frame() {
    use loom_runtime::display::Step;
    use loom_runtime::page::{Page, Surface};
    const LINE: &str = r##"
ZStack(alignment: .topLeading) {
    Path("M0 0L40 0").contentMode("original").border("#ffffff", 2).stroke(start: 0, end: 1).frame(width: 40, height: 40)
        .keyframes(strokeStart: [0, 1], duration: 1, repeat: true, curve: "linear")
}.frame(width: 40, height: 40).replicate(count: 3, rotation: 90, delay: 0.25)"##;
    const BAR: &str = r##"
ZStack {
    Rect().frame(width: 40, height: 40).gradient(type: "shimmer", colors: ["#ffffff33", "#ffffff66", "clear"], band: 20)
}.frame(width: 40, height: 40).replicate(count: 3, x: 40, delay: 0.25)"##;
    let ring = format!(r#"{LINE}.keyframes(rotation: [0, 360], duration: 4, repeat: true, curve: "linear")"#);
    let masked = format!("Rect().fill(\"#ff0000\").frame(width: 40, height: 40).mask {{ {ring} }}");
    let surface = |now, inactive| Surface { viewport: Size { width: 120., height: 40. }, now, inactive, ..Surface::default() };
    let phases = |page: &Page<'_>| -> Vec<String> {
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        scene.commands.iter().filter_map(|command| match command.step {
            Step::Path { stroke: Some(stroke), .. } => stroke.trim.map(|trim| format!("{:.3}", trim[0])),
            Step::Shade { gradient, .. } => {
                let stops = scene.gradients[gradient as usize].stops;
                Some(format!("{:.3?}", &scene.stops[stops.start as usize..][..stops.count as usize]))
            }
            _ => None,
        }).collect()
    };
    let nested = LINE.replacen("ZStack(alignment: .topLeading) {", "ZStack { ZStack(alignment: .topLeading) {", 1).replacen("\n}.frame", "\n} }.frame", 1);
    for (source, held, resumed) in [(LINE, 1.6, 9.2), (&nested, 1.6, 9.2), (&ring, 1.6, 9.2), (&masked, 1.6, 9.2), (BAR, 0.8, 9.1)] {
        let bytes = compiled(source);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0., false), &mut Room).unwrap();
        page.step(&[], &[], surface(held, false), &mut Room).unwrap();
        let running = phases(&page);
        assert_eq!(running.iter().collect::<std::collections::HashSet<_>>().len(), 3, "{source}: {running:?}");
        for now in [held, held + 0.1, 9.] {
            page.step(&[], &[], surface(now, true), &mut Room).unwrap();
            assert_eq!(phases(&page), running, "{source} at {now}");
            assert_eq!(page.motion_schedule(), (false, f64::INFINITY), "{source} at {now}");
        }
        page.step(&[], &[], surface(9., false), &mut Room).unwrap();
        assert_eq!(phases(&page), running, "{source}");
        page.step(&[], &[], surface(resumed, false), &mut Room).unwrap();
        let moved = phases(&page);
        assert!(moved.len() == 3 && moved.iter().zip(&running).all(|(a, b)| a != b), "{source}: {moved:?}");
        assert_ne!(page.motion_schedule(), (false, f64::INFINITY), "{source}");
    }
}

#[test]
fn animated_path_border_uses_shown_edge_color() {
    use loom_render::drawing::Step;
    use loom_runtime::model::SlotId;
    use loom_runtime::page::{Page, Surface};
    use loom_runtime::session::{Event, Input};
    let source = r##"
state dim = false
Path("M0 0L40 0L40 40L0 40Z")
    .border(dim ? "#ffffff3d" : "#ffffff", width: 3)
    .frame(width: 40, height: 40)
    .animation(duration: 0.2, curve: "linear")
    .colorAnimation(duration: 0)
"##;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size { width: 40., height: 40. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let alpha = |snap: &loom_runtime::page::Snapshot<'_, '_>| {
        snap.display
            .drawing()
            .expect("drawing")
            .commands
            .iter()
            .find_map(|c| match c.step {
                Step::Path { stroke: Some(stroke), .. } => Some(stroke.color[3]),
                _ => None,
            })
            .expect("path stroke")
    };
    assert!((alpha(&page.snapshot().unwrap()) - 1.0).abs() < 1e-6);
    surface.now = 0.1;
    let first = page
        .step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    assert!((alpha(&first) - 1.0).abs() < 1e-6);
    surface.now = 0.2;
    let mid = page.step(&[], &[], surface, &mut Room).unwrap();
    let mid_alpha = alpha(&mid);
    assert!(mid_alpha > 0.5 && mid_alpha < 0.8, "mid_alpha={mid_alpha}");
    surface.now = 0.35;
    let done = page.step(&[], &[], surface, &mut Room).unwrap();
    assert!((alpha(&done) - (0x3d as f64 / 255.0)).abs() < 1e-6);
}

#[test]
fn bare_search_field_preserves_the_fractional_text_center() {
    use loom_render::{page_text::PageText, search_field::SearchField};
    use loom_runtime::page::Surface;

    let bytes = compiled(
        r#"
state query = "music"
SearchField(text: $query, chrome: false).frame(width: 200, height: 35)
"#,
    );
    for (backing, right_to_left) in [(1., false), (1., true), (2., false), (2., true)] {
        let surface = Surface {
            viewport: Size {
                width: 200.,
                height: 35.,
            },
            grid: Grid {
                backing,
                ..Grid::default()
            },
            right_to_left,
            ..Surface::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snapshot = page.snapshot().unwrap();
        let mut search_top = None;
        PageText::default()
            .prepare_layers(&snapshot, |layer, field, request, _| {
                assert!(field.is_some_and(|field| !field.wraps()));
                assert_eq!(request.text, "music");
                assert!(SearchField::read(&snapshot, layer, &request)?.is_none());
                let [_, y] = request.block_origin(Size { width: 35., height: 16. });
                search_top = Some(y - request.inner.y);
                Ok(())
            })
            .unwrap();
        assert_eq!(search_top, Some(9.5), "{backing}x, RTL {right_to_left}");
    }
}

#[test]
fn field_control_keeps_layout_size_while_frame_animates() {
    use loom_render::drawing::Step;
    use loom_runtime::model::SlotId;
    use loom_runtime::page::{Page, Surface};
    use loom_runtime::session::{Event, Input};
    let source = r##"
meta structuralAnimation = 0.2
state wide = false
state q = ""
HStack(spacing: 0) {
    if !wide {
        Rect().frame(width: 40, height: 30)
    }
    SearchField(text: $q, placeholder: "Search").frame(height: 30).fillWidth()
}.frame(width: 400, height: 30)
"##;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size { width: 400., height: 30. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();
    surface.now = 0.05;
    let mid = page
        .step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    let drawing = mid.display.drawing().expect("drawing");
    let control = drawing
        .commands
        .iter()
        .find_map(|c| match c.step {
            Step::Control { kind: loom_runtime::layout::tree::Kind::SearchField, frame } => Some(frame),
            _ => None,
        })
        .expect("search field control");
    assert!((control.x - 40.).abs() < 1e-6, "control={control:?}");
    assert!((control.width - 400.).abs() < 1e-6, "control={control:?}");
}

#[test]
fn a_change_of_one_millisecond_is_shown_at_once() {
    use loom_render::drawing::Step;
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::page::{Page, Surface};
    use loom_runtime::session::Event;
    let bytes = compiled(r##"
meta structuralAnimation = 0.2
state wide = false
state q = ""
on turn() { withAnimation(0.001) { wide = !wide } }
on slide() { withAnimation(0.3) { wide = !wide } }
HStack(spacing: 0) {
    if !wide { Rect().frame(width: 40, height: 30) }
    SearchField(text: $q, placeholder: "Search").frame(height: 30).fillWidth()
}.frame(width: 400, height: 30)
"##);
    for (handler, x) in [("turn", 0.), ("slide", 40.)] {
        let mut surface = Surface {
            viewport: Size { width: 400., height: 30. },
            ..Surface::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.snapshot().unwrap();
        surface.now = 0.05;
        let first = page.step(&[Event::Handler(handler, &[])], &[], surface, &mut Room).unwrap();
        let field = first.display.drawing().unwrap().commands.iter().find_map(|command| match command.step {
            Step::Control { kind: Kind::SearchField, frame } => Some(frame.x),
            _ => None,
        });
        assert_eq!(field, Some(x), "{handler}");
    }
}

#[test]
fn a_view_that_its_keyframes_still_hide_is_kept_for_its_exit_and_asks_for_no_pictures() {
    use loom_runtime::page::{Page, Surface};
    for (transition, kept) in [(".transition(\"|fade/1\")", true), ("", false)] {
        let source = format!(r##"
meta structuralAnimation = 0
ZStack {{
    ZStack {{
        Rect().fill("#ff0000").frame(width: 10, height: 10)
        Media("inside").frame(width: 10, height: 10)
    }}.keyframes(opacity: [0, 1], duration: 1){transition}
}}.frame(width: 64, height: 64)
"##);
        let bytes = compiled(&source);
        let mut surface = Surface { viewport: Size { width: 64., height: 64. }, now: 1., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        for (now, hidden, expected) in [(1., kept, 0), (1.5, false, 1)] {
            surface.now = now;
            let shown = page.step(&[], &[], surface, &mut Room).unwrap();
            let drawing = shown.display.drawing().unwrap();
            assert_eq!(drawing.exits.unseen.len(), usize::from(hidden), "{transition} at {now}");
            assert_eq!(drawing.exits.sources.iter().filter(|source| source.is_unseen).count(), usize::from(hidden));
            let places = loom_render::page_paint::PagePaint::new(shown.session).presented_media_places(shown.layout, shown.display).unwrap();
            assert_eq!(places.len(), expected, "{transition} at {now}");
        }
    }
}

#[test]
fn a_text_and_a_field_show_in_the_first_frame_of_a_growing_box() {
    use loom_render::drawing::Step;
    use loom_runtime::{
        layout::tree::Kind,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = compiled(r##"
state open = false
state query = "abc"
VStack(spacing: 0, align: .leading) {
    Text("Row").frame(width: open ? 120 : 0, height: 20).animation(0.3)
    TextField($query).frame(width: open ? 120 : 0, height: 20).animation(0.3)
    SearchField($query).frame(width: open ? 120 : 0, height: 20).animation(0.3)
    Text("Row").frame(width: open ? 120 : 10, height: 20).animation(0.3).offset(x: -40)
}
"##);
    let mut surface = Surface {
        viewport: Size { width: 160., height: 80. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();
    surface.now = 1.;
    let first = page
        .step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    let shown: Vec<_> = first
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .filter_map(|command| match command.step {
            Step::Content(loom_runtime::display::Op::Text { .. }) => Some(Kind::Text),
            Step::Control { kind, .. } => Some(kind),
            _ => None,
        })
        .collect();
    assert_eq!(shown, [Kind::Text, Kind::TextField, Kind::SearchField, Kind::Text]);
}

#[test]
fn a_text_in_an_empty_box_changes_its_words_with_its_transition() {
    use loom_runtime::{
        page::{Page, Surface},
        session::Event,
    };
    let bytes = compiled(r##"
state open = false
on toggle() { withAnimation(0.3) { open = !open } }
VStack(spacing: 0, align: .leading) {
    HStack(spacing: 0) { Text(open ? "Open" : "Closed").contentTransition("fade").frame(width: open ? 90 : 0, height: 20) }
}
"##);
    let mut surface = Surface {
        viewport: Size { width: 160., height: 80. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();
    surface.now = 1.;
    let first = page.step(&[Event::Handler("toggle", &[])], &[], surface, &mut Room).unwrap();
    let swaps = first.display.drawing().unwrap().swaps();
    assert_eq!(swaps.iter().filter(|swap| swap.motion.is_some()).count(), 1);
}

#[test]
fn a_search_field_draws_its_own_icons_when_the_theme_has_no_pictures() {
    use loom_render::{
        bindings::{PageScene, Prepared},
        list::Revision,
        page_images::PageImages,
        page_text::{PageText, field_clip, icon_clip},
        search_field::SearchField,
        search_icon::SearchIcon,
    };
    use loom_runtime::page::{Page, Surface};
    let source = r##"
state empty = ""
state query = "abc"
VStack(spacing: 10) {
    SearchField(text: $empty, placeholder: "Search").frame(width: 200, height: 30)
    SearchField(text: $query, placeholder: "Search").frame(width: 200, height: 30)
    SearchField(text: $empty, placeholder: "Search").frame(width: 40, height: 30)
}.frame(width: 200, height: 110)
"##;
    let surface = Surface {
        viewport: Size { width: 200., height: 110. },
        ..Surface::default()
    };
    let bytes = compiled(source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut rows = PageText::default();
    let mut asked = Vec::new();
    let mut layers = Vec::new();
    rows.prepare_layers(&snapshot, |layer, _, request, output| {
        layers.push(*layer);
        let search = SearchField::read(&snapshot, layer, &request)?.unwrap();
        let assets = PageImages::resolve_inline(search.requests(&request), |batch| {
            batch
                .answer_inline(|picture| {
                    asked.push((picture.name.to_string(), picture.optional));
                    Ok(None)
                })
                .map(|_| ())
        })?;
        search.paint([40., 16.], 2., &assets, output).map(|_| ())
    })
    .unwrap();
    let [glass, cross] = ["icon.searchField", "icon.searchClear"].map(|n| (n.to_owned(), true));
    assert_eq!(asked, [glass.clone(), glass.clone(), cross, glass]);
    let revision = Revision::from(&snapshot);
    let scene = PageScene::new(
        &snapshot,
        Prepared {
            text_rows: Some((&rows, revision)),
            ..Prepared::default()
        },
    );
    let mut fields = Vec::new();
    for layer in &layers {
        let resources = scene.frame().resources;
        assert!(resources.attachments(layer).unwrap().is_empty());
        let icons = resources.text_icons(layer).unwrap().to_vec();
        let clip = field_clip(snapshot.layout, layer, layer.frame, &[], &icons);
        let magnifier = icon_clip(snapshot.layout, layer, &[], &icons);
        assert_eq!(magnifier, Some((icons.len() - 1..icons.len(), layer.frame)));
        fields.push((icons, clip.unwrap()));
    }
    let gray = snapshot.layout.theme.color_or(
        loom_runtime::display::Ink::NONE,
        "grayIcon",
        "secondary",
    );
    let gray = loom_render::runtime::packed(gray, 1.);
    let kinds = |n: usize| fields[n].0.iter().map(|mark| mark.icon).collect::<Vec<_>>();
    assert_eq!(kinds(0), [SearchIcon::Magnifier]);
    assert_eq!(kinds(1), [SearchIcon::Clear, SearchIcon::Magnifier]);
    for (field, (icons, _)) in fields.iter().enumerate() {
        for mark in icons {
            let side = mark.icon.side();
            assert_eq!([mark.frame.width, mark.frame.height], [side, side]);
            assert_eq!(mark.frame.y + side / 2., 15. + 40. * field as f64);
            assert_eq!(mark.color, gray);
        }
    }
    let [clear, search] = [fields[1].0[0].frame, fields[1].0[1].frame];
    assert!(search.x + search.width <= fields[1].1.x + 2.);
    assert!(fields[1].1.x + fields[1].1.width <= clear.x);
    assert!(clear.x + clear.width <= 200.);
    assert!(fields[2].0[0].frame.x < layers[2].frame.x);
}

#[test]
fn a_search_field_slides_its_icon_and_prompt_when_the_focus_comes_or_goes() {
    use loom_render::{page_text::PageText, search_field::SearchField};
    use loom_runtime::{
        controls::batch::{Input as Press, TimedInput},
        model::SlotId,
        page::{Page, Snapshot, Surface},
        session::{Event, Input},
    };
    fn drawn(text: &mut PageText, view: &Snapshot<'_, '_>) -> ([f64; 2], Option<f64>) {
        let mut prompt = 0.;
        text.prepare_layers(view, |layer, _, request, output| {
            let search = SearchField::read(view, layer, &request)?.unwrap();
            prompt = search.paint([40., 16.], 1., &[], output)?[0];
            Ok(())
        })
        .unwrap();
        let icon = text.icons(&view.display.layers[0]).unwrap().last().unwrap().frame.x;
        ([icon, prompt], view.display.drawing().and_then(|scene| scene.next_wake()))
    }
    let source = r##"
state query = ""
SearchField(text: $query, placeholder: "Search").frame(width: 200, height: 30)
"##;
    let bytes = compiled(source);
    for (right_to_left, reduces_motion) in [(false, false), (true, false), (false, true)] {
        let surface = Surface { viewport: Size { width: 200., height: 30. }, right_to_left, reduces_motion, now: 1., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut text = PageText::default();
        let (rest, wake) = drawn(&mut text, &page.snapshot().unwrap());
        assert_eq!(wake, None);
        let field = page.snapshot().unwrap().session.instances().iter()
            .position(|i| i.kind == loom_render::Kind::SearchField as u8).map(|at| at as u32);
        let mut focus = |now, to| {
            let press = [TimedInput { time: now, event: Press::Focus(to) }];
            let (view, _) = page.step_inputs(&[], &press, Surface { now, ..surface }, &mut Room, |_, _, _| unreachable!()).unwrap();
            drawn(&mut text, &view)
        };
        let [first, middle, last] = [2., 2.1, 2.2].map(|now| focus(now, field));
        let open = last.0;
        assert_eq!(open[0] > rest[0], right_to_left);
        assert_ne!(open, rest);
        assert!(last.1.unwrap() > 0.1);
        if reduces_motion {
            assert_eq!([first.0[0], focus(3., None).0[0]], [open[0], rest[0]]);
            continue;
        }
        let frame = Some(1. / 60.);
        assert_eq!([first, (middle.0, middle.1)], [(rest, frame), (middle.0, frame)]);
        let left = (middle.0[0] - open[0]) / (rest[0] - open[0]);
        assert!(left > 0. && left < 0.5, "{left}");
        assert!((middle.0[1] - open[1] - (middle.0[0] - open[0])).abs() < 1e-9);
        assert_eq!(focus(3., None), (open, frame));
        let turning = focus(3.1, None).0;
        let back = focus(3.1, field);
        assert!((0..2).all(|at| (back.0[at] - turning[at]).abs() < 1e-9) && back.1 == frame, "{back:?} {turning:?}");
        assert_eq!(focus(3.3, field).0, open);
        assert_eq!(focus(4., None), (open, frame));
        assert_eq!(focus(4.2, None), (rest, None));
        let press = [TimedInput { time: 5., event: Press::Focus(field) }];
        let both = [Event::Set(SlotId(0), Input::Text("abc"))];
        let (view, _) = page.step_inputs(&both, &press, Surface { now: 5., ..surface }, &mut Room, |_, _, _| unreachable!()).unwrap();
        let ((query, wake), shift) = (drawn(&mut text, &view), text.shift(&view.display.layers[0]).unwrap());
        assert_eq!((query[0], shift, wake), (rest[0], rest[0] - open[0], frame));
        assert_eq!(query[1], if right_to_left { 39. } else { 38. } + shift);
    }
}

#[test]
fn a_search_field_of_a_new_page_does_not_go_on_with_the_slide_of_the_last_one() {
    use loom_render::{page_text::PageText, search_field::SearchField};
    use loom_runtime::{controls::batch::{Input as Press, TimedInput}, page::{Page, Snapshot, Surface}};
    fn icon(text: &mut PageText, view: &Snapshot<'_, '_>) -> f64 {
        text.prepare_layers(view, |layer, _, request, output| {
            SearchField::read(view, layer, &request)?.unwrap().paint([40., 16.], 1., &[], output)?;
            Ok(())
        })
        .unwrap();
        text.icons(&view.display.layers[0]).unwrap().last().unwrap().frame.x
    }
    let bytes = compiled("state query = \"\"\nSearchField(text: $query, placeholder: \"Search\").frame(width: 200, height: 30)\n");
    let surface = Surface { viewport: Size { width: 200., height: 30. }, now: 1., ..Surface::default() };
    let open = |now| Page::open_bytes(&bytes, Trust::App, &[], &[], Surface { now, ..surface }, &mut Room).unwrap();
    let mut text = PageText::default();
    let mut first = open(1.);
    let rest = icon(&mut text, &first.snapshot().unwrap());
    let field = first.snapshot().unwrap().session.instances().iter()
        .position(|i| i.kind == loom_render::Kind::SearchField as u8).map(|at| at as u32);
    for now in [2., 3.] {
        let press = [TimedInput { time: now, event: Press::Focus(field) }];
        let (view, _) = first.step_inputs(&[], &press, Surface { now, ..surface }, &mut Room, |_, _, _| unreachable!()).unwrap();
        icon(&mut text, &view);
    }
    assert_ne!(icon(&mut text, &first.snapshot().unwrap()), rest);
    assert_eq!(icon(&mut text, &open(4.).snapshot().unwrap()), rest);
}

#[test]
fn an_open_search_field_that_loads_turns_a_spinner_in_place_of_the_cross() {
    use loom_render::{drawing::Step, page_text::{PageText, field_clip}, search_field::SearchField};
    use loom_runtime::{
        controls::batch::{Input as Press, TimedInput},
        model::SlotId,
        page::{Page, Snapshot, Surface},
        session::{Event, Input},
    };
    fn fins(view: &Snapshot<'_, '_>) -> Vec<(f64, f64)> {
        let Some(scene) = view.display.drawing() else { return Vec::new() };
        let commands = scene.commands.iter().enumerate();
        commands
            .filter_map(|(at, c)| match c.step {
                Step::Path { frame, stroke: Some(stroke), .. } => {
                    assert!(scene.fin_at(at).is_some());
                    Some((frame.x, stroke.color[3]))
                }
                _ => None,
            })
            .collect()
    }
    fn clip(view: &Snapshot<'_, '_>) -> loom_runtime::model::Frame {
        let layer = &view.display.layers[0];
        let frame = loom_runtime::model::Frame { width: 20., height: 20., ..Default::default() };
        let mark = loom_render::search_icon::IconMark { icon: loom_render::search_icon::SearchIcon::Magnifier, frame, color: 0 };
        field_clip(view.layout, layer, layer.frame, &[], &[mark]).unwrap()
    }
    fn icons(view: &Snapshot<'_, '_>) -> Vec<String> {
        let mut names = Vec::new();
        PageText::default()
            .prepare_layers(view, |layer, _, request, _| {
                let search = SearchField::read(view, layer, &request)?.unwrap();
                names.extend(search.requests(&request).into_iter().map(|image| image.name.to_string()));
                Ok(())
            })
            .unwrap();
        names
    }
    let source = r##"
state query = "abc"
state busy = true
SearchField(text: $query, placeholder: "Search").loading(busy).frame(width: 200, height: 30)
"##;
    let bytes = compiled(source);
    for right_to_left in [false, true] {
        let mut surface = Surface {
            viewport: Size { width: 200., height: 30. },
            right_to_left,
            reduces_motion: right_to_left,
            now: 1.01,
            ..Surface::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let view = page.snapshot().unwrap();
        assert!(fins(&view).is_empty());
        assert_eq!(icons(&view), ["icon.searchField", "icon.searchClear"]);
        let field = view.session.instances().iter().position(|i| i.kind == loom_render::Kind::SearchField as u8);
        surface.now = 1.05;
        let focus = |page: &mut Page<'_>, now, to| {
            let surface = Surface { now, ..surface };
            let press = [TimedInput { time: now, event: Press::Focus(to) }];
            let (view, _) = page.step_inputs(&[], &press, surface, &mut Room, |_, _, _| unreachable!()).unwrap();
            let query = clip(&view);
            assert_eq!((query.x, query.width), (if right_to_left { 39. } else { 38. }, 123.));
            (fins(&view), icons(&view), view.display.drawing().and_then(|scene| scene.next_wake()))
        };
        let (first, names, wake) = focus(&mut page, 1.01, field.map(|at| at as u32));
        assert_eq!(first.len(), 12);
        assert!(first.iter().all(|&(x, _)| x == if right_to_left { 8. } else { 174. }));
        assert_eq!(names, ["icon.searchField"]);
        assert!((wake.unwrap() - (1.04 - 1.01)).abs() < 1e-9, "{wake:?}");
        let (next, ..) = focus(&mut page, 1.05, field.map(|at| at as u32));
        let turned: Vec<_> = next.iter().cycle().skip(1).take(12).map(|fin| fin.1).collect();
        assert_eq!(first.iter().map(|fin| fin.1).collect::<Vec<_>>(), turned);
        let (left, names, _) = focus(&mut page, 1.05, None);
        assert_eq!((left, names.len()), (next, 1));
        let set = |page: &mut Page<'_>, slot, value| {
            let view = page.step(&[Event::Set(SlotId(slot), value)], &[], surface, &mut Room).unwrap();
            (fins(&view).len(), icons(&view).len())
        };
        assert_eq!(set(&mut page, 1, Input::Bool(false)), (0, 2));
        assert_eq!(set(&mut page, 1, Input::Bool(true)), (12, 1));
        assert_eq!(set(&mut page, 0, Input::Text("")), (0, 1));
        assert_eq!(set(&mut page, 0, Input::Text("new")), (0, 2));
        assert_eq!(focus(&mut page, 1.2, field.map(|at| at as u32)).0.len(), 12);
        page.set_native_loops();
        assert!(focus(&mut page, 1.3, field.map(|at| at as u32)).0.is_empty());
        let view = page.step(&[Event::Set(SlotId(0), Input::Text(""))], &[], surface, &mut Room).unwrap();
        assert_eq!((clip(&view).x, clip(&view).width), (0., 200.));
    }
}

#[test]
fn exiting_child_inside_rounded_clip_stays_hosted_by_that_clip() {
    use loom_runtime::{
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
meta structuralAnimation = 0
state show = true
ZStack(alignment: .topLeading) {
    Rect().fill("#334466").frame(width: 100, height: 100)
    if show {
        Rect().fill("#ff4433").frame(width: 40, height: 40).transition("fade|fade")
    }
}.frame(width: 100, height: 100).cornerRadius(24).clip()
"##;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size { width: 100., height: 100. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let clip = {
        let first = page.snapshot().unwrap();
        let drawing = first.display.drawing().expect("drawing");
        assert!(!drawing.exits.sources.is_empty());
        drawing.commands[0].element
    };
    surface.now = 0.05;
    let next = page
        .step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room)
        .unwrap();
    let samples = &next.display.drawing().expect("drawing").exits.samples;
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].host, Some(clip));
    assert!((samples[0].pose.opacity - 1.).abs() < 1e-6);
}

#[test]
fn disabled_segments_apply_disabled_opacity() {
    use loom_runtime::{
        display::{Effect, Scene, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state off = false
state choice = 0
Segments(
    value: $choice,
    steps: [["id": "a", "title": "One"], ["id": "b", "title": "Two"]]
).opacity(0.8).disabled(off).frame(width: 160, height: 36)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 160., height: 36. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let opacity_of = |drawing: &Scene| {
        drawing
            .commands
            .iter()
            .find_map(|c| match c.step {
                Step::Group { effect: Effect::Opacity(alpha), .. } => Some(alpha),
                _ => None,
            })
            .expect("segments opacity group")
    };
    let enabled = page.snapshot().unwrap();
    assert!((opacity_of(enabled.display.drawing().unwrap()) - 0.8).abs() < 1e-6);
    let disabled = page
        .step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    assert!((opacity_of(disabled.display.drawing().unwrap()) - 0.36).abs() < 1e-6);
}

#[test]
fn the_box_and_checkmark_ask_for_the_sizes_they_draw() {
    use loom_render::{geometry::Affine, page_images::{ImageAsset, PageImages}};
    use loom_runtime::{model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    for frame in ["width: 24, height: 20", "width: 10, height: 10", "width: 36, height: 36"] {
        let bytes = drawing_document(&format!(r#"state on = true
ZStack {{ Image("box").checkmark("tick").selected(on).frame({frame}) }}"#));
        let surface = Surface { viewport: Size { width: 40., height: 40. }, renders_frames: true, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Lines).unwrap();
        let mut images = PageImages::default();
        let mut show = |now, events: &[Event<'_>]| {
            let snapshot = page.step(events, &[], Surface { now, ..surface }, &mut Lines).unwrap();
            let mut sizes = Vec::new();
            images.prepare(&snapshot, Affine::IDENTITY, |request| {
                let frame = request.shape.frame;
                let natural = match request.name.as_ref() {
                    "box" => [16., 20.],
                    "tick" => [24., 14.],
                    name => panic!("{name}"),
                };
                let asked = request.asked.unwrap_or([frame.width, frame.height]);
                sizes.push(if asked == [0.; 2] { natural } else { asked });
                let size = Size { width: natural[0], height: natural[1] };
                Ok(Some(ImageAsset { handle: sizes.len() as u32, size, tint: None, time: 0., grows: 1., viewport: None }))
            }).unwrap();
            let drawn: Vec<_> = images.placed_pictures().flatten().map(|p| [p.image.width, p.image.height]).collect();
            (sizes, drawn)
        };
        let (sizes, drawn) = show(0., &[]);
        assert_eq!(drawn, [[16., 20.], [24., 14.]]);
        assert_eq!(sizes, drawn, "{frame}");
        let off = [Event::Set(SlotId(0), Input::Bool(false))];
        assert_eq!(show(1., &off).0, sizes);
        assert_eq!(show(1.1, &[]).0, sizes);
        assert_eq!(show(1.1, &[Event::Set(SlotId(0), Input::Bool(true))]).0, sizes);
    }
}

#[test]
fn pictures_inside_turned_content_have_the_size_the_painter_draws_them_in() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let sizes = |content: &str, turn: &str, scale: f64| {
        let source = format!(
            r##"
shader plain """
LOOM_FILL(plain) {{
    return half4(1);
}}
"""

ZStack {{
    ZStack {{
        {content}.frame(width: 40, height: 40)
    }}.frame(width: 40, height: 40){turn}
}}.frame(width: 80, height: 80)
"##
        );
        let bytes = compiled(&source);
        let surface = Surface { viewport: Size { width: 80., height: 80. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut pictures = ScenePictures::default();
        pictures.prepare_frame(&page.snapshot().unwrap(), scale, true).unwrap();
        pictures.images().iter().map(|image| [image.width, image.height]).collect::<Vec<_>>()
    };
    let tilt = "[0.98, 0, -0.2, 0.0005, 0, 1, 0, 0, 0.2, 0, 0.98, -0.0025, 0, 0, 0, 1]";
    let scene = "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), paused: true) { Mesh(.box).size(2) }";
    for content in ["MetalView(\"plain\")", scene] {
        assert_eq!(sizes(content, "", 1.), [[40, 40]]);
        assert_eq!(sizes(content, ".rotation(30)", 1.), [[40, 40]]);
        assert_eq!(sizes(content, ".scale(x: 1.3, y: 1)", 1.), [[45, 45]]);
        assert_eq!(sizes(content, &format!(".transform(matrix: {tilt})"), 1.), [[50, 50]]);
        assert_eq!(sizes(content, &format!(".transform(matrix: {tilt})"), 2.), [[100, 100]]);
        assert_eq!(sizes(content, &format!(".transform(matrix: {tilt}).scale(2)"), 1.), [[90, 90]]);
    }
}

#[test]
fn the_corners_of_a_picture_are_drawn_where_their_motion_is() {
    use loom_render::{geometry::Affine, page_images::PageImages};
    use loom_runtime::{display::Step, page::{Page, Surface}, session::{Event, Input}};
    let set = |slot, on| [Event::Set(SlotId(slot), Input::Bool(on))];
    let alone = |corners: &str| format!("WHAT.frame(width: 60, height: 40).cornerRadius({corners})");
    let moving = |corners: &str| format!("{}.animation(duration: 0.4, curve: \"linear\")", alone(corners));
    let matched = |there: &str, here: &str| {
        let [there, here] = [there, here].map(|corners| format!("{}.matchedGeometry(\"photo\")", moving(corners)));
        format!("if on {{ {there} }} else {{ {here} }}")
    };
    let smooth = |corners: &str| format!("{corners}, curve: \"continuous\"");
    let keyed = format!("{}.keyframes(cornerRadius: on ? [18, 2] : [], duration: 0.4, curve: \"linear\")", alone("4"));
    let even = |radii: [f32; 6]| radii.map(|radius| [radius; 4]);
    let uneven = [2., 2., 10., 10., 6., 2.].map(|radius| [radius, 0., 6., 0.]);
    let (back, late) = (set(0, false), set(1, true));
    let (plain, always) = ([false; 6], [true; 6]);
    let at_rest = [true, false, false, false, false, true];
    for (content, second, radii, is_smooth) in [
        (moving(&smooth("on ? 18 : 2")), &back, even([2., 2., 10., 10., 6., 2.]), at_rest),
        (moving("topLeading: on ? 18 : 2, bottomTrailing: 6"), &back, uneven, plain),
        (alone("on ? 18 : 2"), &back, even([2., 18., 18., 2., 2., 2.]), plain),
        (keyed, &back, even([4., 18., 10., 4., 4., 4.]), plain),
        (matched(&smooth("18"), &smooth("2")), &back, even([2., 2., 10., 10., 6., 2.]), at_rest),
        (matched(&smooth("6"), &smooth("6")), &back, even([6.; 6]), always),
        (matched(&smooth("late ? 18 : 6"), &smooth("6")), &late, even([6., 6., 6., 6., 12., 18.]), [true, true, true, false, false, true]),
        (matched("late ? 18 : 10", "2"), &late, even([2., 2., 6., 6., 12., 18.]), plain),
    ] {
        for what in ["Image(\"photo\").contentMode(\"fill\")", "Rect().fill(\"#336699\")"] {
            let content = content.replace("WHAT", what);
            let bytes = compiled(&format!("state on = false\nstate late = false\nZStack {{ {content} }}.frame(width: 80, height: 60).opacity(0.5)"));
            let surface = |now| Surface { viewport: Size { width: 80., height: 60. }, now, ..Surface::default() };
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.), &mut Room).unwrap();
            let steps: [(f64, &[Event<'_>]); 6] = [(1., &[]), (2., &set(0, true)), (2.2, &[]), (2.2, second), (2.4, &[]), (3., &[])];
            let shown = steps.map(|(now, events)| {
                let snapshot = page.step(events, &[], surface(now), &mut Room).unwrap();
                let fills = snapshot.display.drawing().unwrap().commands.iter().filter_map(|command| match command.step {
                    Step::Fill { shell, .. } => Some((shell.radii.map(|radius| radius as f32), shell.smooth)),
                    _ => None,
                });
                let mut corners: Vec<_> = fills.collect();
                PageImages::default()
                    .prepare(&snapshot, Affine::IDENTITY, |request| {
                        corners.push((request.shape.radii, request.shape.smooth));
                        Ok(None)
                    })
                    .unwrap();
                corners
            });
            let expected: Vec<_> = radii.into_iter().zip(is_smooth).map(|corners| vec![corners]).collect();
            assert_eq!(shown.to_vec(), expected, "{content}");
        }
    }
}

#[test]
fn an_icon_that_leaves_a_tab_is_drawn_until_it_has_shrunk_away() {
    use loom_render::{geometry::Affine, page_images::PageImages};
    use loom_runtime::{page::{Page, Surface}, session::Event};
    struct Tabs;
    impl loom_runtime::access::AccessHost for Tabs {}
    impl TextHost for Tabs {
        fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
            Some(label.len() as f64 * 8.)
        }
        fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
            Room.text(item, width)
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }
    let bytes = compiled(r#"
state icons = ["old"]
on change() { icons = ["new"] }
Segments(titles: ["Posts", ["id": "gifts", "title": "Gifts", "icons": icons]], selected: 0).frame(width: 200, height: 40)
"#);
    let surface = |now| Surface { viewport: Size { width: 200., height: 40. }, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1.), &mut Tabs).unwrap();
    let change = [Event::Handler("change", &[])];
    let expected: [(f64, &[Event<'_>], &[&str], bool); 5] = [
        (1.1, &[], &["old"], false),
        (2., &change, &["old", "new"], true),
        (2.22, &[], &["old", "new"], true),
        (2.26, &[], &["new"], false),
        (2.3, &[], &["new"], false),
    ];
    for (now, events, names, moves) in expected {
        let snapshot = page.step(events, &[], surface(now), &mut Tabs).unwrap();
        let mut asked = Vec::new();
        PageImages::default()
            .prepare(&snapshot, Affine::IDENTITY, |request| {
                asked.push(request.name.to_string());
                Ok(None)
            })
            .unwrap();
        assert_eq!((asked, snapshot.moves_on), (names.iter().map(|&name| name.to_owned()).collect(), moves), "{now}");
    }
}

#[test]
fn a_rotated_image_takes_clicks_around_its_resolved_center() {
    use loom_runtime::{
        controls::Point,
        page::{Page, Surface},
    };
    for (right_to_left, flip, expected) in [
        (false, false, [false, true, true]),
        (false, true, [false, true, true]),
        (true, false, [true, true, false]),
        (true, true, [false, true, false]),
    ] {
        let bytes = compiled(&format!(
            r#"
ZStack {{
    Image("arrow").frame(width: 80, height: 40).padding(leading: 24)
        .rotation(90).flipsForRightToLeft({flip}).onTap {{ }}
}}.frame(width: 300, height: 300)
"#
        ));
        let surface = Surface {
            viewport: Size {
                width: 300.,
                height: 300.,
            },
            right_to_left,
            ..Surface::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let hits =
            [124., 150., 176.].map(|x| page.takes_click(Point { x, y: 150. }, false).unwrap());
        assert_eq!(hits, expected, "rtl={right_to_left} flip={flip}");
    }
}

#[test]
fn a_press_uses_the_local_coordinates_of_each_flipped_view() {
    use loom_runtime::{
        controls::{
            Point,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
    };
    let plain = "[[true, 40, 40], [false, 140, 80]]";
    let flipped = "[[true, 140, 40], [false, 40, 80]]";
    let shifted = "[[true, 28, 40], [false, 128, 80]]";
    for (parent, child, offset, expected) in [
        (false, false, "", [plain, plain]),
        (true, false, "", [plain, flipped]),
        (false, true, "", [plain, flipped]),
        (true, true, "", [plain, plain]),
        (true, true, ".offset(x: 12, y: 0)", [shifted, shifted]),
    ] {
        let bytes = compiled(&format!(
            r#"
state calls = []
ZStack {{
    Rect().frame(width: 180, height: 120).flipsForRightToLeft({child}){offset}
        .onPress {{ calls.append([pressed, x, y]) }}
}}.frame(width: 400, height: 300).flipsForRightToLeft({parent})
"#
        ));
        let calls = [false, true].map(|right_to_left| {
            let surface = Surface {
                viewport: Size {
                    width: 400.,
                    height: 300.,
                },
                right_to_left,
                ..Surface::default()
            };
            let mut page =
                Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            for event in [
                Input::PressHandlerBegin {
                    point: Point { x: 150., y: 130. },
                    replacing: true,
                },
                Input::PressHandlerEnd {
                    point: Some(Point { x: 250., y: 170. }),
                },
            ] {
                let input = TimedInput { time: 0., event };
                page.step_inputs(&[], &[input], surface, &mut Room, |_, _, _| unreachable!())
                    .unwrap();
            }
            let session = page.snapshot().unwrap().session;
            session.values().text(session.state()[0]).unwrap()
        });
        assert_eq!(calls, expected, "parent={parent} child={child} {offset}");
    }
}

#[test]
fn a_wallpaper_asks_for_its_pattern_in_the_size_swift_asks_for() {
    use loom_render::{
        bindings::{PageScene, Prepared},
        geometry::Affine,
        list::Revision,
        page_images::{ImageAsset, PageImages, THEME_WALLPAPER},
    };
    use loom_runtime::{display::HostWallpaper, page::{Page, Surface}};
    let bytes = compiled(r##"
ZStack {
    Rectangle().frame(width: 100, height: 60).gradient(colors: ["#ff0000", "#00ff00"], type: "wallpaper", pattern: "leaves", patternSize: [40, 80], invert: false)
    Rectangle().frame(width: 100, height: 60).gradient(colors: ["#ff0000", "#00ff00"], type: "wallpaper")
    Rectangle().frame(width: 100, height: 60).gradient(colors: ["#ff0000", "#00ff00"], type: "wallpaper", pattern: "stars", invert: true)
    Rectangle().frame(width: 100, height: 60).gradient(colors: ["#ff0000", "#00ff00"], type: "wallpaper", pattern: "gone")
    Rectangle().frame(width: 100, height: 60).gradient(colors: nil, type: "wallpaper")
}
"##);
    let surface = Surface { viewport: Size { width: 100., height: 60. }, ..Surface::default() };
    let colors = vec![[1., 0., 0., 1.], [0., 1., 0., 1.]];
    let theme = (HostWallpaper::Pattern { size: [30., 60.], colors, intensity: 50., rotation: 0. }, 0);
    let page = Page::open_hosted_with_environment(&bytes, Trust::App, &[], &[], Default::default(), surface, None, theme, &mut Room).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut asked = Vec::new();
    let mut images = PageImages::default();
    images
        .prepare(&snapshot, Affine::IDENTITY, |request| {
            assert!(request.optional && request.original_colors);
            assert_eq!((request.mode.as_ref(), request.current_rgba), ("fill", 0x000000ff));
            asked.push((request.name.to_string(), request.asked, request.bitmap));
            Ok((request.name != "gone").then_some(ImageAsset {
                handle: asked.len() as u32,
                size: Size { width: 30., height: 20. },
                tint: None,
                time: 0.,
                grows: 1.,
                viewport: None,
            }))
        })
        .unwrap();
    assert_eq!(asked, [
        ("leaves".to_owned(), Some([40., 80.]), true),
        ("stars".to_owned(), Some([100., 60.]), false),
        ("gone".to_owned(), Some([100., 60.]), true),
        (THEME_WALLPAPER.to_owned(), Some([30., 60.]), true),
    ]);
    let scene = PageScene::new(&snapshot, Prepared {
        image_rows: Some((&images, Revision::from(&snapshot))),
        ..Prepared::default()
    });
    let resources = scene.frame().resources;
    let handles = [0, 1, 2, 3].map(|index| resources.pattern_image(index).map(|image| image.handle));
    assert_eq!(handles, [Some(1), Some(2), None, Some(4)]);
}

#[test]
fn hit_testing_through_pointer_tilt_reaches_projected_button() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
    };
    let source = r##"
state taps = 0
HStack(spacing: 0) {
    Spacer()
    Button("Tap") { taps = taps + 1 }.frame(width: 20, height: 20)
}.frame(width: 100, height: 20).pointerTransform(yaw: 15, perspective: 200, roll: 0.7)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 100., height: 20. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();
    let tap_at = |page: &mut Page, x: f64, y: f64| {
        let point = Point { x, y };
        let inputs = [
            TimedInput { time: 0.01, event: Input::Press { point } },
            TimedInput {
                time: 0.02,
                event: Input::Release { point, window_local: None, cancelled: false },
            },
        ];
        page.step_inputs(&[], &inputs, surface, &mut Room, |_, local, _| Tap {
            local: local.unwrap_or_default(),
            window: point,
            modifiers: 0,
        })
            .unwrap()
            .1
            .to_vec()
    };
    assert!(tap_at(&mut page, 95., 10.).is_empty());
    let changes = tap_at(&mut page, 75., 10.);
    assert!(!changes.is_empty(), "expected projected tap at x=75 to hit tilted button");
}

#[test]
fn the_focus_ring_never_leaves_with_the_page_under_it() {
    use loom_runtime::{
        controls::batch::{Input as Control, TimedInput},
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
meta structuralAnimation = 0.35
state shown = true
state taps = 0
ZStack(alignment: .topLeading) {
    if taps < 9 { Button("Go") { taps = taps + 1 }.frame(width: 60, height: 40) }
    if shown {
        Rect().fill("#ff0000").frame(width: 80, height: 80)
    }
}.frame(width: 80, height: 80)
"##;
    let bytes = compiled(source);
    let mut surface = Surface { viewport: Size { width: 80., height: 80. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let focus = [TimedInput { time: 0., event: Control::Traverse { forward: true } }];
    let (focused, _) = page.step_inputs(&[], &focus, surface, &mut Room, |_, _, _| unreachable!()).unwrap();
    let scene = focused.display.drawing().unwrap();
    assert_eq!(scene.body() + 1, scene.commands.len());
    assert!(matches!(scene.commands[scene.body()].step, Step::Border { .. }));
    assert!(!scene.exits.sources.is_empty());
    assert!(scene.exits.sources.iter().all(|source| source.end <= scene.body()));
    surface.now = 0.05;
    let leaving = page.step(&[Event::Set(SlotId(0), Input::Bool(false))], &[], surface, &mut Room).unwrap();
    let scene = leaving.display.drawing().unwrap();
    assert_eq!(scene.exits.samples.len(), 1);
    assert_eq!(scene.body() + 1, scene.commands.len());
    assert!(matches!(scene.commands[scene.body()].step, Step::Border { .. }));
}

#[test]
fn hit_through_routes_clicks_and_native_cover_without_blocking_loom_taps() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        model::Value,
        page::{Page, Surface},
    };
    let source = r##"
state pass = true
state text = ""
state taps = 0
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").frame(width: 80, height: 80)
        Button("Hit") { taps = taps + 1 }.frame(width: 40, height: 40)
    }.frame(width: 80, height: 80).aboveNatives().hitThrough(pass)
    TextField("Name", text: $text).frame(width: 80, height: 30)
}.frame(width: 100, height: 100)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 100., height: 100. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let field = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .position(|item| item.kind == loom_runtime::layout::tree::Kind::TextField as u8)
        .unwrap() as u32;
    let point = Point { x: 20., y: 20. };
    let below_field = Point { x: 20., y: 50. };

    assert!(!page.takes_click(below_field, false).unwrap());
    assert!(page.takes_click(point, false).unwrap());
    assert!(!page.foreground_hit(point).unwrap());
    assert!(!page.foreground_hit(below_field).unwrap());
    assert!(!page.hides_native(field).unwrap());

    let mut taps_after = |point| {
        let inputs = [
            TimedInput { time: 0.01, event: Input::Press { point } },
            TimedInput {
                time: 0.02,
                event: Input::Release { point, window_local: None, cancelled: false },
            },
        ];
        page.step_inputs(&[], &inputs, surface, &mut Room, |_, local, _| Tap {
            local: local.unwrap_or_default(),
            window: point,
            modifiers: 0,
        })
        .unwrap();
        page.snapshot().unwrap().session.state()[2]
    };
    assert_eq!(taps_after(point), Value::Int(0), "the field takes the press, as in Swift");
    assert_eq!(taps_after(Point { x: 20., y: 35. }), Value::Int(1), "hitThrough must not block Loom onTap");

    let solid = r##"
state text = ""
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").frame(width: 80, height: 80)
    }.frame(width: 80, height: 80).aboveNatives()
    TextField("Name", text: $text).frame(width: 80, height: 30)
}.frame(width: 100, height: 100)
"##;
    let bytes = compiled(solid);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let field = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .position(|item| item.kind == loom_runtime::layout::tree::Kind::TextField as u8)
        .unwrap() as u32;
    assert!(page.takes_click(below_field, false).unwrap());
    assert!(page.foreground_hit(point).unwrap());
    assert!(page.hides_native(field).unwrap());
}

#[test]
fn the_parts_of_a_page_share_its_steps_out_between_them() {
    use loom_render::planes::{ABOVE, BELOW, CONTENT, Runs};
    use loom_runtime::{display::Step, page::{Page, Surface}};
    let source = r##"
ZStack(alignment: .topLeading) {
    ZStack { Rect().fill("#ffff00").frame(width: 80, height: 80) }.belowNatives()
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").frame(width: 80, height: 20)
        Rect().fill("#00ffff").frame(width: 20, height: 20).margin(top: 40).aboveNatives()
    }.frame(width: 80, height: 80).clip().opacity(0.5)
}.frame(width: 80, height: 80)
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 80., height: 80. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snapshot = page.snapshot().unwrap();
    let scene = snapshot.display.drawing().unwrap();
    let mut runs = Runs::default();
    let steps = |runs: &Runs, hides: u32| {
        let (part, mut at, mut steps) = (runs.part(hides), 0, Vec::new());
        while let Some(command) = scene.commands.get(at) {
            if let Some(next) = part.and_then(|part| part.passes(at, command.step)) {
                at = next;
                continue;
            }
            if !matches!(command.step, Step::Group { .. }) {
                steps.push(at);
            }
            at += 1;
        }
        steps
    };
    assert!(runs.part(0).is_none());
    let whole = steps(&runs, 0);
    runs.read(snapshot.session, Some(scene), &[]);
    assert!(runs.has(ABOVE) && runs.has(BELOW) && runs.part(0).is_none());
    let parts = [BELOW, CONTENT, ABOVE].map(|plane| steps(&runs, !(1 << plane)));
    assert!(parts.iter().all(|part| !part.is_empty()));
    assert_eq!(parts.concat(), whole);
}

#[test]
fn a_part_in_a_scroll_stays_under_the_views_unless_it_leaves_a_row() {
    use loom_render::planes::{ABOVE, Runs};
    use loom_runtime::page::{Page, Surface};
    let part = r##"Rect().fill("#ff0000").frame(width: 20, height: 20)"##;
    for (source, is_raised) in [
        (format!("VStack {{ {part}.aboveNatives() }}"), true),
        (format!("ScrollView {{ {part}.aboveNatives() }}"), false),
        (format!("ScrollView {{ {part}.aboveNatives(inScroll: true) }}"), false),
        (format!("List {{ {part}.aboveNatives() }}"), false),
        (format!("ScrollView(.horizontal) {{ {part}.aboveNatives() }}"), false),
        (format!("ScrollView(.horizontal) {{ {part}.aboveNatives(inScroll: true) }}"), true),
        (format!("ScrollView {{ ScrollView(.horizontal) {{ {part}.aboveNatives(inScroll: true) }} }}"), false),
    ] {
        let surface = Surface { viewport: Size { width: 80., height: 80. }, ..Surface::default() };
        let bytes = compiled(&format!("ZStack {{ {source} }}.opacity(0.5)"));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let (snapshot, mut runs) = (page.snapshot().unwrap(), Runs::default());
        assert!(snapshot.display.drawing().is_some());
        runs.read(snapshot.session, snapshot.display.drawing(), &[]);
        assert_eq!(runs.has(ABOVE), is_raised, "{source}");
    }
}

#[test]
fn parts_raised_in_scrolls_leave_the_content_for_the_part_of_their_scroll() {
    use loom_render::planes::{ABOVE, BELOW, COUNT, CONTENT, Runs};
    use loom_runtime::page::{Page, Surface};
    let scroll = |ink| format!(r##"ScrollView {{ ZStack {{ Rect().fill("{ink}").frame(width: 20, height: 20) }}.id("{ink}") }}.frame(width: 40, height: 40)"##);
    let bytes = compiled(&format!("HStack {{ {} {} }}.opacity(0.5)", scroll("#ff0000"), scroll("#00ff00")));
    let surface = Surface { viewport: Size { width: 80., height: 80. }, ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let (snapshot, mut runs) = (page.snapshot().unwrap(), Runs::default());
    let scene = snapshot.display.drawing().unwrap();
    let fills: Vec<_> = scene.commands.iter().enumerate().filter(|(_, command)| matches!(command.step, loom_runtime::display::Step::Fill { .. })).map(|(at, _)| at).collect();
    let instances = snapshot.session.instances();
    let parts: Vec<_> = fills.iter().map(|&at| instances[instances[scene.commands[at].instance as usize].parent.unwrap() as usize].identity).zip(0..).collect();
    assert_eq!(parts.len(), 2);
    runs.read(snapshot.session, Some(scene), &parts);
    assert!([ABOVE, BELOW, CONTENT].iter().all(|&plane| !runs.has(plane)));
    for (index, &at) in fills.iter().enumerate() {
        let part = runs.part(!(1 << (COUNT + index))).unwrap();
        assert_eq!(fills.iter().map(|&at| part.passes(at, scene.commands[at].step).is_none()).collect::<Vec<_>>(), fills.iter().map(|&other| other == at).collect::<Vec<_>>());
    }
    let far: Vec<_> = parts.iter().map(|part| (part.0, part.1 + 40)).collect();
    runs.read(snapshot.session, Some(scene), &far);
    assert!(runs.part(0).is_none() && runs.has(31));
}

#[test]
fn hit_through_dynamic_toggle_updates_click_and_foreground_routing() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
    };
    let source = r##"
state pass = true
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Rect().fill("#00ff00").frame(width: 60, height: 60)
    }.frame(width: 60, height: 60).aboveNatives().hitThrough(pass)
    Button("Toggle") { pass = !pass }.frame(width: 40, height: 20).offset(y: 70)
}.frame(width: 100, height: 100)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 100., height: 100. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let overlay = Point { x: 20., y: 20. };
    let toggle = Point { x: 20., y: 80. };

    assert!(!page.takes_click(overlay, false).unwrap());
    assert!(!page.foreground_hit(overlay).unwrap());

    let inputs = [
        TimedInput { time: 0.01, event: Input::Press { point: toggle } },
        TimedInput {
            time: 0.02,
            event: Input::Release { point: toggle, window_local: None, cancelled: false },
        },
    ];
    let _ = page
        .step_inputs(&[], &inputs, surface, &mut Room, |_, local, _| Tap {
            local: local.unwrap_or_default(),
            window: toggle,
            modifiers: 0,
        })
        .unwrap();

    assert!(page.takes_click(overlay, false).unwrap());
    assert!(page.foreground_hit(overlay).unwrap());
}

#[test]
fn unpainted_raised_stack_and_spacer_do_not_block_or_hide_natives() {
    use loom_runtime::{
        controls::Point,
        page::{Page, Surface},
    };
    let source = r##"
state text = ""
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        Spacer().frame(width: 80, height: 80)
    }.frame(width: 80, height: 80).aboveNatives()
    TextField("Name", text: $text).frame(width: 80, height: 30)
}.frame(width: 100, height: 100)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 100., height: 100. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let field = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .position(|item| item.kind == loom_runtime::layout::tree::Kind::TextField as u8)
        .unwrap() as u32;
    let point = Point { x: 20., y: 20. };
    let below_field = Point { x: 20., y: 50. };

    assert!(!page.takes_click(below_field, false).unwrap());
    assert!(!page.foreground_hit(point).unwrap());
    assert!(!page.hides_native(field).unwrap());
}

#[test]
fn page_pointer_owns_row_feedback() {
    use loom_runtime::{controls::Point, page::{Page, Surface}};
    let source = r##"
    state n = 0
    ScrollView {
        List(spacing: 0) {
            for i in range(50) key i {
                Rect().fill("#4080ff").frame(height: 40).hoverColor("#ff0000").pressColor("#00ff00")
                    .pressScale(0.95).tooltip("Row").onTap { n += i }
            }.rowHeight(40)
        }
    }"##;
    let surface = Surface { viewport: Size { width: 120., height: 120. }, ..Surface::default() };
    let bytes = compiled(source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let point = Point { x: 60., y: 60. };
    assert!(page.control_hit(point).unwrap().is_some());
    assert!(!page.needs_platform_pointer(point, false).unwrap());
    assert!(!page.needs_platform_pointer(point, true).unwrap());
}

#[test]
fn a_text_with_a_link_leaves_the_pointer_to_the_platform() {
    use loom_runtime::{controls::Point, model::SlotId, page::{Page, Surface}, session::{Event, Input}};
    let surface = Surface { viewport: Size { width: 200., height: 60. }, ..Surface::default() };
    for (text, belongs) in [
        (r#"Text("Read [the terms](terms)").markdown()"#, true),
        (r#"Text("Read [the terms](terms)").markdown("links")"#, true),
        (r#"Text("اقرأ [الشروط](terms)").markdown()"#, true),
        (r#"Text(words).markdown()"#, true),
        (r#"Text(spans: [["text": "terms", "link": "terms"]])"#, true),
        (r#"Text(spans: ["words", ["text": "terms", "link": "terms"]])"#, true),
        (r#"Text("Read [the terms](terms)")"#, false),
        (r#"Text("Read **the terms**").markdown()"#, false),
        (r#"Text("Read the terms").markdown()"#, false),
        (r#"Text(spans: [["text": "terms", "color": "accent"]])"#, false),
    ] {
        for row in ["VStack", "List"] {
            let bytes = compiled(&format!(
                "state words = \"Read [the terms](terms)\"\nstate n = 0\nScrollView {{ {row}(spacing: 0) {{ for i in range(30) key i {{ ZStack {{ {text}.frame(width: 200, height: 60).onLink {{ n += 1 }} }}.onTap {{ n += 2 }} }} }} }}"
            ));
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            let _ = page.snapshot().unwrap();
            for press in [false, true] {
                assert_eq!(page.needs_platform_pointer(Point { x: 100., y: 30. }, press).unwrap(), belongs, "{row} {text} press={press}");
            }
            page.step(&[Event::Set(SlotId(0), Input::Text("Read the terms"))], &[], surface, &mut Room).unwrap();
            let still_belongs = page.needs_platform_pointer(Point { x: 100., y: 30. }, false).unwrap();
            assert_eq!(still_belongs, belongs && !text.contains("(words)"), "{row} {text} after a change");
        }
    }
}

#[test]
fn page_pointer_owns_value_controls() {
    use loom_runtime::{controls::Point, page::{Page, Surface}};
    let surface = Surface { viewport: Size { width: 200., height: 40. }, ..Surface::default() };
    for control in [
        "Rect().onDrag { n += 1 }.onTap { n += 1 }",
        "Toggle(isOn: $on)",
        "Slider(value: $n)",
        r#"StepSlider(value: n, steps: ["a", "b"]).onChange { n = newValue }"#,
        r#"Segments(titles: ["a", "b"], selected: n).onChange { n = newValue }"#,
    ] {
        let bytes = compiled(&format!("state on = false\nstate n = 0\n{control}.frame(width: 200, height: 40)"));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let point = Point { x: 100., y: 20. };
        assert!(page.control_hit(point).unwrap().is_some(), "{control}");
        for press in [false, true] {
            assert!(!page.needs_platform_pointer(point, press).unwrap(), "{control} press={press}");
        }
    }
}

#[test]
fn a_press_on_a_movable_row_belongs_to_the_row_drag() {
    use loom_runtime::{
        controls::Point,
        page::{Page, Surface},
    };
    let rows = |stack: &str, moved: &str| {
        format!(
            r##"ScrollView {{ {stack}(spacing: 0) {{ for i in range(40) key i {{ HStack {{ Text("Row") }}.frame(height: 40).fillWidth().background("#111111") }}{moved} }} }}"##
        )
    };
    let surface = Surface {
        viewport: Size { width: 120., height: 120. },
        now: 0.,
        ..Surface::default()
    };
    for stack in ["List", "VStack"] {
        for (moved, belongs) in [(r#".onMove { emit("move", from, to) }"#, true), ("", false)] {
            let bytes = compiled(&rows(stack, moved));
            let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            let _ = page.snapshot().unwrap();
            for point in [Point { x: 10., y: 20. }, Point { x: 100., y: 60. }] {
                assert_eq!(page.needs_platform_pointer(point, true).unwrap(), belongs, "{stack} {moved}");
                assert!(matches!(page.pointer_route_with_reorder(point, true, false).unwrap(), loom_runtime::controls::page::PointerRoute::Page));
                assert!(!page.needs_platform_pointer(point, false).unwrap(), "{stack} {moved}");
            }
        }
    }
}

#[test]
fn a_press_that_scales_dims_or_colours_stays_with_the_page() {
    use loom_runtime::{
        controls::Point,
        page::{Page, Surface},
    };
    let surface = Surface {
        viewport: Size { width: 100., height: 100. },
        now: 0.,
        ..Surface::default()
    };
    let glass = r#"["material": "glass", "interactive": true]"#;
    let touched = r#"["material": "glass", "interactive": true, "ancestorPress": true]"#;
    for press in ["", ".onTap { }"] {
        let bytes = compiled(&format!(
            "ZStack {{ Rect().frame(width: 20, height: 20).backdrop({glass}){press} }}.frame(width: 100, height: 100).onHover {{ }}"
        ));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.snapshot().unwrap();
        let point = Point { x: 50., y: 50. };
        assert!(!page.needs_platform_pointer(point, true).unwrap(), "{press}");
        assert!(!page.needs_platform_pointer(point, false).unwrap());
    }
    for (inside, style, belongs) in [
        (String::new(), String::new(), false),
        (String::new(), ".pressOpacity(0.3)".into(), false),
        (String::new(), ".pressScale(0.9)".into(), false),
        (String::new(), r##".pressColor("#ff0000").hoverColor("#00ff00")"##.into(), false),
        (r##".pressTint("#ff0000")"##.into(), String::new(), false),
        (".onTap { }".into(), String::new(), false),
        (String::new(), format!(".backdrop({glass})"), false),
        (format!(".backdrop({touched})"), String::new(), false),
    ] {
        let bytes = compiled(&format!(
            "ZStack {{ Rect().frame(width: 20, height: 20){inside} }}.frame(width: 100, height: 100).onTap {{ }}{style}"
        ).replace("Rect()", if inside == ".onTap { }" { "Media(\"shape\")" } else { "Rect()" }));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = page.snapshot().unwrap();
        let point = Point { x: 50., y: 50. };
        assert_eq!(page.needs_platform_pointer(point, true).unwrap(), belongs, "{inside} {style}");
    }
}

#[test]
fn the_pointer_over_the_strip_of_a_chart_shows_what_a_press_would_do() {
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
    };
    let (sides, hand, brings) = (Some("resizeLeftRight"), Some("openHand"), Some("pointingHand"));
    let surface = |height: f64| Surface { viewport: Size { width: 232., height }, ..Surface::default() };
    let at = |part: f64| Point { x: 16. + 200. * part, y: 24. };
    for (more, wanted) in [
        ("range: [0.2, 0.6]", [sides, hand, sides, brings]),
        ("range: [0.2, 0.6], paged: true", [hand, hand, hand, brings]),
        ("range: [0.2, 0.6], disabled: true", [None; 4]),
        ("range: [0.2, 0.6], cursor: \"crosshair\"", [Some("crosshair"); 4]),
    ] {
        let source = format!(
            r#"ChartPreview(type: .line, x: [1, 2, 3], series: [["values": [1, 2, 3]]], {more}).frame(width: 232, height: 48)"#
        );
        let bytes = compiled(&source);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(48.), &mut Room).unwrap();
        let shown = [0.2, 0.4, 0.6, 0.95].map(|part| page.cursor_at(at(part), true).unwrap().map(str::to_owned));
        assert_eq!(shown.each_ref().map(|name| name.as_deref()), wanted, "{more}");
        let crosshair = wanted[0].filter(|_| more.contains("cursor"));
        for point in [Point { x: 15., y: 24. }, Point { x: 216., y: 24. }, Point { x: 100., y: 0.5 }, Point { x: 100., y: 47. }] {
            assert_eq!(page.cursor_at(point, true).unwrap(), crosshair, "{more} {point:?}");
        }
    }
    let series = r#"[["values": [1, 2, 3, 4]], ["values": [4, 3, 2, 1]]]"#;
    let source = format!(
        "VStack(spacing: 0) {{
    ChartPreview(type: .percent, x: [1, 2, 3, 4], series: {series}, zoomToPie: true).frame(width: 232, height: 48)
    Chart(type: .percent, x: [1, 2, 3, 4], series: {series}, zoomToPie: true).frame(width: 232, height: 200)
}}"
    );
    let bytes = compiled(&source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(248.), &mut Room).unwrap();
    assert_eq!(page.cursor_at(at(0.), true).unwrap(), sides);
    assert_eq!(page.cursor_at(at(0.6), true).unwrap(), hand);
    let point = Point { x: 40., y: 150. };
    let events = [Input::ClickPress { point, clicks: 1 }, Input::Release { point, window_local: None, cancelled: false }];
    let events = events.map(|event| TimedInput { time: 0., event });
    page.step_inputs(&[], &events, surface(248.), &mut Room, |_, _, _| Tap::default()).unwrap();
    assert_eq!(page.cursor_at(at(0.), true).unwrap(), hand);
    assert_eq!(page.cursor_at(at(0.6), true).unwrap(), brings);
}

#[test]
fn cursor_property_aliases_dynamic_updates_and_busy_suppression() {
    use loom_runtime::{
        controls::Point,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state shape = "pointer"
state wait = false
ZStack(alignment: .topLeading) {
    Rect().fill("#111111").frame(width: 120, height: 120).cursor("pointingHand")
    Rect().fill("#222222").frame(width: 80, height: 60).cursor(shape).busy(wait)
    Rect().fill("#333333").frame(width: 30, height: 30).cursor("telepathy")
}.frame(width: 120, height: 120)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 120., height: 120. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();
    let inside_telepathy = Point { x: 10., y: 10. };
    let inside_dynamic = Point { x: 50., y: 40. };
    let inside_backdrop = Point { x: 100., y: 100. };

    assert_eq!(page.cursor_at(inside_backdrop, false).unwrap(), Some("pointingHand"));
    assert_eq!(page.cursor_kind_at(inside_backdrop, false).unwrap(), Some(1));

    assert_eq!(page.cursor_at(inside_dynamic, false).unwrap(), Some("pointer"));
    assert_eq!(page.cursor_kind_at(inside_dynamic, false).unwrap(), Some(1));

    assert_eq!(page.cursor_at(inside_telepathy, false).unwrap(), Some("telepathy"));
    assert_eq!(page.cursor_kind_at(inside_telepathy, false).unwrap(), Some(0));

    let set_state = |page: &mut Page, slot: u32, input: Input<'_>| {
        page.step(&[Event::Set(SlotId(slot), input)], &[], surface, &mut Room)
            .unwrap();
    };

    set_state(&mut page, 0, Input::Text("ew"));
    assert_eq!(page.cursor_at(inside_dynamic, false).unwrap(), Some("ew"));
    assert_eq!(page.cursor_kind_at(inside_dynamic, false).unwrap(), Some(3));

    set_state(&mut page, 0, Input::Text("crosshair"));
    assert_eq!(page.cursor_at(inside_dynamic, false).unwrap(), Some("crosshair"));
    assert_eq!(page.cursor_kind_at(inside_dynamic, false).unwrap(), Some(7));

    set_state(&mut page, 1, Input::Bool(true));
    assert_eq!(page.cursor_at(inside_dynamic, false).unwrap(), None);
    assert_eq!(page.cursor_kind_at(inside_dynamic, false).unwrap(), None);

    set_state(&mut page, 1, Input::Bool(false));
    set_state(&mut page, 0, Input::Text(""));
    assert_eq!(page.cursor_at(inside_dynamic, false).unwrap(), Some("pointingHand"));
    assert_eq!(page.cursor_kind_at(inside_dynamic, false).unwrap(), Some(1));
}

#[test]
fn cursor_step_slider_buttons_and_native_cover_fields() {
    use loom_runtime::{
        controls::{Point, step_slider::Geometry},
        layout::box_model::Insets,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state step = 0
state off = false
state wait = false
state text = ""
state cover_on = false
state hit_through = true
VStack(alignment: .leading, spacing: 0) {
    StepSlider(value: step, steps: ["S", "M", "L"]).frame(width: 200, height: 60).disabled(off).onChange { step = newValue }
    HStack(spacing: 0) {
        Button("Go") {}.frame(width: 60, height: 30)
        Rect().fill("#444444").frame(width: 60, height: 30).onTap {}
        Rect().fill("#555555").frame(width: 60, height: 30).onTap {}.accessibility("", role: "none")
    }.frame(width: 200, height: 30)
    ZStack(alignment: .topLeading) {
        TextField("Name", text: $text).frame(width: 200, height: 40).busy(wait)
        if cover_on {
            Rect().fill("#ff0000").frame(width: 200, height: 40).aboveNatives().hitThrough(hit_through)
        }
    }.frame(width: 200, height: 40)
}.frame(width: 200, height: 140)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 200., height: 140. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();

    let geometry = Geometry::new(
        Size { width: 200., height: 60. },
        3,
        Insets::default(),
        true,
        &[],
        1.,
    );
    let step_y = geometry.step_rects().nth(1).unwrap().y + 10.;
    let on_step = Point { x: geometry.center(1), y: step_y };
    let between_steps = Point {
        x: (geometry.center(1) + geometry.center(2)) / 2.,
        y: step_y,
    };
    assert_eq!(page.cursor_at(on_step, false).unwrap(), Some("pointingHand"));
    assert_eq!(page.cursor_kind_at(on_step, false).unwrap(), Some(1));
    assert_eq!(page.cursor_at(between_steps, false).unwrap(), None);

    let set_bool = |page: &mut Page, slot: u32, val: bool| {
        page.step(&[Event::Set(SlotId(slot), Input::Bool(val))], &[], surface, &mut Room)
            .unwrap();
    };
    set_bool(&mut page, 1, true);
    assert_eq!(page.cursor_at(on_step, false).unwrap(), None);
    set_bool(&mut page, 1, false);

    let on_button = Point { x: 20., y: 75. };
    let on_tap = Point { x: 80., y: 75. };
    let on_silent_tap = Point { x: 140., y: 75. };
    assert_eq!(page.cursor_at(on_button, false).unwrap(), Some("pointingHand"));
    assert_eq!(page.cursor_at(on_button, true).unwrap(), Some("pointingHand"));
    assert_eq!(page.cursor_at(on_tap, false).unwrap(), None);
    assert_eq!(page.cursor_at(on_tap, true).unwrap(), Some("pointingHand"));
    assert_eq!(page.cursor_at(on_silent_tap, true).unwrap(), None);

    let on_field = Point { x: 40., y: 110. };
    assert_eq!(page.cursor_at(on_field, false).unwrap(), Some("iBeam"));
    assert_eq!(page.cursor_kind_at(on_field, false).unwrap(), Some(2));

    set_bool(&mut page, 4, true);
    assert_eq!(page.cursor_at(on_field, false).unwrap(), Some("iBeam"));

    set_bool(&mut page, 5, false);
    assert_eq!(page.cursor_at(on_field, false).unwrap(), None);

    set_bool(&mut page, 4, false);
    set_bool(&mut page, 2, true);
    assert_eq!(page.cursor_at(on_field, false).unwrap(), None);
}

#[test]
fn a_popover_points_at_the_part_of_its_view_that_is_seen() {
    use loom_runtime::{model::{Frame, SlotId}, page::{Page, Surface}, session::{Event, Input}};
    let source = r##"
state gone = false
state clear = 1
VStack(alignment: .leading, spacing: 0) {
    Rect().id("plain").frame(width: 60, height: 20)
    Rect().id("grown").frame(width: 40, height: 20).scale(2)
    Rect().id("moved").frame(width: 40, height: 20).offset(x: 180, y: 5)
    VStack(alignment: .leading, spacing: 0) {
        Rect().id("cut").frame(width: 90, height: 40)
    }.frame(width: 50, height: 30).clip()
    VStack(spacing: 0) { Rect().id("held").frame(width: 30, height: 10) }.hidden(gone).opacity(clear)
    Scroll {
        VStack(alignment: .leading, spacing: 0) {
            Rect().id("first").frame(width: 100, height: 30)
            Rect().id("half").frame(width: 100, height: 40)
            Rect().id("below").frame(width: 100, height: 40)
        }
    }.frame(width: 100, height: 50)
}.frame(width: 200, height: 150)
"##;
    let bytes = compiled(source);
    let surface = Surface { viewport: Size { width: 200., height: 150. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let place = |x, y, width, height| Some(Frame { x, y, width, height });
    for (name, seen) in [
        ("plain", place(0., 0., 60., 20.)),
        ("grown", place(0., 10., 60., 40.)),
        ("moved", place(180., 45., 20., 20.)),
        ("cut", place(0., 60., 50., 30.)),
        ("held", place(0., 90., 30., 10.)),
        ("first", place(0., 100., 100., 30.)),
        ("half", place(0., 130., 100., 20.)),
        ("below", None),
        ("nobody", None),
    ] {
        assert_eq!(page.named_instance(name).and_then(|at| page.visible_frame(at, None, 0.).unwrap()), seen, "{name}");
    }
    assert_eq!(page.hosted_popover_anchor(2, Frame { x: 20., y: 5., width: 30., height: 5. }).unwrap(), place(20., 20., 40., 10.));
    for (slot, value) in [(0, Input::Bool(true)), (1, Input::Int(0))] {
        page.step(&[Event::Set(SlotId(0), Input::Bool(false)), Event::Set(SlotId(1), Input::Int(1)), Event::Set(SlotId(slot), value)], &[], surface, &mut Room).unwrap();
        assert_eq!(page.named_instance("held").and_then(|at| page.visible_frame(at, None, 0.).unwrap()), None);
    }
}

#[test]
fn tooltip_property_help_alias_busy_and_state_machine() {
    use loom_runtime::{
        controls::{
            Point,
            tooltip::{ShownTooltip, TooltipState},
        },
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state down = 0
state wait = false
state gone = false
VStack(alignment: .leading, spacing: 0) {
    Rect().frame(width: 200, height: down)
    Rect().fill("#111111").frame(width: 200, height: 50).tooltip("First").busy(wait)
    Rect().fill("#222222").frame(width: 200, height: 50).help("Second")
    Rect().fill("#333333").frame(width: 200, height: 100)
}.frame(width: 200, height: 200).hidden(gone)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size { width: 200., height: 200. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = page.snapshot().unwrap();

    let p_first = Point { x: 20., y: 20. };
    let p_second = Point { x: 20., y: 70. };
    let p_empty = Point { x: 20., y: 150. };

    assert_eq!(page.tooltip_at(p_first).unwrap(), Some("First"));
    assert_eq!(page.tooltip_at(p_second).unwrap(), Some("Second"));
    assert_eq!(page.tooltip_at(p_empty).unwrap(), None);

    let mut tips = TooltipState::default();
    let t1 = page.tooltip_target_at(p_first).unwrap().map(|x| x.0);
    tips.aim(t1, Some(p_first), 0.);
    tips.advance(0.8);
    assert!(!tips.is_shown());

    tips.advance(1.1);
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    tips.aim(t1, Some(Point { x: 150., y: 40. }), 1.2);
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    let t2 = page.tooltip_target_at(p_second).unwrap().map(|x| x.0);
    tips.aim(t2, Some(p_second), 1.3);
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)),
        Some(ShownTooltip { text: "Second", at: p_second })
    );

    tips.dismiss();
    tips.aim(t2, Some(Point { x: 25., y: 70. }), 2.0);
    tips.advance(4.0);
    assert!(!tips.is_shown());

    tips.exit();
    let t1_again = page.tooltip_target_at(p_first).unwrap().map(|x| x.0);
    tips.aim(t1_again, Some(p_first), 4.0);
    tips.advance(5.1);
    assert!(tips.is_shown());

    page.step(&[Event::Set(SlotId(1), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(page.tooltip_at(p_first).unwrap(), None);
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    page.step(&[Event::Set(SlotId(1), Input::Bool(false))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    page.step(&[Event::Set(SlotId(0), Input::Double(100.))], &[], surface, &mut Room)
        .unwrap();
    tips.follow(|id, at| {
        let (_, frame) = page.tooltip_for_identity(id).unwrap().unwrap();
        (frame.y..frame.y + frame.height).contains(&at.y)
    });
    assert_eq!(tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)), None);

    tips.exit();
    let moved_p = Point { x: 20., y: 120. };
    let t_moved = page.tooltip_target_at(moved_p).unwrap().map(|x| x.0);
    tips.aim(t_moved, Some(moved_p), 6.0);
    tips.advance(7.1);
    assert!(tips.is_shown());

    page.step(&[Event::Set(SlotId(2), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(tips.current(|id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.0)), None);
}

#[test]
fn tooltip_regions_hidden_opacity_scroll_and_clip() {
    use loom_runtime::{
        controls::{
            Point,
            batch::{Input, TimedInput},
        },
        model::Frame,
        page::{Page, Surface},
    };
    let clip = Frame { x: 0., y: 0., width: 200., height: 200. };
    let surface = Surface {
        viewport: Size { width: 200., height: 200. },
        now: 0.,
        ..Surface::default()
    };

    let vis_source = r##"
VStack(alignment: .leading, spacing: 0) {
    Rect().frame(width: 40, height: 30).tooltip("shown")
    Rect().frame(width: 40, height: 30).tooltip("hidden").hidden(true)
    Rect().frame(width: 40, height: 30).tooltip("clear").opacity(0)
    VStack { Rect().frame(width: 40, height: 30).tooltip("inside") }.opacity(0)
}.frame(width: 200, height: 200)
"##;
    let vis_bytes = compiled(vis_source);
    let mut vis_page = Page::open_bytes(&vis_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = vis_page.snapshot().unwrap();
    let regions = vis_page.tooltip_regions(clip).unwrap();
    assert_eq!(regions.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["shown"]);
    assert_eq!(regions[0].rect.width, 40.);
    assert_eq!(regions[0].rect.height, 30.);

    let scroll_source = r##"
VStack(alignment: .leading, spacing: 0) {
    ScrollView {
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 40, height: 30).tooltip("first")
            Rect().frame(width: 40, height: 30).tooltip("second")
            Rect().frame(width: 40, height: 30).tooltip("third")
            Rect().frame(width: 40, height: 30).tooltip("fourth")
        }
    }.frame(width: 200, height: 60)
}.frame(width: 200, height: 200)
"##;
    let scroll_bytes = compiled(scroll_source);
    let mut scroll_page =
        Page::open_bytes(&scroll_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let _ = scroll_page.snapshot().unwrap();
    let before = scroll_page.tooltip_regions(clip).unwrap();
    assert_eq!(
        before.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        vec!["first", "second"]
    );
    let scroll_instance = scroll_page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .position(|item| item.kind == loom_runtime::layout::tree::Kind::Scroll as u8)
        .unwrap() as u32;
    scroll_page
        .step_inputs(
            &[],
            &[TimedInput {
                time: 0.01,
                event: Input::ScrollBy {
                    instance: scroll_instance,
                    distance: 40.,
                },
            }],
            surface,
            &mut Room,
            |_, local, _| loom_runtime::controls::actions::Tap {
                local: local.unwrap_or_default(),
                window: Point::default(),
                modifiers: 0,
            },
        )
        .unwrap();
    let after = scroll_page.tooltip_regions(clip).unwrap();
    assert_eq!(
        after.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        vec!["second", "third", "fourth"]
    );
    assert_eq!(
        after.iter().map(|r| r.rect.height).collect::<Vec<_>>(),
        vec![20., 30., 10.]
    );

    let clip_check = |clipped: bool| {
        let mod_str = if clipped { ".clip()" } else { "" };
        let src = format!(
            "ZStack(alignment: .topLeading) {{ ZStack(alignment: .topLeading) {{ Rect().frame(width: 40, height: 30).offset(x: 100, y: 0).tooltip(\"moved\") }}.frame(width: 50, height: 50){mod_str} }}.frame(width: 200, height: 200)"
        );
        let b = compiled(&src);
        let mut p = Page::open_bytes(&b, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let _ = p.snapshot().unwrap();
        p.tooltip_regions(clip)
            .unwrap()
            .into_iter()
            .map(|r| r.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(clip_check(false), vec!["moved"]);
    assert!(clip_check(true).is_empty());
}

#[test]
fn area_chart_fades_to_the_plot_floor_before_stroking_the_series() {
    use loom_render::list::PathStyle;
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(
        r#"Chart(type: .area, series: [["id": "visits", "values": [9, 3, 5]]], x: [1, 2, 3])"#,
    );
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 160.,
        },
        ..Surface::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let chart = snap
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .find_map(|c| c.chart(snap.session, snap.layout).unwrap())
        .unwrap();
    let bounds = Frame {
        x: 0.,
        y: 0.,
        width: 200.,
        height: 160.,
    };
    let drawing = StepFills::step_chart(&chart, &snap, bounds, |_, _, _| {
        Ok(Label {
            block: 1,
            width: 10.,
            height: 12.,
            ascent: 9.,
        })
    })
    .unwrap()
    .expect("area chart");
    let list = drawing.list();
    assert_eq!(list.paths.len(), 2);
    let fill = list.paths[0];
    assert!(matches!(fill.style, PathStyle::Fill { even_odd: false }));
    assert!(matches!(list.paths[1].style, PathStyle::Stroke { .. }));
    assert_eq!(fill.verbs.slice(list.verbs).unwrap().last(), Some(&4));
    let xy = fill.coordinates.slice(list.coordinates).unwrap();
    assert_eq!(&xy[xy.len() - 4..], &[184., 125., 16., 125.]);
    let gradient = fill.gradient.unwrap();
    assert_eq!(gradient.angle, 180.);
    let stops = gradient.stops.slice(list.stops).unwrap();
    assert_eq!(stops.len(), 2);
    assert!(stops[0].color & 255 > 0);
    assert_eq!(stops[1].color & 255, 0);
    assert_eq!(stops[1].color >> 8, list.paths[1].color >> 8);
    assert!(chart.stroke_preview(bounds, 2., false).unwrap().is_some());
}

#[test]
fn a_chart_of_one_day_keeps_its_title_and_axes() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let surface = Surface {
        viewport: Size {
            width: 400.,
            height: 250.,
        },
        ..Surface::default()
    };
    let bounds = Frame {
        x: 0.,
        y: 0.,
        width: 400.,
        height: 250.,
    };
    for (kind, dates) in [
        ("line", &[][..]),
        ("area", &[]),
        ("stacked_area", &[]),
        ("percent", &[]),
        ("step", &["23:25"]),
        ("bars", &["23:25"]),
        ("stacked_bars", &["23:25"]),
    ] {
        let bytes = compiled(&format!(
            r#"Chart(type: "{kind}", x: [1704151500], series: [["values": [5]], ["values": [7]]], dualAxis: true)"#
        ));
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let scene = snap.display.drawing().unwrap();
        let source = scene
            .commands
            .iter()
            .find_map(|c| c.chart(snap.session, snap.layout).unwrap())
            .unwrap();
        let chart = source.stroke_chart(bounds, 1., false).unwrap().expect(kind);
        assert_eq!(chart.title, "Monday, 1 January 2024", "{kind}");
        assert_eq!(
            chart
                .horizontal
                .iter()
                .map(|(_, date)| date.as_str())
                .collect::<Vec<_>>(),
            dates,
            "{kind}"
        );
        let mut texts = Vec::new();
        let drawing = StepFills::step_chart(&source, &snap, bounds, |text, _, _| {
            texts.push(text.to_owned());
            Ok(Label {
                block: 1,
                width: 10.,
                height: 12.,
                ascent: 9.,
            })
        });
        let drawing = drawing.unwrap().unwrap();
        assert!(
            chart.vertical.len() > 2
                && chart
                    .vertical
                    .iter()
                    .all(|(_, label, _, _)| texts.contains(label)),
            "{kind}"
        );
        assert!(texts.contains(&chart.title), "{kind}");
        let lines = drawing
            .list()
            .quads
            .iter()
            .filter(|quad| quad.shape.frame.width == 368.);
        assert_eq!(
            lines.map(|quad| quad.shape.frame.y).fold(0., f64::max),
            214.5,
            "{kind}"
        );
    }
}

#[test]
fn chart_grid_lines_keep_their_place_in_the_chart_when_it_moves() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r#"Chart(type: .line, series: [["id": "visits", "values": [100, 250, 130, 90]]], x: [1, 2, 3, 4])"#);
    for backing in [1., 1.25, 1.5, 2.] {
        let surface = Surface { viewport: Size { width: 200., height: 160. }, grid: loom_runtime::display::Grid { factor: 1., backing }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let drawing = snap.display.drawing().unwrap();
        let chart = drawing.commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
        let lines = |y| {
            let bounds = Frame { x: 0., y, width: 200., height: 160. };
            let label = |_: &str, _, _| Ok(Label { block: 1, width: 10., height: 12., ascent: 9. });
            let drawing = StepFills::step_chart(&chart, &snap, bounds, label).unwrap().unwrap();
            drawing.list().quads.iter().map(|quad| quad.shape.frame.y - y).collect::<Vec<_>>()
        };
        let still = lines(0.);
        assert!(still.len() > 2);
        for y in [0.2, 0.5, 13.3, 61.6] {
            let moved = lines(y);
            assert_eq!(moved.len(), still.len());
            assert!(moved.iter().zip(&still).all(|(a, b)| (a - b).abs() < 1e-9), "{backing}x at {y}: {moved:?} {still:?}");
        }
    }
}

#[test]
fn a_chart_with_two_axes_keeps_its_grid_when_the_left_series_is_hidden() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let lines = |dual: bool, visible: &str| {
        let bytes = compiled(&format!(r#"
Chart(type: .line, series: [["id": "a", "values": [10, 40, 20]], ["id": "b", "values": [500, 1500, 3000]]],
    x: [1704067200, 1704153600, 1704240000], visible: [{visible}], options: ["dualAxis": {dual}])
"#));
        let surface = Surface { viewport: Size { width: 240., height: 260. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let commands = &snap.display.drawing().unwrap().commands;
        let chart = commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
        let label = |_: &str, _, _| Ok(Label { block: 1, width: 10., height: 12., ascent: 9. });
        let bounds = Frame { x: 0., y: 0., width: 240., height: 260. };
        let drawing = StepFills::step_chart(&chart, &snap, bounds, label).unwrap().unwrap();
        let grid = drawing.list().quads.iter().filter(|quad| quad.color == 0x182d3b1a);
        grid.map(|quad| quad.shape.frame.y).collect::<Vec<_>>()
    };
    let both = lines(true, r#""a", "b""#);
    assert_eq!(both.len(), 2);
    assert_eq!(lines(true, r#""a""#), both);
    assert_eq!(lines(true, r#""b""#), both);
    assert!(!lines(false, r#""b""#).is_empty());
}

#[test]
fn a_chart_scale_waits_one_frame_before_it_moves() {
    use loom_runtime::{page::{Page, Surface}, session::Event};
    let bytes = compiled(r#"
state high = false
on flip() { high = !high }
Chart(type: .step, series: [["id": "visits", "values": high ? [10, 11] : [2, 3]]], x: [1, 2]).fillWidth()
"#);
    let mut surface = Surface { viewport: Size { width: 200., height: 260. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let unit = |page: &Page<'_>| {
        let snap = page.snapshot().unwrap();
        let drawing = snap.display.drawing().unwrap();
        let chart = drawing.commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
        let plot = chart.stroke_chart(Frame { x: 0., y: 0., width: 200., height: 250. }, 1., false).unwrap().unwrap();
        let [first, .., last] = &plot.vertical[..] else { panic!() };
        ((first.0 - last.0) / (last.1.parse::<f64>().unwrap() - first.1.parse::<f64>().unwrap()) * 1e6).round()
    };
    let low = unit(&page);
    surface.now = 5.;
    page.step(&[Event::Handler("flip", &[])], &[], surface, &mut Room).unwrap();
    assert_eq!(unit(&page), low);
    assert!(page.motion_schedule().0);
    surface.now = 5.05;
    page.step(&[], &[], surface, &mut Room).unwrap();
    let moving = unit(&page);
    assert_ne!(moving, low);
    for _ in 0..40 {
        surface.now += 0.05;
        page.step(&[], &[], surface, &mut Room).unwrap();
    }
    let high = unit(&page);
    assert_ne!(high, moving);
    assert!(!page.motion_schedule().0);
    page.step(&[Event::Handler("flip", &[])], &[], surface, &mut Room).unwrap();
    assert_eq!(unit(&page), high);
    page.step(&[Event::Handler("flip", &[])], &[], surface, &mut Room).unwrap();
    assert_eq!(unit(&page), high);
    assert!(!page.motion_schedule().0);
}

#[test]
fn the_scale_of_a_line_and_an_area_chart_moves_when_the_values_change() {
    use loom_runtime::{page::{Page, Surface}, session::Event};
    for kind in ["line", "area"] {
        let bytes = compiled(&format!(r#"
state high = false
on flip() {{ high = !high }}
Chart(type: .{kind}, series: [["id": "visits", "values": high ? [10, 11, 13] : [2, 3, 2]]], x: [1, 2, 3]).fillWidth()
"#));
        let mut surface = Surface { viewport: Size { width: 200., height: 260. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let unit = |page: &Page<'_>| {
            let snap = page.snapshot().unwrap();
            let drawing = snap.display.drawing().unwrap();
            let chart = drawing.commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
            let plot = chart.stroke_chart(Frame { x: 0., y: 0., width: 200., height: 250. }, 1., false).unwrap().unwrap();
            let [first, .., last] = &plot.vertical[..] else { panic!() };
            ((first.0 - last.0) / (last.1.parse::<f64>().unwrap() - first.1.parse::<f64>().unwrap()) * 1e6).round()
        };
        let low = unit(&page);
        surface.now = 5.;
        page.step(&[Event::Handler("flip", &[])], &[], surface, &mut Room).unwrap();
        assert_eq!(unit(&page), low, "{kind}");
        assert!(page.motion_schedule().0, "{kind}");
        surface.now = 5.05;
        page.step(&[], &[], surface, &mut Room).unwrap();
        let moving = unit(&page);
        assert_ne!(moving, low, "{kind}");
        for _ in 0..40 {
            surface.now += 0.05;
            page.step(&[], &[], surface, &mut Room).unwrap();
        }
        let high = unit(&page);
        assert_ne!(high, moving, "{kind}");
        assert!(!page.motion_schedule().0, "{kind}");
    }
}

#[test]
fn a_hidden_series_narrows_in_its_own_colour_and_only_a_line_fades() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{page::{Page, Surface}, session::Event};
    let bounds = Frame { x: 0., y: 0., width: 240., height: 260. };
    let label = |text: &str, _, _| Ok(Label { block: 1, width: text.len() as f64 * 6., height: 12., ascent: 9. });
    for kind in ["bars", "stackedBars", "stackedArea", "percent", "line", "area", "step"] {
        let bytes = compiled(&format!(r##"
state all = true
on press() {{ all = !all }}
Chart(type: .{kind}, series: [
    ["id": "a", "color": "#ff0000", "values": [10, 40, 20]],
    ["id": "b", "color": "#0000ff", "values": [5, 15, 30]]
], x: [1704067200, 1704153600, 1704240000], visible: all ? ["a", "b"] : ["a"]).frame(width: 240, height: 260)
"##));
        let mut surface = Surface { viewport: Size { width: 240., height: 260. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let hidden = |page: &Page<'_>| {
            let snap = page.snapshot().unwrap();
            let commands = &snap.display.drawing().unwrap().commands;
            let chart = commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
            let drawing = StepFills::step_chart(&chart, &snap, bounds, label).unwrap().unwrap();
            let list = drawing.list();
            let (mut area, mut alphas) = (0., Vec::new());
            for quad in list.quads.iter().filter(|quad| quad.color >> 8 == 0x0000ff) {
                area += quad.shape.frame.width * quad.shape.frame.height;
                alphas.push(quad.color & 255);
            }
            for path in list.paths.iter().filter(|path| path.gradient.is_none() && path.color >> 8 == 0x0000ff) {
                let points = &list.coordinates[path.coordinates.start as usize..][..path.coordinates.count as usize];
                let points: Vec<_> = points.chunks_exact(2).map(|p| [f64::from(p[0]), f64::from(p[1])]).collect();
                let edges = points.iter().zip(points.iter().cycle().skip(1));
                area += edges.map(|(a, b)| (a[0] * b[1] - b[0] * a[1]) / 2.).sum::<f64>().abs();
                alphas.push(path.color & 255);
            }
            (area, alphas)
        };
        let (full, alphas) = hidden(&page);
        assert!(!alphas.is_empty() && alphas.iter().all(|&alpha| alpha == 255), "{kind}: {alphas:?}");
        surface.now = 5.;
        page.step(&[Event::Handler("press", &[])], &[], surface, &mut Room).unwrap();
        surface.now = 5.05;
        page.step(&[], &[], surface, &mut Room).unwrap();
        let (narrow, alphas) = hidden(&page);
        assert!(!alphas.is_empty(), "{kind}");
        if ["line", "area", "step"].contains(&kind) {
            assert!(alphas.iter().all(|&alpha| alpha == 104), "{kind}: {alphas:?}");
        } else {
            assert!(narrow > 0. && narrow < full * 0.8, "{kind}: {narrow} of {full}");
            assert!(alphas.iter().all(|&alpha| alpha == 255), "{kind}: {alphas:?}");
        }
        for _ in 0..40 {
            surface.now += 0.05;
            page.step(&[], &[], surface, &mut Room).unwrap();
        }
        let (gone, alphas) = hidden(&page);
        assert!(gone < 1e-3 || alphas.iter().all(|&alpha| alpha == 0), "{kind}: {gone} {alphas:?}");
        assert!(!page.motion_schedule().0, "{kind}");
    }
}

#[test]
fn a_returning_series_has_its_labels_and_dots_in_full_colour_at_once() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface}, session::Event,
    };
    let bytes = compiled(r##"
state all = false
on press() { all = !all }
Chart(type: .line, series: [
    ["id": "a", "color": "#ff0000", "values": [10, 40, 20]],
    ["id": "b", "color": "#0000ff", "values": [500, 1500, 3000]]
], x: [1704067200, 1704153600, 1704240000], visible: all ? ["a", "b"] : ["a"],
    options: ["dualAxis": true]).frame(width: 240, height: 260)
"##);
    let mut surface = Surface { viewport: Size { width: 240., height: 260. }, now: 1., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let point = Point { x: 120., y: 200. };
    let hover = TimedInput { time: 1., event: Input::Hover { point, leave_local: None, content_changed: false } };
    let tap = |_, _, _| Tap { local: point, window: point, modifiers: 0 };
    page.step_inputs(&[], &[hover], surface, &mut Room, tap).unwrap();
    let blue = |page: &Page<'_>| {
        let snap = page.snapshot().unwrap();
        let commands = &snap.display.drawing().unwrap().commands;
        let chart = commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
        let label = |text: &str, _, _| Ok(Label { block: 1, width: text.len() as f64 * 6., height: 12., ascent: 9. });
        let bounds = Frame { x: 0., y: 0., width: 240., height: 260. };
        let drawing = StepFills::step_chart(&chart, &snap, bounds, label).unwrap().unwrap();
        let list = drawing.list();
        let own = |colors: &mut dyn Iterator<Item = u32>| colors.filter(|c| c >> 8 == 0x0000ff).map(|c| c & 255).collect::<Vec<_>>();
        [
            own(&mut list.paths.iter().map(|path| path.color)),
            own(&mut list.text.iter().filter_map(|line| line.tint)),
            own(&mut list.quads.iter().filter(|quad| quad.border > 0.).map(|quad| quad.border_color)),
        ]
    };
    assert_eq!(blue(&page), [vec![], vec![], vec![]]);
    surface.now = 5.;
    page.step(&[Event::Handler("press", &[])], &[], surface, &mut Room).unwrap();
    surface.now = 5.05;
    page.step(&[], &[], surface, &mut Room).unwrap();
    assert_eq!(blue(&page), [vec![151], vec![255; 4], vec![255]]);
}

#[test]
fn page_motion_arrivals_go_once_to_the_host_when_the_document_has_no_handler() {
    use loom_runtime::{page::{Page, Surface}, session::Input};
    let bytes = compiled(r#"
import p2d
on launch() { p2d.glide("pawn", 60, 50, 0) }
Physics(gravity: [0, 0]) {
    Rect().frame(width: 10, height: 10).body(.kinematic).id("pawn")
}.frame(width: 100, height: 100)
"#);
    let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let start = page.snapshot().unwrap();
    let heard = [Input::Text("arrive")];
    assert!(start.display.drawing().unwrap().physics_events(&heard).is_empty());
    let args = [Input::Text("pawn"), Input::Int(60), Input::Int(50), Input::Int(0)];
    start.session.scene_call("p2d.glide", &args, true, |_, _| ()).unwrap();
    let frame = page.step(&[], &[], Surface { now: 0.03, resources: 1, ..surface }, &mut Room).unwrap();
    let scene = frame.display.drawing().unwrap();
    let events = scene.physics_events(&heard);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "arrive");
    assert_eq!(&*events[0].1[0], "pawn");
    assert!(scene.physics_events(&heard).is_empty());
}

#[test]
fn an_empty_physics_container_delivers_one_tick_per_host_frame() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled("Physics(gravity: [0, 0]) { Spacer() }.frame(width: 1, height: 1)");
    let surface = Surface { viewport: Size { width: 80., height: 80. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert_eq!(page.snapshot().unwrap().display.drawing().unwrap().take_physics_tick(), None);
    assert!(page.motion_schedule().0);
    for now in [0.02, 0.04, 0.06] {
        let snapshot = page.step(&[], &[], Surface { now, ..surface }, &mut Room).unwrap();
        let scene = snapshot.display.drawing().unwrap();
        assert_eq!(scene.take_physics_tick(), Some(0.02));
        assert_eq!(scene.take_physics_tick(), None);
    }
}

#[test]
fn a_page_burst_is_bounded_drawn_and_removed_from_the_physics_world() {
    use loom_runtime::{display::Step, page::{Page, Surface}, session::Input};
    let bytes = compiled(r#"
import p2d
on fire() { p2d.burst(50, 50, 12) }
Physics { Rect().frame(width: 8, height: 8) }.frame(width: 100, height: 100)
"#);
    let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let count = |frame: &loom_runtime::page::Snapshot<'_, '_>| frame.display.drawing().unwrap().commands.iter()
        .filter(|c| matches!(c.step, Step::Fill { shell, .. } if shell.frame.width == 2.)).count();
    let first = page.snapshot().unwrap();
    assert_eq!(count(&first), 0);
    first.session.scene_call("p2d.burst", &[Input::Int(50), Input::Int(50), Input::Int(12)], true, |_, _| ()).unwrap();
    let first = page.step(&[], &[], Surface { now: 0.01, resources: 1, ..surface }, &mut Room).unwrap();
    assert_eq!(count(&first), 12);
    for i in 1..=260 {
        page.step(&[], &[], Surface { now: 0.01 + i as f64 / 60., resources: 1, ..surface }, &mut Room).unwrap();
    }
    assert_eq!(count(&page.snapshot().unwrap()), 0);
}

#[test]
fn a_host_steps_the_same_world_it_can_pick_and_read() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r#"
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), gravity: [0,-10,0]) {
    Mesh(.box).body3d(.dynamic).id("body")
}.frame(width: 64, height: 64)
"#);
    let surface = Surface { viewport: Size { width: 64., height: 64. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let mut pictures = ScenePictures::default();
    let frame = page.snapshot().unwrap();
    pictures.prepare_frame(&frame, 1., true).unwrap();
    let s = frame.session;
    let (axes, paused) = s.scene_listener().unwrap();
    assert_eq!(axes[0], [0., 0., 10.]);
    assert_eq!(axes[1], [0., 0., -1.]);
    assert!(!paused);
    assert!(s.instances().iter().any(|e| s.sound_position(e.identity.0).is_some()));
    let center = [32., 32.];
    assert!(s.scene_pointer(center, 0).is_some());
    assert_eq!(s.scene_pointer(center, 2).unwrap().0, "body");
    assert!(s.scene_pointer(center, 0).is_some());
    assert_eq!(s.scene_pointer([48., 32.], 1), None);
    assert_eq!(s.scene_pointer(center, 2), None);
    assert_eq!(s.scene_fixed(0.), None);
    let now = 1. / 30.;
    let mut ticks = 0;
    while let Some(interval) = s.scene_fixed(now) {
        assert!(interval > 0.);
        ticks += 1;
        assert!(ticks <= 8);
    }
    assert!(ticks > 0);
    let frame = page.step(&[], &[], Surface { now, ..surface }, &mut Room).unwrap();
    assert!((frame.session.scene_clock(false).unwrap() - now).abs() < 0.0001);
}

#[test]
fn a_page_is_told_once_that_its_fixed_ticks_are_too_slow() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    let document = drawing_document(
        r#"
import g3d
state n = 0
state told = 0
state reason = ""
state limit = 0
state longest = 0
state frozen = false
state height = 2
on fixedTick(dt) { n += sum(map(range(200), i => sin(i))) * 0 + 1 }
on budget3d(message) { told += 1; reason = message }
on tick(dt) {
    let budget = g3d.tickBudget()
    limit = budget.budgetMs
    longest = budget.maxMs
    frozen = budget.frozen && budget.diagnostic == reason
    height = g3d.position("b")[1]
}
Scene3D(tickHz: 60, tickBudget: 0.0001, shadows: false) {
    Mesh(.plane).size([10, 1, 10]).body3d(.static)
    Mesh(.box).position([0, 2, 0]).body3d(.custom).id("b")
}.frame(width: 64, height: 64)
"#,
    );
    let surface = Surface {
        viewport: Size { width: 64., height: 64. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&document, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    let mut scenes = ScenePictures::default();
    scenes.prepare_frame(&page.snapshot().unwrap(), 1., true).unwrap();
    let mut run = |frames: std::ops::Range<u32>| {
        for step in frames {
            let surface = Surface { now: f64::from(step) / 60., ..surface };
            let frame = page.step(&[], &[], surface, &mut Lines).unwrap();
            scenes.prepare_frame(&frame, 1., true).unwrap();
        }
        let frame = page.snapshot().unwrap();
        let (state, values) = (frame.session.state(), frame.session.values());
        let loom_runtime::model::Value::String(reason) = state[2] else { panic!("{:?}", state[2]) };
        let number = |i: usize| values.double(state[i]).unwrap();
        assert!((number(3) - 0.0001).abs() < 1e-9 && number(4) > number(3));
        let reason = values.string(reason).unwrap().to_owned();
        (number(0), number(1), values.truth(state[5]).unwrap(), reason, number(6))
    };
    let (ticks, told, frozen, reason, _) = run(1..90);
    assert!(ticks > 30. && ticks <= 40., "{ticks}");
    assert_eq!((told, frozen), (1., true));
    assert!(reason.contains("over its 0.00 ms budget"), "{reason}");
    let (later, told, _, _, height) = run(90..120);
    assert_eq!((later, told), (ticks, 1.));
    assert!(height < 1., "{height}");
}

#[test]
fn a_scene_without_handlers_requests_only_its_moving_frames() {
    use loom_render::scene_pictures::ScenePictures;
    use loom_runtime::page::{Page, Surface};
    for paused in [false, true] {
        let bytes = compiled(&format!(r#"
Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), paused: {paused}) {{
    Emitter3D(image: "spark", rate: 20, life: 3, velocity: 1, size: 0.5, warmUp: 0.6)
}}.frame(width: 64, height: 64)
"#));
        let surface = Surface { viewport: Size { width: 64., height: 64. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut pictures = ScenePictures::default();
        let start = page.snapshot().unwrap();
        let revision = start.revision;
        pictures.prepare_with_sprites(&start, 1., true, |_, _| Ok(None), |name| {
            assert_eq!(name, "spark");
            loom_render::scene_pictures::PanelTexture::sprite(2, 2, vec![255; 16]).ok()
        }, |_| Ok(None)).unwrap();
        assert_eq!(pictures.images().len(), 1);
        assert_eq!(page.motion_schedule().0, !paused);
        let next = page.step(&[], &[], Surface { now: 0.1, ..surface }, &mut Room).unwrap();
        assert_eq!(next.revision != revision, !paused);
    }
}

#[test]
fn a_leaving_element_keeps_the_motion_that_was_under_way() {
    use loom_runtime::{
        display::{Slid, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state moved = false
ZStack(alignment: .topLeading) {
    if !moved || moved {
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rect().fill("#0000ff").frame(width: 10, height: 10)
            }.frame(width: 20, height: 20).margin(leading: moved ? 60 : 20).animation(duration: 1, curve: "linear")
            Rect().fill("#ff0000").frame(width: moved ? 80 : 40, height: 20).margin(top: 30).animation(duration: 1, curve: "linear")
        }.frame(width: 100, height: 60).transition("fade|fade")
    }
}.frame(width: 100, height: 60)
"##;
    let bytes = compiled(source);
    let mut surface = Surface { viewport: Size { width: 100., height: 60. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.snapshot().unwrap().display.drawing().unwrap().exits.slides.is_empty());
    surface.now = 1.;
    let moving = page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
    let scene = moving.display.drawing().unwrap();
    let source = &scene.exits.sources[0];
    let slides = &scene.exits.slides;
    let slid = |ink: usize| {
        let is_filled = |at: usize| matches!(scene.commands[at].step, Step::Fill { color, .. } if color[ink] == 1.);
        let (part, _) = slides.places(source.slides.clone()).find(|(_, at)| is_filled(*at)).unwrap();
        [1., 1.5, 3.].map(|now| slides.at(part, scene.exits.time, now)).map(|slid| Slid { radii: None, ..slid })
    };
    let still = Slid::default();
    let by = |x: f64| Slid { by: [x, 0.], ..still };
    let grown = |width: f64| Slid { growth: [width, 0.], ..still };
    assert_eq!(slid(2), [still, by(20.), by(40.)]);
    assert_eq!(slid(0), [still, grown(20.), grown(40.)]);
}

#[test]
fn a_box_in_a_turned_or_scaled_group_goes_on_in_the_direction_of_the_group() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let [moves, grows] = [".frame(width: 10, height: 10).offset(y: moved ? 40 : 0)", ".frame(width: 10, height: moved ? 20 : 10)"];
    for (change, look, by, growth) in [
        (moves, "", [0., 20.], [0.; 2]),
        (moves, ".rotation(180)", [0., -20.], [0.; 2]),
        (moves, ".rotation(90)", [-20., 0.], [0.; 2]),
        (moves, ".scale(0.5)", [0., 10.], [0.; 2]),
        (moves, ".scale(0.5).rotation(180)", [0., -10.], [0.; 2]),
        (grows, ".scale(0.5)", [0., -1.25], [0., 2.5]),
        (grows, ".scale(x: 0.5, y: 1)", [0., -2.5], [0., 5.]),
    ] {
        let bytes = compiled(&r##"
state moved = false
ZStack {
    if !moved || moved {
        ZStack {
            ZStack {
                Rect().fill("#0000ff")CHANGE.animation(duration: 1, curve: "linear")
            }.frame(width: 20, height: 20)LOOK
        }.frame(width: 100, height: 60).transition("fade|fade")
    }
}.frame(width: 100, height: 60)
"##.replace("CHANGE", change).replace("LOOK", look));
        let mut surface = Surface { viewport: Size { width: 100., height: 60. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        let moving = page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
        let scene = moving.display.drawing().unwrap();
        let slides = &scene.exits.slides;
        let is_box = |at: usize| matches!(scene.commands[at].step, Step::Fill { color, .. } if color[2] == 1.);
        let (part, _) = slides.places(scene.exits.sources[0].slides.clone()).find(|(_, at)| is_box(*at)).unwrap();
        let slid = slides.at(part, scene.exits.time, 1.5);
        let sides = slid.by.iter().chain(&slid.growth).zip(by.iter().chain(&growth));
        assert!(sides.into_iter().all(|(side, goal)| (side - goal).abs() < 1e-6), "{look}: {slid:?}");
    }
}

#[test]
fn a_new_scale_is_kept_if_its_parent_leaves_after_the_first_frame() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r##"
ZStack {
    Circle().frame(width: 20, height: 20).color("#63da6e").keyframes(scale: [0.5, 1], duration: 1, curve: "linear")
}.frame(width: 50, height: 50).transition("|fade/1/linear")
"##);
    let surface = Surface { viewport: Size { width: 50., height: 50. }, now: 1., ..Surface::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let sources = &snap.display.drawing().unwrap().exits.sources;
    let scales: Vec<_> = sources.iter().flat_map(|source| &source.scales).map(|(_, scale)| scale.sample(1.5)).collect();
    assert_eq!(scales, [Some((1.5, [25., 25.]))]);
}

#[test]
fn a_part_that_scales_or_turns_goes_on_around_its_own_point_while_its_view_leaves() {
    use loom_runtime::{
        display::{Affine, Step},
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let around = |x: f64, y: f64, t: Affine| Affine::moved(-x, -y).then(t).then(Affine::moved(x, y));
    let (smaller, turned) = (Affine::scaled(0.8, 0.8), Affine::turned(40f64.to_radians()));
    for (change, look, expected) in [
        (".scale(moved ? 0.5 : 1.5)", "", around(50., 30., smaller)),
        (".scale(moved ? 0.5 : 1.5).anchor(.topLeading)", "", around(45., 25., smaller)),
        (".scale(moved ? 0.5 : 1.5).offset(x: 10)", "", around(60., 30., smaller)),
        (".scale(moved ? 0.5 : 1.5)", ".offset(y: 10)", around(50., 40., smaller)),
        (".scale(moved ? 0.5 : 1.5)", ".rotation(90)", around(50., 30., smaller)),
        (".rotation(moved ? 160 : 0)", "", around(50., 30., turned)),
        (".rotation(moved ? 160 : 0)", ".scale(0.5)", around(50., 30., turned)),
        (".scale(moved ? 0.5 : 1.5).offset(x: moved ? 40 : 0)", "", around(60., 30., smaller).then(Affine::moved(10., 0.))),
    ] {
        let bytes = compiled(&r##"
state moved = false
ZStack {
    if !moved || moved {
        ZStack {
            ZStack {
                Rect().fill("#0000ff").frame(width: 10, height: 10)CHANGE.animation(duration: 1, curve: "linear")
            }.frame(width: 20, height: 20)LOOK
        }.frame(width: 100, height: 60).transition("fade|fade")
    }
}.frame(width: 100, height: 60)
"##.replace("CHANGE", change).replace("LOOK", look));
        let mut surface = Surface { viewport: Size { width: 100., height: 60. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
        surface.now = 1.25;
        let moving = page.step(&[], &[], surface, &mut Room).unwrap();
        let scene = moving.display.drawing().unwrap();
        let slides = &scene.exits.slides;
        let is_box = |at: usize| matches!(scene.commands[at].step, Step::Fill { color, .. } if color[2] == 1.);
        let (part, _) = slides.places(scene.exits.sources[0].slides.clone()).find(|(_, at)| is_box(*at)).unwrap();
        let slid = slides.at(part, scene.exits.time, 1.5);
        let whole = Affine::moved(slid.by[0], slid.by[1]).then(slid.turn.unwrap());
        let sides = |t: Affine| [t.a, t.b, t.c, t.d, t.tx, t.ty];
        assert!(sides(whole).iter().zip(sides(expected)).all(|(side, goal)| (side - goal).abs() < 1e-6), "{change} {look}: {whole:?} {expected:?}");
    }
}

fn leaving(view: &str, surface: loom_runtime::page::Surface, check: impl FnOnce(&loom_runtime::display::Scene)) {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(&r##"
ZStack {
    if true {
        VIEW.transition("fade|fade")
    }
}.frame(width: 100, height: 60)
"##.replace("VIEW", view));
    let surface = Surface { viewport: Size { width: 100., height: 60. }, ..surface };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let moving = page.step(&[], &[], Surface { now: 1.25, ..surface }, &mut Room).unwrap();
    check(moving.display.drawing().unwrap());
}

#[test]
fn opacity_keyframes_return_to_the_views_opacity_during_an_exit() {
    let path = "Path(\"M2 5H18\").contentMode(\"original\").border(\"#ffffff\", 2).frame(width: 20, height: 10)";
    let rect = "Rect().fill(\"#ffffff\").frame(width: 20, height: 10)";
    let group = format!("ZStack {{ {path} }}");
    for (part, base) in [(rect, 0.), (path, 0.5), (group.as_str(), 1.)] {
        let keys = "opacity: [1, 0], duration: 1, delay: 0.75, since: 0, curve: \"linear\"";
        leaving(&format!("ZStack {{ {part}.opacity({base}).keyframes({keys}) }}.frame(width: 100, height: 60)"), Default::default(), |scene| {
            let source = &scene.exits.sources[0];
            let fades: Vec<_> = source.fades.iter().chain(&scene.exits.fades).map(|(_, fade)| {
                [1.25, 1.5, 1.875].map(|time| fade.factor(time))
            }).collect();
            assert_eq!(fades, [[1., 0.5, base * 2.]], "{part}");
        });
    }
}

#[test]
fn a_group_can_start_fading_after_its_parent_leaves() {
    let group = "ZStack { Rect().fill(\"#ffffff\").frame(width: 20, height: 10) }";
    for look in ["", ".blur(1)", ".blend(\"multiply\")"] {
        let view = format!("ZStack {{ {group}{look}.keyframes(opacity: [1, 0], duration: 1, delay: 1.5, curve: \"linear\") }}.frame(width: 100, height: 60)");
        leaving(&view, Default::default(), |scene| {
            let source = &scene.exits.sources[0];
            let fades: Vec<_> = source.fades.iter().chain(&scene.exits.fades).map(|(_, fade)| fade.factor(1.75)).collect();
            assert_eq!(fades, [0.75], "{look}");
        });
    }
}

#[test]
fn a_group_that_has_just_appeared_keeps_its_opacity_once() {
    use loom_runtime::{page::{Page, Surface}, session::Event};
    let bytes = compiled(r##"
state visible = false
on show() { visible = true }
ZStack {
    if visible {
        ZStack { Rect().fill("#ffffff").frame(width: 20, height: 10) }
            .keyframes(opacity: [0.5, 0], duration: 1).transition("fade|fade").animation(0.4)
    }
}.frame(width: 100, height: 60)
"##);
    let surface = Surface { viewport: Size { width: 100., height: 60. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let shown = page.step(&[Event::Handler("show", &[])], &[], Surface { now: 0.3, ..surface }, &mut Room).unwrap();
    let exits = &shown.display.drawing().unwrap().exits;
    assert!(exits.sources[0].is_unseen);
    assert_eq!(exits.sources[0].fades.len(), 1);
    assert!(exits.fades.is_empty());
}

#[test]
fn keyframes_of_a_part_go_on_while_its_view_leaves() {
    use loom_runtime::display::{Affine, Step};
    let around = |x: f64, y: f64, t: Affine| Affine::moved(-x, -y).then(t).then(Affine::moved(x, y));
    let (larger, turned) = (Affine::scaled(1.2, 1.2), Affine::turned(20f64.to_radians()));
    for (keys, look, expected, growth) in [
        ("x: [0, 40]", "", Affine::moved(5., 0.), [0.; 2]),
        ("y: [0, -40]", "", Affine::moved(0., -5.), [0.; 2]),
        ("x: [0, 40]", ".rotation(90)", Affine::moved(0., 5.), [0.; 2]),
        ("x: [0, 40]", ".scale(0.5)", Affine::moved(2.5, 0.), [0.; 2]),
        ("scale: [0, 1]", "", around(50., 30., larger), [0.; 2]),
        ("scale: [0, 1]", ".rotation(90)", around(50., 30., larger), [0.; 2]),
        ("scale: [1, 1, 0], times: [0, 0.625, 1]", ".offset(y: 10)", around(50., 40., Affine::scaled(2. / 3., 2. / 3.)), [0.; 2]),
        ("scaleX: [0, 1]", "", around(50., 30., Affine::scaled(1.2, 1.)), [0.; 2]),
        ("scaleY: [0, 1]", ".rotation(90)", around(50., 30., Affine::scaled(1.2, 1.)), [0.; 2]),
        ("rotation: [0, 160]", "", around(50., 30., turned), [0.; 2]),
        ("rotation: [0, 160]", ".scale(0.5)", around(50., 30., turned), [0.; 2]),
        ("rotation: [0, 160], x: [0, 40]", "", around(75., 30., turned).then(Affine::moved(5., 0.)), [0.; 2]),
        ("width: [0, 20]", "", Affine::moved(0., 0.), [2.5, 0.]),
        ("height: [0, 20]", ".scale(0.5)", Affine::moved(0., 0.), [0., 1.25]),
        ("x: [0, 40], delay: 0.5", "", Affine::moved(5., 0.), [0.; 2]),
        ("x: [0, 40], delay: 1.3", "", Affine::moved(4., 0.), [0.; 2]),
        ("x: [0, 40], repeat: false, duration: 1.4", "", Affine::moved(-50. / 1.4, 0.), [0.; 2]),
    ] {
        let looped = if keys.contains("repeat") { "" } else { ", duration: 2, repeat: true" };
        let part = format!("Rect().fill(\"#0000ff\").frame(width: 10, height: 10).keyframes({keys}{looped}, curve: \"linear\")");
        leaving(&format!("ZStack {{ ZStack {{ {part} }}.frame(width: 20, height: 20){look} }}.frame(width: 100, height: 60)"), Default::default(), |scene| {
            let slides = &scene.exits.slides;
            let is_box = |at: usize| matches!(scene.commands[at].step, Step::Fill { color, .. } if color[2] == 1.);
            let (part, _) = slides.places(scene.exits.sources[0].slides.clone()).find(|(_, at)| is_box(*at)).unwrap_or_else(|| panic!("{keys} {look}"));
            let slid = slides.at(part, scene.exits.time, 1.5);
            let whole = Affine::moved(slid.by[0], slid.by[1]).then(slid.turn.unwrap_or(Affine::moved(0., 0.)));
            let sides = |t: Affine| [t.a, t.b, t.c, t.d, t.tx, t.ty];
            assert!(sides(whole).iter().zip(sides(expected)).all(|(side, goal)| (side - goal).abs() < 1e-6), "{keys} {look}: {whole:?} {expected:?}");
            assert!(slid.growth.iter().zip(growth).all(|(side, goal)| (side - goal).abs() < 1e-6), "{keys} {look}: {:?}", slid.growth);
        });
    }
}

#[test]
fn keyframes_of_a_corner_a_line_and_a_shadow_go_on_while_their_view_leaves() {
    let line = "Path(\"M0 0H20\").contentMode(\"original\").border(\"#0000ff\", 2, dash: [4, 4]).stroke(start: 0.1, end: 0.5).frame(width: 20, height: 10)";
    let card = "Rect().fill(\"#0000ff\").frame(width: 20, height: 20).shadow(radius: 3, color: \"#ff0000\")";
    for (part, radius, trim, shade) in [
        (format!("{card}.keyframes(cornerRadius: [0, 8], "), Some([5., 6.]), None, None),
        (format!("{card}.keyframes(shadowOpacity: [0, 1], "), None, None, Some(1.2)),
        (format!("{line}.keyframes(strokeEnd: [0, 1], "), None, Some(([0.1, 0.75], 0., None)), None),
        (format!("{line}.keyframes(strokeStart: [0, 0.5], strokeEnd: [0.5, 1], "), None, Some(([0.375, 0.875], 0., None)), None),
        (format!("{line}.keyframes(lineDashPhase: [0, 8], "), None, Some(([0.1, 0.5], 6., None)), None),
        (format!("{line}.keyframes(lineWidth: [1, 9], strokeEnd: [0, 1], lineDashPhase: [0, 8], "), None, Some(([0.1, 0.75], 6., Some(7.))), None),
    ] {
        leaving(&format!("ZStack {{ {part}duration: 2, repeat: true, curve: \"linear\") }}.frame(width: 100, height: 60)"), Default::default(), |scene| {
            let (slides, since) = (&scene.exits.slides, scene.exits.time);
            let (at, _) = slides.places(scene.exits.sources[0].slides.clone()).next().unwrap();
            let slid = slides.at(at, since, 1.5);
            assert_eq!(slid.radii.map(|radii| radii.map(|corners| corners[0])), Some(radius.unwrap_or([0.; 2])), "{part}");
            assert_eq!((slides.line(at, 1.5), slides.shade(at, since, 1.5), slides.has_lines()), (trim, shade, trim.is_some()), "{part}");
        });
    }
}

#[test]
fn the_width_of_a_leaving_line_returns_to_its_border_when_the_keyframes_end() {
    let line = "Path(\"M0 5H20\").contentMode(\"original\").border(\"#0000ff\", 2).frame(width: 20, height: 10)";
    let keys = "lineWidth: [6, 0, 6], times: [0, 0.75, 1], duration: 2, curve: \"linear\"";
    leaving(&format!("ZStack {{ {line}.keyframes({keys}) }}.frame(width: 100, height: 60)"), Default::default(), |scene| {
        let slides = &scene.exits.slides;
        assert!(slides.has_lines());
        let (part, _) = slides.places(scene.exits.sources[0].slides.clone()).next().unwrap();
        for (now, width) in [(1.25, 1.), (1.5, 0.), (1.75, 3.), (2.1, 2.)] {
            assert_eq!(slides.line(part, now), Some(([0., 1.], 0., Some(width))), "{now}");
        }
    });
}

#[test]
fn a_line_can_grow_from_zero_after_its_parent_leaves() {
    use loom_runtime::display::Step;
    let path = r##"Path("M0 5H20").border("#0000ff", 2).frame(width: 20, height: 10)"##;
    let keys = r#"lineWidth: [0, 0, 4], times: [0, 0.75, 1], duration: 2, curve: "linear""#;
    leaving(&format!("ZStack {{ {path}.keyframes({keys}) }}"), Default::default(), |scene| {
        let slides = &scene.exits.slides;
        let (part, at) = slides.places(scene.exits.sources[0].slides.clone()).next().unwrap();
        let Step::Path { stroke: Some(stroke), .. } = scene.commands[at].step else { panic!("missing stroke") };
        assert_eq!(stroke.width, 0.);
        assert_eq!(slides.line(part, 1.75), Some(([0., 1.], 0., Some(2.))));
    });
}

#[test]
fn a_stroke_keeps_changing_its_path_while_its_parent_leaves() {
    let path = r##"Path("M0 3H20").contentMode("original").border("#ffffff", 2).frame(width: 40, height: 20)"##;
    let keys = r#"path: ["M2 5H18", "M2 13H34"], duration: 2, curve: "linear""#;
    leaving(&format!("ZStack {{ {path}.keyframes({keys}) }}"), Default::default(), |scene| {
        let slides = &scene.exits.slides;
        assert!(slides.has_lines());
        let (part, _) = slides.places(scene.exits.sources[0].slides.clone()).next().unwrap();
        assert!(slides.line(part, 1.5).is_some());
        let points = |now| slides.line_path(part, now).unwrap().into_owned().points;
        assert_eq!(points(1.25), [[2., 10.], [28., 10.]]);
        assert_eq!(points(1.5), [[2., 11.], [30., 11.]]);
        assert_eq!(points(2.1), [[0., 3.], [20., 3.]]);
    });
}

#[test]
fn a_delayed_discrete_path_keeps_time_with_the_rest_of_its_stroke() {
    let path = r##"Path("M0 3H20").border("#ffffff", 2).dash([4, 3]).frame(width: 40, height: 20)"##;
    let keys = r#"path: ["M2 5H18", "M2 15Q20 3 38 15"], strokeEnd: [0.5, 1], lineDashPhase: [0, 8], delay: 1.5, duration: 1, curve: "linear""#;
    leaving(&format!("ZStack {{ {path}.keyframes({keys}) }}"), Default::default(), |scene| {
        let slides = &scene.exits.slides;
        let (part, _) = slides.places(scene.exits.sources[0].slides.clone()).next().unwrap();
        let points = |now| slides.line_path(part, now).unwrap().into_owned().points;
        assert_eq!(points(1.25), [[2., 5.], [18., 5.]]);
        assert_eq!(points(2.25), [[2., 15.], [20., 3.], [38., 15.]]);
        let (trim, phase, ..) = slides.line(part, 2.25).unwrap();
        assert_eq!((trim, phase), ([0., 0.875], 6.));
        assert_eq!(points(2.75), [[0., 3.], [20., 3.]]);
    });
}

#[test]
fn only_a_running_path_with_a_stroke_needs_line_geometry_on_exit() {
    let path = r#"Path("M0 3H20").frame(width: 40, height: 20)"#;
    let stroke = r##".border("#ffffff", 2)"##;
    for (look, keys) in [
        (stroke, "duration: 1)"),
        (stroke, "duration: 2).scrub(by: 0.5)"),
        (r##".fill("#ffffff")"##, "x: [0, 10], duration: 2)"),
    ] {
        let view = format!(r#"ZStack {{ {path}{look}.keyframes(path: ["M2 5H18", "M2 13H34"], {keys} }}"#);
        leaving(&view, Default::default(), |scene| assert!(!scene.exits.slides.has_lines(), "{view}"));
    }
}

#[test]
fn a_view_that_leaves_carries_its_own_keyframes_into_its_exit() {
    let place = Frame { x: 40., y: 20., width: 20., height: 20. };
    for (keys, scales, expected) in [
        ("x: [0, 40]", false, Frame { x: 45., ..place }),
        ("width: [0, 20]", false, Frame { width: 22.5, ..place }),
        ("scale: [0, 1]", true, place),
        ("scaleX: [0, 1]", false, place),
    ] {
        leaving(&format!("Rect().fill(\"#0000ff\").frame(width: 20, height: 20).keyframes({keys}, duration: 2, repeat: true, curve: \"linear\")"), Default::default(), |scene| {
            let slides = &scene.exits.slides;
            let part = scene.exits.sources[0].slides.start;
            assert_eq!((slides.owner_scales(part), slides.scales(part)), (scales, scales), "{keys}");
            assert_eq!(slides.owner_frame(part, place, scene.exits.time, 1.5), expected, "{keys}");
        });
    }
}

#[test]
fn only_keyframes_that_run_go_on_while_their_view_leaves() {
    use loom_runtime::page::Surface;
    let part = "Rect().fill(\"#0000ff\").frame(width: 10, height: 10)";
    let keys = "keyframes(x: [0, 40], duration: 2, repeat: true, curve: \"linear\")";
    for (inner, reduces_motion, goes_on) in [
        (format!("{part}.{keys}"), false, true),
        (format!("{part}.{keys}"), true, false),
        (part.into(), false, false),
        (format!("{part}.keyframes(x: [0, 40], duration: 1, curve: \"linear\")"), false, false),
        (format!("{part}.keyframes(x: [7, 7], duration: 2, repeat: true)"), false, false),
        (format!("{part}.keyframes(opacity: [0, 1], duration: 2, repeat: true)"), false, false),
        (format!("ZStack {{ {part}.{keys} }}.frame(width: 10, height: 10).speed(0)"), false, false),
        (format!("ZStack {{ {part}.{keys} }}.frame(width: 10, height: 10).replicate(count: 3, x: 12, delay: 0.1)"), false, false),
    ] {
        leaving(&format!("ZStack {{ {inner} }}.frame(width: 100, height: 60)"), Surface { reduces_motion, ..Default::default() }, |scene| {
            let slides = &scene.exits.slides;
            let mut parts = scene.exits.sources.iter().flat_map(|source| slides.places(source.slides.clone()));
            let moves = parts.any(|(part, _)| slides.at(part, scene.exits.time, 1.5).by != [0.; 2]);
            assert_eq!(moves, goes_on, "{inner} {reduces_motion}");
        });
    }
}

#[test]
fn the_shadow_of_a_child_keeps_moving_while_its_parent_leaves() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = compiled(r##"
state moved = false
ZStack {
    if !moved || moved {
        ZStack {
            Rect().fill("#ff0000").frame(width: 20, height: 20)
                .shadow(radius: 3, x: moved ? 12 : -4, y: moved ? -6 : 2, color: "#ffffff")
                .animation(duration: 1, curve: "linear")
        }.frame(width: 100, height: 60).transition("fade|fade")
    }
}.frame(width: 100, height: 60)
"##);
    let mut surface = Surface { viewport: Size { width: 100., height: 60. }, now: 0., ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    surface.now = 1.;
    page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
    surface.now = 1.25;
    let moving = page.step(&[], &[], surface, &mut Room).unwrap();
    let scene = moving.display.drawing().unwrap();
    let slides = &scene.exits.slides;
    let source = &scene.exits.sources[0];
    let shadow = scene.commands.iter().position(|c| matches!(c.step, Step::Shadow { offset: [0., 0.], .. })).unwrap();
    let part = slides.find(source.slides.clone(), shadow).expect("a moving shadow");
    assert_eq!(slides.shadow_offset(part, 1.5), Some([4., -2.]));
    assert_eq!(slides.shadow_offset(part, 2.), Some([12., -6.]));
    for (other, _) in slides.places(source.slides.clone()).filter(|(index, _)| *index != part) {
        assert_eq!(slides.shadow_offset(other, 1.5), None);
        assert_eq!(slides.at(other, scene.exits.time, 1.5).by, [0.; 2]);
    }
}

#[test]
fn a_border_goes_on_to_its_new_width_and_color_while_its_view_leaves() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    for (change, look, growth, green) in [
        (".border(\"#0000ff\", moved ? 8 : 2)", "", 1.5, None),
        (".border(\"#0000ff\", moved ? 8 : 2)", ".scale(0.5)", 0.75, None),
        (".border(\"#0000ff\", moved ? 2 : 8).scale(2)", "", -3., None),
        (".border(moved ? \"#00ff00\" : \"#0000ff\", 4)", "", 0., Some(0.5)),
        (".border(moved ? \"#00ff0080\" : \"#0000ff80\", 4)", ".offset(y: 5)", 0., Some(0.5)),
    ] {
        let bytes = compiled(&r##"
state moved = false
ZStack {
    if !moved || moved {
        ZStack {
            ZStack {
                Rect().fill("#ff0000").frame(width: 20, height: 20)CHANGE.animation(duration: 1, curve: "linear")
            }.frame(width: 20, height: 20)LOOK
        }.frame(width: 100, height: 60).transition("fade|fade")
    }
}.frame(width: 100, height: 60)
"##.replace("CHANGE", change).replace("LOOK", look));
        let mut surface = Surface { viewport: Size { width: 100., height: 60. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
        surface.now = 1.25;
        let moving = page.step(&[], &[], surface, &mut Room).unwrap();
        let scene = moving.display.drawing().unwrap();
        let slides = &scene.exits.slides;
        let mut parts = slides.places(scene.exits.sources[0].slides.clone());
        let (part, _) = parts.find(|(_, at)| matches!(scene.commands[*at].step, Step::Border { .. })).unwrap();
        let edge = slides.at(part, scene.exits.time, 1.5).edge.unwrap();
        assert!((edge.growth - growth).abs() < 1e-6, "{change} {look}: {edge:?}");
        let color = edge.color(1.);
        assert_eq!(color.is_some(), green.is_some(), "{change} {look}: {edge:?}");
        if let (Some([_, shown, _, alpha]), Some(green)) = (color, green) {
            assert!((shown - green).abs() < 0.2 && (alpha - 1.).abs() < 0.01, "{change} {look}: {edge:?}");
        }
    }
}

#[test]
fn the_sides_of_a_border_keep_their_width_while_a_leaving_element_changes_its_size() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let (wide, low, both) = ([80, 40], [40, 20], [80, 20]);
    let wider: &[_] = &[[0., 0., 20., 0.]];
    for (sides, old, new, clip, time, pieces, expected) in [
        ("leading: 4, bottom: 6", [40, 40], both, "", 1.5, 1, &[[0., -10., 20., 0.], [0., 0., 0., -10.]][..]),
        ("leading: 4, bottom: 6", [40, 40], both, ".clip()", 1.5, 2, &[[0., -10., 20., 0.], [0., 0., 0., -10.]]),
        ("leading: 4", [40, 40], wide, "", 1.5, 1, &[[0.; 4]]),
        ("trailing: 4", [40, 40], wide, "", 1.5, 1, &[[20., 0., 0., 0.]]),
        ("top: 6", [40, 40], wide, "", 1.5, 1, wider),
        ("bottom: 6", [40, 40], wide, "", 1.5, 1, wider),
        ("leading: 4", [40, 40], low, "", 1.5, 1, &[[0., 0., 0., -10.]]),
        ("trailing: 4", [40, 40], low, "", 1.5, 1, &[[0., 0., 0., -10.]]),
        ("top: 6", [40, 40], low, "", 1.5, 1, &[[0.; 4]]),
        ("bottom: 6", [40, 40], low, "", 1.5, 1, &[[0., -10., 0., 0.]]),
        ("top: 6, leading: 4", [40, 40], wide, "", 1.5, 1, &[[0., 0., 20., 0.], [0.; 4]]),
        ("bottom: 6", [40, 6], [40, 40], "", 1.5, 1, &[[0., 17., 0., 0.]]),
        ("top: 6", [40, 6], [40, 40], "", 1.5, 1, &[[0.; 4]]),
        ("leading: 4", [4, 40], wide, "", 1.5, 1, &[[0.; 4]]),
        ("top: 6", [40, 40], [40, 0], "", 2.5, 1, &[[0., 0., 0., -6.]]),
        ("leading: 4", [40, 40], [0, 40], "", 2.5, 1, &[[0., 0., -4., 0.]]),
        ("top: 6, bottom: 6", [40, 40], [40, 6], "", 2.5, 1, &[[0.; 4], [0., -28., 0., -6.]]),
        ("top: 6, bottom: 6", [40, 40], [40, 6], ".clip()", 2.5, 2, &[[0.; 4], [0., -28., 0., -6.]]),
        ("leading: 4, trailing: 4", [40, 40], [4, 40], "", 2.5, 1, &[[0.; 4], [-32., 0., -4., 0.]]),
        ("top: 6, bottom: 6, leading: 4", [40, 40], [40, 0], "", 2.5, 1, &[[0., 0., 0., -6.], [0., -34., 0., -6.], [0., -6., 0., -28.]]),
    ] {
        let case = format!("{sides} {old:?} {new:?}{clip} at {time}");
        let source = format!(r##"
state moved = false
ZStack(alignment: .topLeading) {{
    if !moved || moved {{
        Rect().background("#0000ff").border("#ff0000", {sides}).frame(width: moved ? {} : {}, height: moved ? {} : {}).animation(duration: 1, curve: "linear").transition("fade|fade")
    }}
}}.frame(width: 100, height: 60){clip}
"##, new[0], old[0], new[1], old[1]);
        let bytes = compiled(&source);
        let mut surface = Surface { viewport: Size { width: 100., height: 60. }, now: 0., ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        surface.now = 1.;
        let moving = page.step(&[Event::Set(SlotId(0), Input::Bool(true))], &[], surface, &mut Room).unwrap();
        let scene = moving.display.drawing().unwrap();
        let slides = &scene.exits.slides;
        let red = |at: usize| {
            matches!(scene.commands[at].step, Step::Fill { color, .. } | Step::Path { fill: Some(color), .. } if color[0] == 1.)
        };
        let places = slides.places(scene.exits.sources[0].slides.clone());
        let slid = |(part, at)| (red(at), slides.at(part, scene.exits.time, time));
        let (borders, views): (Vec<_>, Vec<_>) = places.map(slid).partition(|&(is_border, _)| is_border);
        let [x, y] = views[0].1.by;
        assert_eq!(views[0].1.growth, std::array::from_fn(|at| f64::from(new[at] - old[at]) * f64::min(time - 1., 1.)), "{case}");
        let sides: Vec<_> = borders.iter().flat_map(|(_, slid)| match slid.sides {
            Some(sides) => (0..4).filter_map(|side| sides.get(side)).collect(),
            None => vec![[slid.by[0] - x, slid.by[1] - y, slid.growth[0], slid.growth[1]]],
        }).collect();
        assert_eq!((borders.len(), &sides[..]), (pieces, expected), "{case}");
        for sides in borders.iter().filter_map(|(_, slid)| slid.sides) {
            assert_eq!(sides.scaled([0.5; 2]).get(0), Some(expected[0].map(|change| change / 2.)), "{case}");
        }
    }
}

#[test]
fn fire_timer_markers_on_change_and_infinite_deadline_match_swift() {
    use loom_runtime::{
        display::Step,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let bytes = compiled(
        r##"
state deadline = 0.0
state sparks = true
state events = ""
FireTimer(deadline: deadline, timeout: 10.0, sparksWhilePaused: sparks)
    .color("#ff6600")
    .frame(width: 40, height: 40)
    .onChange { events = events + (events == "" ? "" : ",") + newValue }
"##,
    );
    let surface = Surface {
        viewport: Size { width: 40., height: 40. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let read_events = |page: &Page<'_>| -> String {
        let snap = page.snapshot().unwrap();
        let val = snap.session.state()[2];
        snap.session.values().text(val).unwrap().to_owned()
    };
    let fills = |page: &Page<'_>| -> usize {
        page.snapshot()
            .unwrap()
            .display
            .drawing()
            .unwrap()
            .commands
            .iter()
            .filter(|c| matches!(c.step, Step::Fill { .. }))
            .count()
    };

    let deadline_slot = SlotId(0);
    page.set_timer_wall(Some(102.0));
    page.step(
        &[Event::Set(deadline_slot, Input::Double(110.0))],
        &[],
        Surface { now: 1.0, ..surface },
        &mut Room,
    )
    .unwrap();
    assert!(fills(&page) >= 1);
    assert_eq!(read_events(&page), "");

    page.set_timer_wall(Some(105.0));
    page.step(&[], &[], Surface { now: 4.0, ..surface }, &mut Room).unwrap();
    assert_eq!(read_events(&page), "half");

    page.set_timer_wall(Some(106.0));
    page.step(&[], &[], Surface { now: 5.0, ..surface }, &mut Room).unwrap();
    assert_eq!(read_events(&page), "half");

    page.set_timer_wall(Some(110.5));
    page.step(&[], &[], Surface { now: 9.5, ..surface }, &mut Room).unwrap();
    assert_eq!(read_events(&page), "half,timeout");

    page.set_timer_wall(Some(111.0));
    page.step(&[], &[], Surface { now: 10.0, ..surface }, &mut Room).unwrap();
    assert_eq!(read_events(&page), "half,timeout");

    page.step(
        &[Event::Set(deadline_slot, Input::Double(f64::INFINITY))],
        &[],
        Surface { now: 11.0, ..surface },
        &mut Room,
    )
    .unwrap();
    assert_eq!(fills(&page), 0);
    let paths = page
        .snapshot()
        .unwrap()
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .filter(|c| matches!(c.step, Step::Path { .. }))
        .count();
    assert_eq!(paths, 1);
    assert!(!page.motion_schedule().0);
    assert!(page.motion_schedule().1.is_infinite());
}

#[test]
fn a_text_finds_the_view_around_it_that_hears_its_actions() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(
        r#"
state heard = 0
VStack {
    VStack { VStack { Text("leaf").id("leaf") } }.onTextAction { heard = heard + 1 }.id("root")
    Text("other").id("other")
}
"#,
    );
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface::default(), &mut Room).unwrap();
    let [root, leaf, other] = ["root", "leaf", "other"].map(|id| {
        let instance = page.named_instance(id).unwrap();
        page.session().instances()[instance as usize].identity
    });
    let found = page.text_action_handler(leaf).unwrap().unwrap();
    assert_eq!(found.owner, root);
    assert_eq!(page.text_action_handler(root).unwrap(), Some(found));
    assert_eq!(page.text_action_handler(other).unwrap(), None);
}

#[test]
fn text_action_ancestor_lookup_disabled_hit_through_clip_zindex_and_transform() {
    use loom_runtime::{
        controls::{Point, text_actions::TextActionHit},
        page::{Page, Surface},
    };
    let surface = Surface {
        viewport: Size {
            width: 300.,
            height: 200.,
        },
        ..Surface::default()
    };

    let plain_bytes = compiled(r#"Text("no handler").frame(width: 100, height: 20)"#);
    let mut plain = Page::open_bytes(&plain_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(!plain.has_text_action().unwrap());
    assert_eq!(plain.text_action_target_at(Point { x: 10., y: 10. }).unwrap(), None);

    let source = r##"
state outerCount = 0
state innerCount = 0
ZStack(alignment: .topLeading) {
    Text("outer").frame(width: 80, height: 20).offset(x: 10, y: 10)
    Text("disabled").frame(width: 80, height: 20).offset(x: 10, y: 40).disabled(true)
    ZStack(alignment: .topLeading) {
        Text("inner").frame(width: 80, height: 20)
    }.frame(width: 80, height: 20).offset(x: 10, y: 70).onTextAction { innerCount = innerCount + 1 }
    Text("under").frame(width: 80, height: 20).offset(x: 110, y: 10).zIndex(1)
    Text("top").frame(width: 80, height: 20).offset(x: 110, y: 10).zIndex(2).hitThrough(true)
    Text("low").frame(width: 80, height: 20).offset(x: 110, y: 40).zIndex(1)
    Text("high").frame(width: 80, height: 20).offset(x: 110, y: 40).zIndex(5)
    ZStack(alignment: .topLeading) {
        Text("clipped").frame(width: 60, height: 20).offset(x: 100, y: 0)
    }.frame(width: 40, height: 20).offset(x: 10, y: 120).clip()
    Text("outside").frame(width: 80, height: 20).offset(x: 10, y: 160)
}.frame(width: 300, height: 200).onTextAction { outerCount = outerCount + 1 }
"##;
    let bytes = compiled(source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.has_text_action().unwrap());

    let outer = page.text_action_target_at(Point { x: 20., y: 20. }).unwrap().unwrap();
    assert_eq!(page.text_action_target_at(Point { x: 2., y: 2. }).unwrap(), None);
    let outer_handler = page.text_action_handler(outer.target).unwrap().unwrap();
    assert_eq!(outer_handler.owner, outer.owner);
    assert_eq!(outer_handler.action, outer.action);

    assert_eq!(page.text_action_target_at(Point { x: 20., y: 50. }).unwrap(), None);
    let disabled_id = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .zip(page.snapshot().unwrap().layout.layout.tree.nodes.iter())
        .find(|(_, node)| node.frame.y == 0. && node.frame.width == 80.)
        .map(|(inst, _)| inst.identity);
    assert!(disabled_id.is_some());

    let inner = page.text_action_target_at(Point { x: 20., y: 80. }).unwrap().unwrap();
    assert_ne!(inner.owner, outer.owner);
    let inner_handler = page.text_action_handler(inner.target).unwrap().unwrap();
    assert_eq!(inner_handler.owner, inner.owner);

    let through = page.text_action_target_at(Point { x: 120., y: 20. }).unwrap().unwrap();
    assert_eq!(through.owner, outer.owner);
    assert_ne!(through.target, outer.target);
    let z_top = page.text_action_target_at(Point { x: 120., y: 50. }).unwrap().unwrap();
    assert_ne!(z_top.target, through.target);

    assert_eq!(page.text_action_target_at(Point { x: 120., y: 130. }).unwrap(), None);

    let disabled_bytes = compiled(
        r#"
state count = 0
VStack {
    Text("off").frame(width: 80, height: 20).disabled(true)
}.frame(width: 100, height: 40).onTextAction { count = count + 1 }
"#,
    );
    let mut disabled_page =
        Page::open_bytes(&disabled_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let off_id = disabled_page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .last()
        .unwrap()
        .identity;
    assert_eq!(
        disabled_page.text_action_target_at(Point { x: 10., y: 10. }).unwrap(),
        None
    );
    let off_hit = TextActionHit::new(off_id, 0, "mention");
    assert!(!disabled_page.perform_text_action(&off_hit, "tap", &mut Room).unwrap());
    let snap = disabled_page.snapshot().unwrap();
    assert_eq!(snap.session.values().double(snap.session.state()[0]), Some(0.));
}

#[test]
fn text_action_perform_tap_menu_hover_sequence_and_reveal_spoiler() {
    use loom_runtime::{
        controls::{
            Point,
            text_actions::{TextActionHit, TextActionValue},
        },
        model::Value,
        page::{Page, Surface},
    };
    let source = r##"
state count = 0
state log = ""
state lastPhase = ""
state lastId = ""
state lastPayload = 0
state lastRect = []
ZStack(alignment: .topLeading) {
    Text("Ping @alex").frame(width: 200, height: 24).offset(x: 10, y: 10)
}.frame(width: 240, height: 60).onTextAction {
    count = count + 1
    log = log + phase + ":" + id + ";"
    lastPhase = phase
    lastId = id
    lastPayload = payload
    lastRect = [x, y, width, height]
}
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 60.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let hit_target = page
        .text_action_target_at(Point { x: 20., y: 20. })
        .unwrap()
        .unwrap();

    let mention = TextActionHit::new(hit_target.target, 0, "mention")
        .with_payload(TextActionValue::Record(vec![(
            "peer".into(),
            TextActionValue::Int(42),
        )]))
        .with_frame(Frame {
            x: 4.,
            y: 8.,
            width: 20.,
            height: 12.,
        });
    let copy = TextActionHit::new(hit_target.target, 1, "copy")
        .with_payload(TextActionValue::String("code".into()))
        .with_cursor("crosshair")
        .with_frame(Frame {
            x: 100.,
            y: 0.,
            width: 40.,
            height: 16.,
        });
    assert_eq!(mention.cursor_name(), "pointingHand");
    assert_eq!(mention.cursor_kind(), 1);
    assert_eq!(copy.cursor_name(), "crosshair");
    assert_eq!(copy.cursor_kind(), 7);

    let read_state = |page: &Page<'_>| {
        let snap = page.snapshot().unwrap();
        let vals = snap.session.values();
        let st = snap.session.state();
        let count = vals.double(st[0]).unwrap();
        let log = vals.text(st[1]).unwrap().to_owned();
        let phase = vals.text(st[2]).unwrap().to_owned();
        let id = vals.text(st[3]).unwrap().to_owned();
        let payload = st[4];
        let rect = match st[5] {
            Value::List(range) => vals
                .list(range)
                .unwrap()
                .iter()
                .map(|v| vals.double(*v).unwrap())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        (count, log, phase, id, payload, rect)
    };

    assert!(page.perform_text_action(&mention, "tap", &mut Room).unwrap());
    let (count, _, phase, id, payload, rect) = read_state(&page);
    assert_eq!(count, 1.);
    assert_eq!(phase, "tap");
    assert_eq!(id, "mention");
    assert_eq!(rect, vec![4., 8., 20., 12.]);
    {
        let snap = page.snapshot().unwrap();
        let vals = snap.session.values();
        let Value::Record(rec_id) = payload else {
            panic!("expected record payload");
        };
        let (keys, items) = vals.record(rec_id).unwrap();
        let peer = keys
            .iter()
            .zip(items.iter())
            .find(|&(&k, _)| vals.string(k).unwrap() == "peer")
            .map(|(_, &v)| v)
            .unwrap();
        assert_eq!(vals.double(peer), Some(42.));
    }

    assert!(page.perform_text_action(&copy, "menu", &mut Room).unwrap());
    let (count, _, phase, id, payload, rect) = read_state(&page);
    assert_eq!(count, 2.);
    assert_eq!(phase, "menu");
    assert_eq!(id, "copy");
    assert_eq!(page.snapshot().unwrap().session.values().text(payload).unwrap(), "code");
    assert_eq!(rect, vec![100., 0., 40., 16.]);

    assert!(page.update_text_action_hover(Some(mention.clone()), &mut Room).unwrap());
    let same_diff_frame = mention.clone().with_frame(Frame {
        x: 6.,
        y: 8.,
        width: 22.,
        height: 12.,
    });
    assert!(!page.update_text_action_hover(Some(same_diff_frame), &mut Room).unwrap());
    assert!(page.update_text_action_hover(Some(copy.clone()), &mut Room).unwrap());
    assert!(page.update_text_action_hover(None, &mut Room).unwrap());
    assert!(!page.update_text_action_hover(None, &mut Room).unwrap());

    let (count, log, phase, id, _, _) = read_state(&page);
    assert_eq!(count, 6.);
    assert_eq!(phase, "exit");
    assert_eq!(id, "copy");
    assert_eq!(
        log,
        "tap:mention;menu:copy;enter:mention;exit:mention;enter:copy;exit:copy;"
    );

    let spoiler_frame = Frame {
        x: 1.5,
        y: 2.5,
        width: 120.,
        height: 18.,
    };
    assert!(page.reveal_spoiler(hit_target.target, spoiler_frame, &mut Room).unwrap());
    let (count, _, phase, id, payload, rect) = read_state(&page);
    assert_eq!(count, 7.);
    assert_eq!(phase, "reveal");
    assert_eq!(id, "spoiler");
    assert_eq!(payload, Value::Null);
    assert_eq!(rect, vec![1.5, 2.5, 120., 18.]);
}

#[test]
fn code_field_draws_outline_disabled_tint_and_digit_transitions_like_swift() {
    use loom_motion::CodeDigitMotion;
    use loom_render::{
        list::Command,
        runtime::packed,
        step_fills::{Label, StepFills},
    };
    use loom_runtime::controls::batch::{Input as ControlInput, TimedInput};
    use loom_runtime::display::Step;
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::page::{Page, Surface};
    use loom_runtime::session::{Event, Input};

    let source = r##"
state code = "47"
state locked = false
ZStack(alignment: .topLeading) {
    CodeField(count: 2, code: $code).disabled(locked)
}
"##;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size { width: 140., height: 80. },
        now: 0.,
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let scene = snap.display.drawing().unwrap();
    let (instance, frame) = scene
        .commands
        .iter()
        .find_map(|c| match c.step {
            Step::Control { kind: Kind::CodeField, frame } => Some((c.instance, frame)),
            _ => None,
        })
        .unwrap();
    let sample = scene.code_field(instance).unwrap();
    assert_eq!(sample.count, 2);
    assert_eq!(sample.outlined, None);
    assert!(!sample.disabled);
    assert_eq!(sample.digits.len(), 2);
    assert_eq!(sample.digits[0].digit, 4);
    assert_eq!(sample.digits[1].digit, 7);
    assert_eq!(scene.wake, None);

    let mut shaped = Vec::new();
    let fills = StepFills::code_field(sample, &snap, frame, |text| {
        shaped.push(text.to_owned());
        Ok(Label { block: shaped.len() as u32, width: 14., height: 28., ascent: 22. })
    })
    .unwrap();
    assert_eq!(shaped, vec!["4", "7"]);
    let list = fills.list();
    assert!(list.quads.is_empty());
    assert!(list.layers.is_empty());
    assert_eq!(list.text.len(), 2);
    assert_eq!(list.text[0].x, 23.);
    assert_eq!(list.text[1].x, 71.);
    assert_eq!(list.text[0].baseline, 29.);
    assert_eq!(list.text[0].tint, Some(packed(snap.layout.theme.token("text"), 1.)));

    surface.now = 0.5;
    let (focused, _) = page
        .step_inputs(
            &[],
            &[TimedInput { time: 0.5, event: ControlInput::Focus(Some(instance)) }],
            surface,
            &mut Room,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    let scene_focused = focused.display.drawing().unwrap();
    assert_eq!(scene_focused.wake, None);
    let sample_focused = scene_focused.code_field(instance).unwrap();
    assert_eq!(sample_focused.outlined, Some(1));
    let fills_focused = StepFills::code_field(sample_focused, &focused, frame, |_| {
        Ok(Label { block: 1, width: 14., height: 28., ascent: 22. })
    })
    .unwrap();
    let flist = fills_focused.list();
    assert_eq!(flist.quads.len(), 1);
    assert_eq!(flist.quads[0].color, packed(focused.layout.theme.token("surface"), 1.));
    let painted = scene_focused.commands.iter().filter_map(|c| match c.step {
        Step::Fill { shell, .. } if c.instance == instance => Some(shell.frame.x),
        _ => None,
    });
    assert_eq!(painted.collect::<Vec<_>>(), [10.]);
    assert_eq!(flist.quads[0].border, 1.);
    assert_eq!(flist.quads[0].border_color, packed(focused.layout.theme.token("accent"), 1.));
    assert!(flist.quads[0].shape.smooth);
    assert_eq!(flist.quads[0].shape.radii, [10.; 4]);
    assert_eq!(flist.quads[0].shape.frame.x, 58.);

    surface.now = 1.0;
    let changed = page
        .step(&[Event::Set(SlotId(0), Input::Text("7"))], &[], surface, &mut Room)
        .unwrap();
    let scene_at_change = changed.display.drawing().unwrap();
    assert!(scene_at_change.wake.is_some());

    surface.now = 1.1;
    let mid = page.step(&[], &[], surface, &mut Room).unwrap();
    let scene_mid = mid.display.drawing().unwrap();
    assert!(scene_mid.wake.is_some());
    let sample_mid = scene_mid.code_field(instance).unwrap();
    let cell0: Vec<_> = sample_mid.digits.iter().filter(|d| d.cell == 0).collect();
    assert_eq!(cell0.len(), 2);
    assert_eq!(cell0[0].digit, 4);
    assert_eq!(cell0[0].pose, CodeDigitMotion::leaving(1.1 - 1.0, 1.0));
    assert_eq!(cell0[1].digit, 7);
    assert_eq!(cell0[1].pose, CodeDigitMotion::entering(1.1 - 1.0));
    let fills_mid = StepFills::code_field(sample_mid, &mid, frame, |_| {
        Ok(Label { block: 1, width: 14., height: 28., ascent: 22. })
    })
    .unwrap();
    let mid_list = fills_mid.list();
    assert!(mid_list.layers.is_empty() && mid_list.commands.iter().all(|c| matches!(c, Command::Text(_) | Command::Quad(_))));
    for (line, digit) in mid_list.text.iter().zip(&sample_mid.digits) {
        let (scale, middle) = (digit.pose.scale, [30. + 48. * digit.cell as f64, 21. + digit.pose.rise]);
        assert_eq!(line.scale, scale as f32);
        assert_eq!([line.x, line.baseline], [(middle[0] - 7. * scale) as f32, (middle[1] + 8. * scale) as f32]);
    }

    surface.now = 1.3;
    let settled = page.step(&[], &[], surface, &mut Room).unwrap();
    let scene_settled = settled.display.drawing().unwrap();
    assert_eq!(scene_settled.wake, None);
    let sample_settled = scene_settled.code_field(instance).unwrap();
    assert_eq!(sample_settled.digits.len(), 1);
    assert_eq!(sample_settled.digits[0].digit, 7);

    surface.now = 1.4;
    let locked = page
        .step(&[Event::Set(SlotId(1), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    let sample_locked = locked.display.drawing().unwrap().code_field(instance).unwrap();
    assert!(sample_locked.disabled);
    assert_eq!(sample_locked.outlined, None);
    let fills_locked = StepFills::code_field(sample_locked, &locked, frame, |_| {
        Ok(Label { block: 1, width: 14., height: 28., ascent: 22. })
    })
    .unwrap();
    assert!(fills_locked.list().quads.is_empty());
    assert_eq!(
        fills_locked.list().text[0].tint,
        Some(packed(locked.layout.theme.token("secondary"), 1.))
    );
}

#[test]
fn field_allow_static_and_reactive_sync_rejection_and_non_ascii_digits() {
    use loom_runtime::{
        controls::{
            characters::Characters,
            field::{EditKind, FieldEditor, Grapheme, TextEdit},
        },
        layout::tree::Kind as Element,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    use std::borrow::Cow;

    struct DigitChars;

    impl Characters for DigitChars {
        fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
            let items = text
                .chars()
                .map(|c| {
                    let decimal = match c {
                        '0'..='9' => Some((c as u8) - b'0'),
                        '\u{0660}'..='\u{0669}' => Some((c as u32 - 0x0660) as u8),
                        _ => None,
                    };
                    Grapheme {
                        bytes: c.len_utf8(),
                        letter: c.is_alphabetic(),
                        number: decimal.is_some(),
                        decimal,
                        newline: c == '\n' || c == '\r',
                        whitespace: c.is_whitespace(),
                    }
                })
                .collect();
            Some(Cow::Owned(items))
        }
    }

    let source = r##"
state amount = ""
state dynText = ""
state plain = ""
state pattern = "[0-9]"
VStack(alignment: .leading, spacing: 4) {
    TextField("Amount", text: $amount).allow("[0-9.,]")
    TextField("Dynamic", text: $dynText).allow(pattern)
    TextField("Plain", text: $plain)
}.frame(width: 240, height: 140)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 140.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let fields: Vec<_> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .filter(|inst| inst.kind == Element::TextField as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(fields.len(), 3);
    let (amount_id, dyn_id, plain_id) = (fields[0], fields[1], fields[2]);

    assert_eq!(page.allow_for_identity(amount_id).unwrap(), Some("[0-9.,]"));
    assert_eq!(page.allow_for_identity(dyn_id).unwrap(), Some("[0-9]"));
    assert_eq!(page.allow_for_identity(plain_id).unwrap(), None);

    assert!(page.allows_field_text(amount_id, "12.5,0").unwrap());
    assert!(page.allows_field_text(amount_id, "").unwrap());
    assert!(!page.allows_field_text(amount_id, "abc").unwrap());
    assert!(page.allows_field_text(plain_id, "anything!").unwrap());

    let mut edit = TextEdit::new("", 0, false);
    assert!(page.sync_field_allow(amount_id, &mut edit).unwrap());
    assert_eq!(edit.allow, "[0-9.,]");
    assert!(!page.sync_field_allow(amount_id, &mut edit).unwrap());

    assert!(edit.replace_range(&DigitChars, None, "12.5", EditKind::Typing).unwrap());
    assert_eq!(edit.text(), "12.5");
    edit.select(1, 3);
    assert!(!edit.replace_range(&DigitChars, None, "abc", EditKind::Typing).unwrap());
    assert_eq!(edit.text(), "12.5");
    assert_eq!(edit.selection(), 1..3);

    edit.select(4, 4);
    assert!(edit.replace_range(&DigitChars, None, "\u{0660}\u{0661}\u{0662}", EditKind::Typing).unwrap());
    assert_eq!(edit.text(), "12.5012");

    let mut editor = FieldEditor::new("", false, 0, 1);
    assert!(page.sync_field_allow(amount_id, &mut editor.edit).unwrap());
    assert!(editor.edit.replace_range(&DigitChars, None, "\u{0660}\u{0661}\u{0662}", EditKind::Typing).unwrap());
    assert_eq!(editor.edit.text(), "012");
    editor.edit.select(0, 2);
    assert!(!editor.edit.replace_range(&DigitChars, None, "x", EditKind::Typing).unwrap());
    assert_eq!(editor.edit.text(), "012");
    assert_eq!(editor.edit.selection(), 0..2);

    let mut dyn_edit = TextEdit::new("", 0, false);
    assert!(page.sync_field_allow(dyn_id, &mut dyn_edit).unwrap());
    assert_eq!(dyn_edit.allow, "[0-9]");
    assert!(dyn_edit.replace_range(&DigitChars, None, "7", EditKind::Typing).unwrap());
    assert!(!dyn_edit.replace_range(&DigitChars, None, "a", EditKind::Typing).unwrap());

    page.step(
        &[Event::Set(SlotId(3), Input::Text("[a-z]"))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert_eq!(page.allow_for_identity(dyn_id).unwrap(), Some("[a-z]"));
    assert!(page.sync_field_allow(dyn_id, &mut dyn_edit).unwrap());
    assert_eq!(dyn_edit.allow, "[a-z]");
    assert!(!dyn_edit.replace_range(&DigitChars, None, "9", EditKind::Typing).unwrap());
    assert!(dyn_edit.replace_range(&DigitChars, None, "ab", EditKind::Typing).unwrap());
    assert_eq!(dyn_edit.text(), "7ab");

    page.step(
        &[Event::Set(SlotId(3), Input::Text(""))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert_eq!(page.allow_for_identity(dyn_id).unwrap(), None);
    assert!(page.sync_field_allow(dyn_id, &mut dyn_edit).unwrap());
    assert_eq!(dyn_edit.allow, "");
    assert!(dyn_edit.replace_range(&DigitChars, None, "\u{0660}\u{0661}\u{0662}!", EditKind::Typing).unwrap());
    assert_eq!(dyn_edit.text(), "7ab\u{0660}\u{0661}\u{0662}!");
}

#[test]
fn field_allow_marked_commit_guard_matches_swift() {
    use loom_runtime::{
        controls::{field::TextEdit, filter::can_commit_marked},
        layout::tree::Kind as Element,
        page::{Page, Surface},
    };
    let source = r##"
state restricted = ""
state plain = ""
VStack(alignment: .leading, spacing: 4) {
    TextField("Num", text: $restricted).allow("[0-9]")
    TextField("Any", text: $plain)
}.frame(width: 240, height: 100)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 100.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let fields: Vec<_> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .filter(|inst| inst.kind == Element::TextField as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(fields.len(), 2);

    let mut edit = TextEdit::new("12", 4, false);
    assert!(page.sync_field_allow(fields[0], &mut edit).unwrap());
    edit.mark("3", None);
    assert!(edit.marked().is_some());
    assert!(!can_commit_marked(true, &edit.allow, edit.limit, edit.text().chars().count()));
    assert!(can_commit_marked(false, &edit.allow, edit.limit, 10));

    assert!(page.sync_field_allow(fields[1], &mut edit).unwrap());
    assert!(can_commit_marked(true, &edit.allow, 0, 10));
    assert!(can_commit_marked(true, &edit.allow, 4, 4));
    assert!(!can_commit_marked(true, &edit.allow, 2, 3));
}

#[test]
fn field_content_type_reads_static_values_rejects_unknown_and_defaults_none() {
    use loom_runtime::{
        controls::batch::TextContentType,
        identity::InstanceId,
        layout::tree::Kind as Element,
        page::{Page, Surface},
    };
    let source = r##"
state u = ""
state p = ""
state c = ""
state e = ""
state d = ""
VStack(alignment: .leading, spacing: 4) {
    TextField("User", text: $u).contentType("username")
    TextField("Pass", text: $p).contentType("password")
    TextField("Code", text: $c).contentType("oneTimeCode")
    TextField("Email", text: $e).contentType("email")
    TextField("Default", text: $d)
}.frame(width: 240, height: 220)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 220.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let fields: Vec<_> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .filter(|inst| inst.kind == Element::TextField as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(fields.len(), 5);

    let expected = [
        Some(TextContentType::Username),
        Some(TextContentType::Password),
        Some(TextContentType::OneTimeCode),
        None,
        None,
    ];
    for (id, want) in fields.into_iter().zip(expected) {
        assert_eq!(page.content_type_for_identity(id).unwrap(), want);
        if let Some(kind) = want {
            assert_eq!(TextContentType::parse(kind.as_str()), Some(kind));
        }
    }
    assert_eq!(
        page.content_type_for_identity(InstanceId(u64::MAX)).unwrap(),
        None
    );
}

#[test]
fn field_content_type_reactive_state_transitions_match_swift() {
    use loom_runtime::{
        controls::batch::TextContentType,
        layout::tree::Kind as Element,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state value = ""
state kind = "username"
VStack(alignment: .leading, spacing: 4) {
    TextField("Field", text: $value).contentType(kind)
}.frame(width: 240, height: 60)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 60.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let field_id = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .find(|inst| inst.kind == Element::TextField as u8)
        .map(|inst| inst.identity)
        .unwrap();

    assert_eq!(
        page.content_type_for_identity(field_id).unwrap(),
        Some(TextContentType::Username)
    );
    for (raw, want) in [
        ("oneTimeCode", Some(TextContentType::OneTimeCode)),
        ("Password", None),
        ("", None),
        ("password", Some(TextContentType::Password)),
    ] {
        page.step(
            &[Event::Set(SlotId(1), Input::Text(raw))],
            &[],
            surface,
            &mut Room,
        )
        .unwrap();
        assert_eq!(
            page.content_type_for_identity(field_id).unwrap(),
            want,
            "contentType({raw:?})"
        );
    }
}

#[test]
fn text_selectable_modes_reactive_updates_and_has_selectable_text() {
    use loom_runtime::{
        controls::{Point, batch::TextSelectionMode},
        layout::tree::Kind as Element,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let surface = Surface {
        viewport: Size {
            width: 300.,
            height: 200.,
        },
        ..Surface::default()
    };

    let plain_bytes = compiled(r#"Text("no selection").frame(width: 100, height: 20)"#);
    let mut plain = Page::open_bytes(&plain_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(!plain.has_selectable_text().unwrap());
    assert_eq!(plain.selectable_text_at(Point { x: 10., y: 10. }).unwrap(), None);

    let source = r##"
state mode = "all"
ZStack(alignment: .topLeading) {
    Text("std").frame(width: 80, height: 20).offset(x: 10, y: 10).selectable()
    Text("whole").frame(width: 80, height: 20).offset(x: 10, y: 40).selectable("all")
    Text("plain").frame(width: 80, height: 20).offset(x: 10, y: 70)
    Text("dyn").frame(width: 80, height: 20).offset(x: 10, y: 100).selectable(mode)
    Rect().frame(width: 80, height: 20).offset(x: 10, y: 130).selectable("all")
}.frame(width: 300, height: 200)
"##;
    let bytes = compiled(source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.has_selectable_text().unwrap());

    let texts: Vec<_> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .filter(|inst| inst.kind == Element::Text as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(texts.len(), 4);
    let rect_id = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .find(|inst| inst.kind == Element::Rect as u8)
        .map(|inst| inst.identity)
        .unwrap();

    assert_eq!(
        page.selectable_for_identity(texts[0]).unwrap(),
        Some(TextSelectionMode::Standard)
    );
    assert_eq!(
        page.selectable_for_identity(texts[1]).unwrap(),
        Some(TextSelectionMode::Whole)
    );
    assert_eq!(page.selectable_for_identity(texts[2]).unwrap(), None);
    assert_eq!(
        page.selectable_for_identity(texts[3]).unwrap(),
        Some(TextSelectionMode::Whole)
    );
    assert_eq!(page.selectable_for_identity(rect_id).unwrap(), None);

    let hit_std = page.selectable_text_at(Point { x: 20., y: 20. }).unwrap().unwrap();
    assert_eq!(hit_std.target, texts[0]);
    assert!(!hit_std.select_whole);
    let hit_whole = page.selectable_text_at(Point { x: 20., y: 50. }).unwrap().unwrap();
    assert_eq!(hit_whole.target, texts[1]);
    assert!(hit_whole.select_whole);
    assert_eq!(page.selectable_text_at(Point { x: 20., y: 80. }).unwrap(), None);
    assert_eq!(page.selectable_text_at(Point { x: 20., y: 140. }).unwrap(), None);

    let hit_dyn = page.selectable_text_at(Point { x: 20., y: 110. }).unwrap().unwrap();
    assert_eq!(hit_dyn.target, texts[3]);
    assert!(hit_dyn.select_whole);

    for (next, want_mode, want_hit) in [
        ("", None, None),
        ("word", Some(TextSelectionMode::Standard), Some(false)),
        ("all", Some(TextSelectionMode::Whole), Some(true)),
    ] {
        page.step(
            &[Event::Set(SlotId(0), Input::Text(next))],
            &[],
            surface,
            &mut Room,
        )
        .unwrap();
        assert_eq!(page.selectable_for_identity(texts[3]).unwrap(), want_mode);
        let hit = page.selectable_text_at(Point { x: 20., y: 110. }).unwrap();
        assert_eq!(hit.map(|h| h.select_whole), want_hit);
    }
}

#[test]
fn text_selectable_disabled_busy_hit_through_and_covering_button() {
    use loom_runtime::{
        controls::Point,
        layout::tree::Kind as Element,
        page::{Page, Surface},
    };
    let source = r##"
state taps = 0
ZStack(alignment: .topLeading) {
    Text("disabled").frame(width: 80, height: 20).offset(x: 10, y: 10).selectable().disabled(true)
    Text("busy").frame(width: 80, height: 20).offset(x: 10, y: 40).selectable().busy(true)
    Text("under").frame(width: 80, height: 20).offset(x: 10, y: 70).zIndex(1).selectable("all")
    Text("overlay").frame(width: 80, height: 20).offset(x: 10, y: 70).zIndex(2).selectable().hitThrough(true)
    Text("covered").frame(width: 80, height: 20).offset(x: 10, y: 100).zIndex(1).selectable()
    Button("Cover") { taps = taps + 1 }.frame(width: 80, height: 20).offset(x: 10, y: 100).zIndex(2)
}.frame(width: 240, height: 160)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 160.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let texts: Vec<_> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .filter(|inst| inst.kind == Element::Text as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(texts.len(), 6);
    let under_id = texts[2];

    assert_eq!(page.selectable_text_at(Point { x: 20., y: 20. }).unwrap(), None);
    assert_eq!(page.selectable_text_at(Point { x: 20., y: 50. }).unwrap(), None);

    let through = page.selectable_text_at(Point { x: 20., y: 80. }).unwrap().unwrap();
    assert_eq!(through.target, under_id);
    assert!(through.select_whole);

    assert_eq!(page.selectable_text_at(Point { x: 20., y: 110. }).unwrap(), None);
}

#[test]
fn takes_focus_declines_background_and_on_press_while_controls_above_take_focus() {
    use loom_runtime::{
        controls::Point,
        page::{Page, Surface},
    };
    let surface = Surface {
        viewport: Size {
            width: 300.,
            height: 260.,
        },
        ..Surface::default()
    };

    let plain_bytes = compiled(r#"Rect().frame(width: 80, height: 30)"#);
    let mut plain = Page::open_bytes(&plain_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(!plain.has_declines_focus().unwrap());
    assert!(!plain.declines_focus_at(Point { x: 20., y: 15. }).unwrap());

    let source = r##"
state pressed = 0
state taps = 0
state note = ""
ZStack(alignment: .topLeading) {
    Rect().fill("#111111").frame(width: 80, height: 30).offset(x: 10, y: 10).takesFocus(false)
    Rect().fill("#222222").frame(width: 80, height: 30).offset(x: 10, y: 50).onPress { pressed = pressed + 1 }.takesFocus(false)
    Rect().fill("#333333").frame(width: 80, height: 30).offset(x: 10, y: 90).takesFocus(true)
    ZStack(alignment: .topLeading) {
        Rect().fill("#444444").frame(width: 200, height: 40).takesFocus(false)
        Button("Ok") { taps = taps + 1 }.frame(width: 60, height: 28).offset(x: 120, y: 6)
    }.frame(width: 200, height: 40).offset(x: 10, y: 130)
    ZStack(alignment: .topLeading) {
        Rect().fill("#555555").frame(width: 200, height: 40).takesFocus(false)
        TextField("Note", text: $note).frame(width: 80, height: 28).offset(x: 110, y: 6)
    }.frame(width: 200, height: 40).offset(x: 10, y: 180)
}.frame(width: 300, height: 260)
"##;
    let bytes = compiled(source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.has_declines_focus().unwrap());
    assert!(page.declines_focus_at(Point { x: 20., y: 20. }).unwrap());
    assert!(page.declines_focus_at(Point { x: 20., y: 60. }).unwrap());
    assert!(!page.declines_focus_at(Point { x: 20., y: 100. }).unwrap());
    assert!(!page.declines_focus_at(Point { x: 150., y: 150. }).unwrap());
    assert!(page.declines_focus_at(Point { x: 30., y: 150. }).unwrap());
    assert!(!page.declines_focus_at(Point { x: 150., y: 200. }).unwrap());
    assert!(page.declines_focus_at(Point { x: 30., y: 200. }).unwrap());
}

#[test]
fn takes_focus_reactive_toggle_and_hit_through_overlay() {
    use loom_runtime::{
        controls::Point,
        layout::tree::Kind as Element,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state keep = false
state taps = 0
ZStack(alignment: .topLeading) {
    Rect().fill("#111111").frame(width: 80, height: 30).offset(x: 10, y: 10).zIndex(1).takesFocus(keep)
    Button("Ghost") { taps = taps + 1 }.frame(width: 80, height: 30).offset(x: 10, y: 10).zIndex(2).hitThrough(true)
}.frame(width: 200, height: 80)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 80.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let rect_id = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .find(|inst| inst.kind == Element::Rect as u8)
        .map(|inst| inst.identity)
        .unwrap();
    let p = Point { x: 20., y: 20. };

    assert!(page.has_declines_focus().unwrap());
    assert!(page.declines_focus_for_identity(rect_id).unwrap());
    assert!(page.declines_focus_at(p).unwrap());

    page.step(
        &[Event::Set(SlotId(0), Input::Bool(true))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert!(!page.has_declines_focus().unwrap());
    assert!(!page.declines_focus_for_identity(rect_id).unwrap());
    assert!(!page.declines_focus_at(p).unwrap());

    page.step(
        &[Event::Set(SlotId(0), Input::Bool(false))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert!(page.has_declines_focus().unwrap());
    assert!(page.declines_focus_for_identity(rect_id).unwrap());
    assert!(page.declines_focus_at(p).unwrap());
}

#[test]
fn move_disabled_boundaries_middle_and_nested_conditional_wrappers() {
    use loom_runtime::{
        layout::tree::Kind as Element,
        page::{Page, Surface},
    };
    let source = r##"
state items = [
    ["id": "a", "fixed": true],
    ["id": "b", "fixed": false],
    ["id": "c", "fixed": false],
    ["id": "d", "fixed": true],
    ["id": "e", "fixed": false],
    ["id": "f", "fixed": false]
]
VStack(alignment: .leading, spacing: 2) {
    for item in items key item.id {
        if item.fixed {
            Text(item.id).moveDisabled(true)
        } else {
            Text(item.id)
        }
    }
}.frame(width: 200, height: 200)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 200.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let instances = page.snapshot().unwrap().session.instances().to_vec();
    let (loop_idx, loop_inst) = instances
        .iter()
        .enumerate()
        .find(|(_, inst)| inst.kind == Element::ForEach as u8)
        .unwrap();
    let loop_id = loop_inst.identity;
    let rows: Vec<_> = instances
        .iter()
        .filter(|inst| inst.parent == Some(loop_idx as u32))
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(rows.len(), 6);

    let movable: Vec<bool> = rows
        .iter()
        .map(|&id| page.is_movable_row_for_identity(id).unwrap())
        .collect();
    assert_eq!(movable, vec![false, true, true, false, true, true]);

    let texts: Vec<_> = instances
        .iter()
        .filter(|inst| inst.kind == Element::Text as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(texts.len(), 6);
    assert!(page.move_disabled_for_identity(texts[0]).unwrap());
    assert!(!page.move_disabled_for_identity(texts[1]).unwrap());
    assert!(page.move_disabled_for_identity(texts[3]).unwrap());
    assert!(!page.move_disabled_for_identity(texts[4]).unwrap());

    assert_eq!(page.movable_range_for_loop(loop_id, 0, usize::MAX).unwrap(), None);
    assert_eq!(page.movable_range_for_loop(loop_id, 1, usize::MAX).unwrap(), Some(1..=2));
    assert_eq!(page.movable_range_for_loop(loop_id, 2, usize::MAX).unwrap(), Some(1..=2));
    assert_eq!(page.movable_range_for_loop(loop_id, 3, usize::MAX).unwrap(), None);
    assert_eq!(page.movable_range_for_loop(loop_id, 4, usize::MAX).unwrap(), Some(4..=5));
    assert_eq!(page.movable_range_for_loop(loop_id, 5, usize::MAX).unwrap(), Some(4..=5));
    assert_eq!(page.movable_range_for_loop(loop_id, 6, usize::MAX).unwrap(), None);
}

#[test]
fn move_disabled_reactive_toggle_updates_row_and_range_in_place() {
    use loom_runtime::{
        layout::tree::Kind as Element,
        model::SlotId,
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state locked = true
VStack(alignment: .leading, spacing: 2) {
    for i in [0, 1, 2, 3] key i {
        if i == 2 {
            Text("mid").moveDisabled(locked)
        } else {
            Text("row")
        }
    }
}.frame(width: 200, height: 160)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 160.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let instances = page.snapshot().unwrap().session.instances().to_vec();
    let (loop_idx, loop_inst) = instances
        .iter()
        .enumerate()
        .find(|(_, inst)| inst.kind == Element::ForEach as u8)
        .unwrap();
    let loop_id = loop_inst.identity;
    let rows: Vec<_> = instances
        .iter()
        .filter(|inst| inst.parent == Some(loop_idx as u32))
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(rows.len(), 4);

    assert!(!page.is_movable_row_for_identity(rows[2]).unwrap());
    assert_eq!(page.movable_range_for_loop(loop_id, 1, usize::MAX).unwrap(), Some(0..=1));
    assert_eq!(page.movable_range_for_loop(loop_id, 2, usize::MAX).unwrap(), None);
    assert_eq!(page.movable_range_for_loop(loop_id, 3, usize::MAX).unwrap(), Some(3..=3));

    page.step(
        &[Event::Set(SlotId(0), Input::Bool(false))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert!(page.is_movable_row_for_identity(rows[2]).unwrap());
    assert_eq!(page.movable_range_for_loop(loop_id, 2, usize::MAX).unwrap(), Some(0..=3));
    assert_eq!(page.movable_range_for_loop(loop_id, 1, 1).unwrap(), Some(0..=2));

    page.step(
        &[Event::Set(SlotId(0), Input::Bool(true))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert!(!page.is_movable_row_for_identity(rows[2]).unwrap());
    assert_eq!(page.movable_range_for_loop(loop_id, 1, usize::MAX).unwrap(), Some(0..=1));
}

#[test]
fn on_look_absent_on_plain_document() {
    use loom_runtime::{
        controls::{Point, pointer_lock::Look},
        page::{Page, Surface},
    };
    let bytes = compiled("Rect().frame(width: 200, height: 200)\n");
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 200.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let root_id = page.snapshot().unwrap().session.instances()[0].identity;
    assert_eq!(page.has_look_handlers().unwrap(), false);
    assert_eq!(page.look_target_at(Point { x: 50., y: 50. }).unwrap(), None);
    assert_eq!(page.look_handler_for_identity(root_id).unwrap(), None);
    assert_eq!(
        page.perform_look(
            root_id,
            Look {
                dx: 1.,
                dy: 2.,
                locked: true,
            },
            &mut Room,
        )
        .unwrap(),
        false
    );
}

#[test]
fn on_look_resolves_target_and_delivers_dx_dy_locked_from_travel() {
    use loom_runtime::{
        controls::{Point, pointer_lock::Travel},
        model::Value,
        page::{Page, Surface},
    };
    let source = r##"
state yaw = 0.0
state pitch = 0.0
state isLocked = false
Rect().frame(width: 200, height: 120).onLook { yaw = yaw + dx; pitch = pitch + dy; isLocked = locked }
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 200.,
            height: 120.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.has_look_handlers().unwrap());
    let target = page
        .look_target_at(Point { x: 40., y: 30. })
        .unwrap()
        .unwrap();
    assert_eq!(target.local, Point { x: 40., y: 30. });
    assert_eq!(
        page.look_handler_for_identity(target.target).unwrap(),
        Some(target.action)
    );

    let mut travel = Travel::default();
    travel.add(20., -10.);
    let look = travel.take().arguments(true, 2.0);
    assert_eq!(look.dx, 10.);
    assert_eq!(look.dy, -5.);
    assert!(look.locked);
    assert!(page.perform_look(target.target, look, &mut Room).unwrap());
    {
        let state = page.snapshot().unwrap().session.state();
        assert_eq!(state[0], Value::Double(10.0));
        assert_eq!(state[1], Value::Double(-5.0));
        assert_eq!(state[2], Value::Bool(true));
    }

    travel.add(6., 4.);
    let release = travel.take().arguments(false, 2.0);
    assert_eq!(release.dx, 3.);
    assert_eq!(release.dy, 2.);
    assert!(!release.locked);
    assert!(page.perform_look(target.target, release, &mut Room).unwrap());
    let state = page.snapshot().unwrap().session.state();
    assert_eq!(state[0], Value::Double(13.0));
    assert_eq!(state[1], Value::Double(-3.0));
    assert_eq!(state[2], Value::Bool(false));
}

#[test]
fn on_look_suppressed_when_disabled_or_busy() {
    use loom_runtime::{
        controls::{Point, pointer_lock::Look},
        model::{SlotId, Value},
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state off = false
state busy = false
state yaw = 0.0
state isLocked = false
VStack(spacing: 0) {
    Rect().frame(width: 160, height: 100).disabled(off).onLook { yaw = yaw + dx; isLocked = locked }
}.busy(busy).frame(width: 160, height: 100)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 160.,
            height: 100.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let pt = Point { x: 40., y: 40. };
    let target = page.look_target_at(pt).unwrap().unwrap();
    assert_eq!(
        page.look_handler_for_identity(target.target).unwrap(),
        Some(target.action)
    );

    page.step(
        &[Event::Set(SlotId(0), Input::Bool(true))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert_eq!(page.look_target_at(pt).unwrap(), None);
    assert_eq!(page.look_handler_for_identity(target.target).unwrap(), None);
    assert!(
        !page
            .perform_look(
                target.target,
                Look {
                    dx: 5.,
                    dy: 0.,
                    locked: true,
                },
                &mut Room,
            )
            .unwrap()
    );
    assert_eq!(page.snapshot().unwrap().session.state()[2], Value::Double(0.0));
    assert!(
        page.perform_look(
            target.target,
            Look {
                dx: 1.,
                dy: 0.,
                locked: false,
            },
            &mut Room,
        )
        .unwrap()
    );
    assert_eq!(page.snapshot().unwrap().session.state()[2], Value::Double(1.0));
    assert_eq!(page.snapshot().unwrap().session.state()[3], Value::Bool(false));

    page.step(
        &[
            Event::Set(SlotId(0), Input::Bool(false)),
            Event::Set(SlotId(1), Input::Bool(true)),
        ],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert_eq!(page.look_target_at(pt).unwrap(), None);
    assert_eq!(page.look_handler_for_identity(target.target).unwrap(), None);
    assert!(
        !page
            .perform_look(
                target.target,
                Look {
                    dx: 4.,
                    dy: 0.,
                    locked: true,
                },
                &mut Room,
            )
            .unwrap()
    );
    assert_eq!(page.snapshot().unwrap().session.state()[2], Value::Double(1.0));

    page.step(
        &[Event::Set(SlotId(1), Input::Bool(false))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    assert_eq!(
        page.look_target_at(pt).unwrap().map(|t| t.target),
        Some(target.target)
    );
    assert!(
        page.perform_look(
            target.target,
            Look {
                dx: 2.,
                dy: 0.,
                locked: true,
            },
            &mut Room,
        )
        .unwrap()
    );
    assert_eq!(page.snapshot().unwrap().session.state()[2], Value::Double(3.0));
    assert_eq!(page.snapshot().unwrap().session.state()[3], Value::Bool(true));
}

#[test]
fn on_look_blocked_by_covering_control_and_passes_through_hit_through_or_child() {
    use loom_runtime::{
        controls::Point,
        page::{Page, Surface},
    };
    let source = r##"
state yaw = 0.0
ZStack(alignment: .topLeading) {
    VStack(alignment: .leading, spacing: 0) {
        Button("Inside") { }.frame(width: 60, height: 40)
    }.frame(width: 240, height: 120).onLook { yaw = yaw + dx }
    HStack(alignment: .top, spacing: 20) {
        Rect().frame(width: 60, height: 40).hitThrough(true)
        Button("Cover") { }.frame(width: 60, height: 40)
        Button("Ghost") { }.frame(width: 60, height: 40).hitThrough(true)
    }.frame(width: 220, height: 40)
}.frame(width: 240, height: 120)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 120.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let base = page
        .look_target_at(Point { x: 110., y: 80. })
        .unwrap()
        .unwrap();
    assert_eq!(
        page.look_target_at(Point { x: 20., y: 20. })
            .unwrap()
            .map(|t| t.target),
        Some(base.target)
    );
    assert_eq!(
        page.look_target_at(Point { x: 110., y: 20. }).unwrap(),
        None
    );
    assert_eq!(
        page.look_target_at(Point { x: 190., y: 20. })
            .unwrap()
            .map(|t| t.target),
        Some(base.target)
    );
}

#[test]
fn stacked_area_percent_and_pie_preview_draw_filled_bands_and_percent_bar_grid() {
    use loom_render::list::PathStyle;
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 180.,
        },
        ..Surface::default()
    };
    let bounds = Frame {
        x: 0.,
        y: 0.,
        width: 240.,
        height: 180.,
    };
    let label = |_: &str, _: f32, _: f32| {
        Ok(Label {
            block: 1,
            width: 12.,
            height: 12.,
            ascent: 9.,
        })
    };
    for (kind, expect_bar_grid) in [(".stackedArea", false), (".percent", true)] {
        let source = format!(
            r#"Chart(type: {kind}, series: [["id": "a", "values": [20, 40, 30]], ["id": "b", "values": [30, 10, 20]]], x: [1, 2, 3])"#
        );
        let bytes = compiled(&source);
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let chart = snap
            .display
            .drawing()
            .unwrap()
            .commands
            .iter()
            .find_map(|c| c.chart(snap.session, snap.layout).unwrap())
            .unwrap();
        assert_eq!(chart.uses_bar_grid(false), expect_bar_grid);
        let step = chart.stroke_chart(bounds, 2., false).unwrap().unwrap();
        assert_eq!(step.bands.len(), 2);
        assert!(step.strokes.is_empty());
        if expect_bar_grid {
            let labels: Vec<&str> = step.vertical.iter().map(|(_, t, _, _)| t.as_str()).collect();
            assert_eq!(labels, vec!["0", "25", "50", "75", "100"]);
        }
        let drawing = StepFills::step_chart(&chart, &snap, bounds, label)
            .unwrap()
            .expect("band chart");
        let list = drawing.list();
        assert_eq!(list.paths.len(), 2);
        for path in list.paths {
            assert!(matches!(path.style, PathStyle::Fill { even_odd: false }));
            assert_eq!(path.verbs.slice(list.verbs).unwrap().last(), Some(&4));
        }
        let preview = StepFills::step_preview(&chart, &snap, Frame { height: 48., ..bounds })
            .unwrap()
            .expect("band preview");
        let preview_list = preview.list();
        assert_eq!(preview_list.paths.len(), 2);
        for path in preview_list.paths {
            assert!(matches!(path.style, PathStyle::Fill { even_odd: false }));
        }
    }
    let pie_bytes = compiled(
        r#"Chart(type: .pie, series: [["id": "a", "values": [20, 40, 30]], ["id": "b", "values": [30, 10, 20]]], x: [1, 2, 3])"#,
    );
    let pie_page = Page::open_bytes(&pie_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let pie_snap = pie_page.snapshot().unwrap();
    let pie_chart = pie_snap
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .find_map(|c| c.chart(pie_snap.session, pie_snap.layout).unwrap())
        .unwrap();
    let pie_preview = StepFills::step_preview(&pie_chart, &pie_snap, Frame { height: 48., ..bounds })
        .unwrap()
        .expect("pie preview");
    assert_eq!(pie_preview.list().paths.len(), 2);
}

#[test]
fn currency_axes_draw_ton_and_xtr_icons_and_rate_converted_right_ticks() {
    use loom_render::list::PathStyle;
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let surface = Surface {
        viewport: Size {
            width: 240.,
            height: 180.,
        },
        ..Surface::default()
    };
    let bounds = Frame {
        x: 0.,
        y: 0.,
        width: 240.,
        height: 180.,
    };
    let label = |_: &str, _: f32, _: f32| {
        Ok(Label {
            block: 1,
            width: 16.,
            height: 12.,
            ascent: 9.,
        })
    };
    let ton_bytes = compiled(
        r#"Chart(type: .line, series: [["id": "rev", "values": [1000000000, 4000000000, 8000000000]]], x: [1, 2, 3], options: ["currency": "TON", "rate": 5.0])"#,
    );
    let ton_page = Page::open_bytes(&ton_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let ton_snap = ton_page.snapshot().unwrap();
    let ton_chart = ton_snap
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .find_map(|c| c.chart(ton_snap.session, ton_snap.layout).unwrap())
        .unwrap();
    let ton_step = ton_chart.stroke_chart(bounds, 2., false).unwrap().unwrap();
    let left_count = ton_step.vertical.iter().filter(|(_, _, right, _)| !*right).count();
    let right_ticks: Vec<&str> = ton_step
        .vertical
        .iter()
        .filter(|(_, _, right, _)| *right)
        .map(|(_, text, _, _)| text.as_str())
        .collect();
    assert!(left_count > 0);
    assert_eq!(right_ticks.len(), left_count);
    assert!(right_ticks.iter().any(|text| text.starts_with("~$")));
    let ton_drawing = StepFills::step_chart(&ton_chart, &ton_snap, bounds, label)
        .unwrap()
        .expect("ton chart");
    let ton_list = ton_drawing.list();
    let icon_paths: Vec<_> = ton_list.paths.iter().skip(1).collect();
    assert_eq!(icon_paths.len(), left_count);
    for icon in icon_paths {
        assert!(matches!(
            icon.style,
            PathStyle::Stroke {
                width,
                cap: 0,
                join: 1,
                ..
            } if (width - 1.1).abs() < 1e-4
        ));
        assert_eq!(
            icon.verbs.slice(ton_list.verbs).unwrap(),
            &[0, 1, 3, 1, 3, 1, 3, 4, 0, 1]
        );
    }
    assert!(ton_list.text.iter().any(|line| (line.x - (ton_step.plot.x + 11.5) as f32).abs() < 1e-4));

    let xtr_bytes = compiled(
        r#"Chart(type: .line, series: [["id": "stars", "values": [10, 40, 80]]], x: [1, 2, 3], options: ["currency": "XTR"])"#,
    );
    let xtr_page = Page::open_bytes(&xtr_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let xtr_snap = xtr_page.snapshot().unwrap();
    let xtr_chart = xtr_snap
        .display
        .drawing()
        .unwrap()
        .commands
        .iter()
        .find_map(|c| c.chart(xtr_snap.session, xtr_snap.layout).unwrap())
        .unwrap();
    let xtr_step = xtr_chart.stroke_chart(bounds, 2., false).unwrap().unwrap();
    let xtr_left = xtr_step.vertical.iter().filter(|(_, _, right, _)| !*right).count();
    let xtr_drawing = StepFills::step_chart(&xtr_chart, &xtr_snap, bounds, label)
        .unwrap()
        .expect("xtr chart");
    let xtr_list = xtr_drawing.list();
    let stars: Vec<_> = xtr_list.paths.iter().skip(1).collect();
    assert_eq!(stars.len(), xtr_left);
    for star in stars {
        assert_eq!(star.color, 0xffaa00ff);
        assert!(matches!(star.style, PathStyle::Fill { even_odd: false }));
        assert_eq!(star.verbs.slice(xtr_list.verbs).unwrap().len(), 11);
    }
}

#[test]
fn morph_radius_resolves_proxy_corner_radius_rules() {
    use loom_runtime::{
        controls::batch::MorphRadius,
        identity::InstanceId,
        layout::tree::Kind as Element,
        page::{Page, Surface},
    };
    let source = r##"
VStack(spacing: 4) {
    Rect().frame(width: 80, height: 40).morphRadius()
    Rect().frame(width: 80, height: 40).morphRadius(12.5)
    Rect().frame(width: 80, height: 40).cornerRadius(14).morphRadius(false)
    Rect().frame(width: 80, height: 40).cornerRadius(14).morphRadius()
    Rect().frame(width: 80, height: 40).backdrop(material: "glass", radius: 20).morphRadius()
    Rect().frame(width: 80, height: 40).backdrop(material: "glass").morphRadius()
    Rect().frame(width: 20, height: 16).morphRadius(12.5)
}.frame(width: 120, height: 340)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 120.,
            height: 340.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.has_morph_radius().unwrap());

    let rects: Vec<InstanceId> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .filter(|inst| inst.kind == Element::Rect as u8)
        .map(|inst| inst.identity)
        .collect();
    assert_eq!(rects.len(), 7);

    assert_eq!(page.morph_radius_for_identity(rects[0]).unwrap(), Some(MorphRadius::Auto));
    assert_eq!(page.morph_corner_radius_for_identity(rects[0], 5.0).unwrap(), Some(5.0));
    assert_eq!(page.morph_corner_radius_for_identity(rects[0], 0.0).unwrap(), Some(0.0));

    assert_eq!(page.morph_radius_for_identity(rects[1]).unwrap(), Some(MorphRadius::Fixed(12.5)));
    assert_eq!(page.morph_corner_radius_for_identity(rects[1], 3.0).unwrap(), Some(12.5));

    assert_eq!(page.morph_radius_for_identity(rects[2]).unwrap(), None);
    assert_eq!(page.morph_corner_radius_for_identity(rects[2], 7.0).unwrap(), Some(7.0));

    assert_eq!(page.morph_radius_for_identity(rects[3]).unwrap(), Some(MorphRadius::Auto));
    assert_eq!(page.morph_corner_radius_for_identity(rects[3], 0.0).unwrap(), Some(14.0));
    assert_eq!(page.morph_corner_radius_for_identity(rects[3], 6.0).unwrap(), Some(6.0));

    assert_eq!(page.morph_radius_for_identity(rects[4]).unwrap(), Some(MorphRadius::Auto));
    assert_eq!(page.morph_corner_radius_for_identity(rects[4], 0.0).unwrap(), Some(20.0));

    assert_eq!(page.morph_radius_for_identity(rects[5]).unwrap(), Some(MorphRadius::Auto));
    assert_eq!(page.morph_corner_radius_for_identity(rects[5], 0.0).unwrap(), Some(16.0));

    assert_eq!(page.morph_radius_for_identity(rects[6]).unwrap(), Some(MorphRadius::Fixed(12.5)));
    assert_eq!(page.morph_corner_radius_for_identity(rects[6], 0.0).unwrap(), Some(8.0));

    assert_eq!(page.morph_radius_for_identity(InstanceId(u64::MAX)).unwrap(), None);
    assert_eq!(page.morph_corner_radius_for_identity(InstanceId(u64::MAX), 4.0).unwrap(), None);

    let plain_bytes = compiled(r#"Rect().frame(width: 40, height: 40)"#);
    let mut plain_page = Page::open_bytes(&plain_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(!plain_page.has_morph_radius().unwrap());
}

#[test]
fn ripple_grows_from_press_point_clips_to_box_fills_at_reach_and_fades_on_release() {
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        display::{Effect, Step},
        page::{Page, Surface},
    };
    let source = r##"
Button("Tap") { }
    .frame(width: 120, height: 40)
    .cornerRadius(8)
    .pressScale(1.0)
    .ripple("#3366ff80")
"##;
    let bytes = compiled(source);
    let base = Surface {
        viewport: Size {
            width: 120.,
            height: 40.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let tap = |_, _, _| Tap {
        local: Point { x: 0., y: 0. },
        window: Point { x: 0., y: 0. },
        modifiers: 0,
    };
    let press_pt = Point { x: 20., y: 10. };
    let ripple_fills = |page: &Page| -> Vec<(bool, Frame, [f64; 4], [f64; 4])> {
        let snap = page.snapshot().unwrap();
        let Some(drawing) = snap.display.drawing() else {
            return Vec::new();
        };
        let commands = &drawing.commands;
        let mut out = Vec::new();
        for (idx, cmd) in commands.iter().enumerate() {
            if let Step::Fill { shell, color } = cmd.step
                && (color[0] - 0x33 as f64 / 255.).abs() < 0.01
                && (color[2] - 1.).abs() < 0.01
            {
                let clipped = idx > 0
                    && matches!(
                        commands[idx - 1].step,
                        Step::Group {
                            effect: Effect::Clip(box_shell),
                            ..
                        } if box_shell.radii == [8.; 4]
                    );
                out.push((clipped, shell.frame, shell.radii, color));
            }
        }
        out
    };
    assert!(ripple_fills(&page).is_empty());

    let down = [TimedInput {
        time: 0.,
        event: Input::ClickPress {
            point: press_pt,
            clicks: 1,
        },
    }];
    page.step_inputs(&[], &down, Surface { now: 0., ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 0.05, ..base }, &mut Room, tap)
        .unwrap();
    let growing = ripple_fills(&page);
    assert_eq!(growing.len(), 1);
    let (clipped, frame, radii, color) = growing[0];
    assert!(clipped);
    assert!((frame.x + frame.width / 2. - 20.).abs() < 0.01);
    assert!((frame.y + frame.height / 2. - 10.).abs() < 0.01);
    assert!((radii[0] - frame.width / 2.).abs() < 0.01);
    assert!(frame.width > 0. && frame.width < 200.);
    assert!((color[3] - 0x80 as f64 / 255.).abs() < 0.01);
    assert!(page.snapshot().unwrap().moves_on);

    page.step_inputs(&[], &[], Surface { now: 0.8, ..base }, &mut Room, tap)
        .unwrap();
    let settled = ripple_fills(&page);
    assert_eq!(settled.len(), 1);
    assert!(!settled[0].0);
    assert_eq!(settled[0].1.width, 120.);
    assert_eq!(settled[0].1.height, 40.);
    assert_eq!(settled[0].2, [8.; 4]);
    assert!(!page.snapshot().unwrap().moves_on);

    let up = [TimedInput {
        time: 1.0,
        event: Input::Release {
            point: press_pt,
            window_local: Some(press_pt),
            cancelled: false,
        },
    }];
    page.step_inputs(&[], &up, Surface { now: 1.0, ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 1.1, ..base }, &mut Room, tap)
        .unwrap();
    let fading = ripple_fills(&page);
    assert_eq!(fading.len(), 1);
    assert!((fading[0].3[3] - (0x80 as f64 / 255.) * 0.5).abs() < 0.02);
    assert!(page.snapshot().unwrap().moves_on);

    page.step_inputs(&[], &[], Surface { now: 1.25, ..base }, &mut Room, tap)
        .unwrap();
    assert!(ripple_fills(&page).is_empty());
    assert!(!page.snapshot().unwrap().moves_on);
}

#[test]
fn a_held_switch_raises_a_lens_that_fades_its_knob_and_settles_back_after_the_release() {
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        display::{Step, SwitchLook},
        page::{Page, Surface},
    };
    let bytes = compiled("state on = true\nToggle(isOn: $on).frame(width: 44, height: 24)");
    let base = Surface { viewport: Size { width: 44., height: 24. }, ..Surface::default() };
    let tap = |_, _, _| Tap { local: Point { x: 0., y: 0. }, window: Point { x: 0., y: 0. }, modifiers: 0 };
    let raised = |page: &Page| -> Option<SwitchLook> {
        let snapshot = page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        assert!(scene.raised_switches.len() < 2);
        let switch = scene.raised_switches.first().copied()?;
        let [shadow, knob] = [0, 1].map(|next| scene.commands[switch.command as usize + next].step);
        let (Step::Shadow { shell: shade, .. }, Step::Fill { shell, .. }) = (shadow, knob) else { panic!("the knob") };
        assert_eq!(shade, shell);
        let center = |frame: Frame| [frame.x + frame.width / 2., frame.y + frame.height / 2.];
        let (lens, knob) = (center(switch.glass.frame), center(shell.frame));
        assert!((lens[0] - knob[0]).abs() < 0.01 && (lens[1] - knob[1]).abs() < 0.01, "{lens:?} {knob:?}");
        Some(switch)
    };
    let press = || [TimedInput { time: 0.1, event: Input::ClickPress { point: Point { x: 22., y: 12. }, clicks: 1 } }];
    let release = [TimedInput {
        time: 1.,
        event: Input::Release { point: Point { x: 22., y: 12. }, window_local: None, cancelled: false },
    }];
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let step = |page: &mut Page, input: &[TimedInput], surface: Surface| {
        page.step_inputs(&[], input, surface, &mut Room, tap).unwrap();
        raised(page)
    };
    assert_eq!(step(&mut page, &[], base), None);
    step(&mut page, &press(), Surface { now: 0.1, ..base });
    let rising = step(&mut page, &[], Surface { now: 0.2, ..base }).unwrap().glass;
    assert!((rising.opacity - 0.5).abs() < 0.01, "{rising:?}");
    assert!(rising.lift > 0. && rising.frame.width > 26.);
    let held = step(&mut page, &[], Surface { now: 0.95, ..base }).unwrap().glass;
    assert_eq!(held.opacity, 0.);
    assert!((held.lift - 1.).abs() < 0.01 && (held.frame.width - 40.).abs() < 0.2 && (held.frame.height - 24.).abs() < 0.2, "{held:?}");
    step(&mut page, &release, Surface { now: 1., ..base });
    let falling = step(&mut page, &[], Surface { now: 1.1, ..base }).unwrap().glass;
    assert!((falling.opacity - 0.5).abs() < 0.01 && falling.frame.width < 40., "{falling:?}");
    for tick in 1..40 {
        step(&mut page, &[], Surface { now: 1.1 + f64::from(tick) * 0.05, ..base });
    }
    assert_eq!(raised(&page), None);

    let plain = [
        Surface { reduces_transparency: true, ..base },
        Surface { reduces_motion: true, ..base },
    ];
    for surface in plain {
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        step(&mut page, &press(), Surface { now: 0.1, ..surface });
        assert_eq!(step(&mut page, &[], Surface { now: 0.4, ..surface }), None);
    }

    let off = compiled("state on = true\nToggle(isOn: $on).disabled(true).frame(width: 44, height: 24)");
    let mut page = Page::open_bytes(&off, Trust::App, &[], &[], base, &mut Room).unwrap();
    step(&mut page, &press(), Surface { now: 0.1, ..base });
    assert_eq!(step(&mut page, &[], Surface { now: 0.4, ..base }), None);
}

#[test]
fn only_a_ripple_that_can_be_seen_draws_and_asks_for_frames() {
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        display::Step,
        page::{Page, Surface},
    };
    let base = Surface { viewport: Size { width: 100., height: 40. }, ..Surface::default() };
    let tap = |_, _, _| Tap { local: Point { x: 0., y: 0. }, window: Point { x: 0., y: 0. }, modifiers: 0 };
    for (view, waves) in [
        (r##"Rect().ripple("#ff000080").onTap { }"##, 1),
        (r##"Rect().ripple("#ff000000").onTap { }"##, 0),
        (r##"Slider(value: $level).ripple("#ff000080")"##, 0),
        (r##"StepSlider(value: 0, steps: ["a", "b"]).ripple("#ff000080")"##, 0),
        (r##"Segments(titles: ["a", "b"], selected: 0).ripple("#ff000080")"##, 0),
        (r##"TextField("a", text: $name).ripple("#ff000080")"##, 0),
    ] {
        let bytes = compiled(&format!("state level = 0.5\nstate name = \"\"\n{view}.frame(width: 100, height: 40)"));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
        let down = [TimedInput { time: 1., event: Input::ClickPress { point: Point { x: 20., y: 20. }, clicks: 1 } }];
        page.step_inputs(&[], &down, Surface { now: 1., ..base }, &mut Room, tap).unwrap();
        page.step_inputs(&[], &[], Surface { now: 1.1, ..base }, &mut Room, tap).unwrap();
        let snapshot = page.snapshot().unwrap();
        let shown = snapshot.display.drawing().map_or(0, |drawing| {
            drawing.commands.iter().filter(|command| matches!(command.step, Step::Fill { color: [1., 0., 0., _], .. })).count()
        });
        assert_eq!(shown, waves, "{view}");
        if view.starts_with("Rect") {
            assert_eq!(snapshot.moves_on, waves > 0, "{view}");
        }
    }
}

#[test]
fn ripple_ends_on_drag_out_without_restarting_on_return_and_skips_disabled_and_toggle() {
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        display::Step,
        page::{Page, Surface},
    };
    let source = r##"
state on = false
VStack(spacing: 0) {
    Button("Live") { }.frame(width: 100, height: 40).ripple("#ff000080")
    Button("Off") { }.disabled(true).frame(width: 100, height: 40).ripple("#ff000080")
    Toggle(isOn: $on).frame(width: 100, height: 40).ripple("#ff000080")
}.frame(width: 100, height: 120)
"##;
    let bytes = compiled(source);
    let base = Surface {
        viewport: Size {
            width: 100.,
            height: 120.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let tap = |_, _, _| Tap {
        local: Point { x: 0., y: 0. },
        window: Point { x: 0., y: 0. },
        modifiers: 0,
    };
    let count_ripples = |page: &Page| -> usize {
        page.snapshot()
            .unwrap()
            .display
            .drawing()
            .map_or(0, |drawing| {
                drawing
                    .commands
                    .iter()
                    .filter(|cmd| {
                        matches!(
                            cmd.step,
                            Step::Fill { color, .. }
                                if (color[0] - 1.).abs() < 0.01 && color[1] == 0. && color[2] == 0.
                        )
                    })
                    .count()
            })
    };

    let disabled_down = [TimedInput {
        time: 0.,
        event: Input::ClickPress {
            point: Point { x: 50., y: 60. },
            clicks: 1,
        },
    }];
    page.step_inputs(&[], &disabled_down, Surface { now: 0., ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 0.05, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(count_ripples(&page), 0);

    let toggle_down = [TimedInput {
        time: 0.1,
        event: Input::ClickPress {
            point: Point { x: 50., y: 100. },
            clicks: 1,
        },
    }];
    page.step_inputs(&[], &toggle_down, Surface { now: 0.1, ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 0.15, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(count_ripples(&page), 0);

    let live_down = [TimedInput {
        time: 0.2,
        event: Input::ClickPress {
            point: Point { x: 50., y: 20. },
            clicks: 1,
        },
    }];
    page.step_inputs(&[], &live_down, Surface { now: 0.2, ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 0.25, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(count_ripples(&page), 1);

    let drag_out = [TimedInput {
        time: 0.3,
        event: Input::MovePress {
            point: Point { x: 50., y: 80. },
            threshold: 3.,
        },
    }];
    page.step_inputs(&[], &drag_out, Surface { now: 0.3, ..base }, &mut Room, tap)
        .unwrap();
    let drag_back = [TimedInput {
        time: 0.35,
        event: Input::MovePress {
            point: Point { x: 50., y: 20. },
            threshold: 3.,
        },
    }];
    page.step_inputs(&[], &drag_back, Surface { now: 0.35, ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 0.6, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(count_ripples(&page), 0);

    let same_batch = [
        TimedInput {
            time: 1.0,
            event: Input::ClickPress {
                point: Point { x: 30., y: 20. },
                clicks: 1,
            },
        },
        TimedInput {
            time: 1.0,
            event: Input::Release {
                point: Point { x: 30., y: 20. },
                window_local: Some(Point { x: 30., y: 20. }),
                cancelled: false,
            },
        },
    ];
    page.step_inputs(&[], &same_batch, Surface { now: 1.0, ..base }, &mut Room, tap)
        .unwrap();
    page.step_inputs(&[], &[], Surface { now: 1.05, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(count_ripples(&page), 1);
    page.step_inputs(&[], &[], Surface { now: 1.25, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(count_ripples(&page), 0);
}

#[test]
fn embed_state_reads_media_records_updates_and_diffs_changes() {
    use loom_runtime::{
        controls::child_document::{ChildValue, write_changes},
        identity::InstanceId,
        layout::{box_model::Size, tree::Kind as Element},
        model::{SlotId, Trust},
        page::{Page, Surface},
        session::{Event, Input},
    };
    let source = r##"
state title = "Card"
state count = 1
VStack(spacing: 4) {
    Media("wallet.card", state: ["title": title, "count": count]).frame(width: 100, height: 40).id("card")
    Media("wallet.empty").frame(width: 100, height: 40).id("empty")
    Media("wallet.flag", state: ["flag": false]).frame(width: 100, height: 40).id("flag")
}.frame(width: 120, height: 140)
"##;
    let bytes = compiled(source);
    let surface = Surface {
        viewport: Size {
            width: 120.,
            height: 140.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(page.has_embed_state().unwrap());

    let media: Vec<(u32, InstanceId)> = page
        .snapshot()
        .unwrap()
        .session
        .instances()
        .iter()
        .enumerate()
        .filter(|(_, inst)| inst.kind == Element::Media as u8)
        .map(|(i, inst)| (i as u32, inst.identity))
        .collect();
    assert_eq!(media.len(), 3);

    let initial_card = page.embed_state_for_identity(media[0].1).unwrap().cloned().unwrap();
    assert_eq!(
        page.embed_state(media[0].0).unwrap(),
        Some(&initial_card)
    );
    assert!(loom_runtime::controls::child_document::is_same(
        Some(&initial_card),
        &ChildValue::Record(vec![
            ("title".to_owned(), ChildValue::String("Card".to_owned())),
            ("count".to_owned(), ChildValue::Int(1)),
        ])
    ));
    assert_eq!(page.embed_state_for_identity(media[1].1).unwrap(), None);
    assert_eq!(page.embed_state(media[1].0).unwrap(), None);
    assert_eq!(
        page.embed_state_for_identity(media[2].1).unwrap(),
        Some(&ChildValue::Record(vec![(
            "flag".to_owned(),
            ChildValue::Bool(false)
        )]))
    );
    assert_eq!(page.embed_state_for_identity(InstanceId(u64::MAX)).unwrap(), None);

    page.step(
        &[Event::Set(SlotId(1), Input::Int(2))],
        &[],
        surface,
        &mut Room,
    )
    .unwrap();
    let updated_card = page.embed_state_for_identity(media[0].1).unwrap().cloned().unwrap();
    let mut writes = Vec::new();
    assert!(write_changes(&initial_card, &updated_card, |name, value| {
        writes.push((name.to_owned(), value.clone()));
    }));
    assert_eq!(writes, vec![("count".to_owned(), ChildValue::Int(2))]);
    assert!(!write_changes(&updated_card, &updated_card, |_, _| panic!()));

    let plain_bytes = compiled(r#"Media("wallet.plain").frame(width: 40, height: 40)"#);
    let mut plain_page = Page::open_bytes(&plain_bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    assert!(!plain_page.has_embed_state().unwrap());
}

#[test]
fn chart_hover_draws_crosshair_bullets_tooltip_and_pie_pop_and_clears_on_leave() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
    };
    let line_src = r##"
Chart(
    type: .line,
    series: [
        ["id": "a", "name": "Joined", "color": "#2ea6ff", "values": [10, 40, 20]],
        ["id": "b", "name": "Left", "color": "#ff4455", "values": [5, 15, 30]]
    ],
    x: [1704067200, 1704153600, 1704240000],
    options: ["currency": "TON", "rate": 2.5, "zoomable": true]
).frame(width: 240, height: 180)
"##;
    let bytes = compiled(line_src);
    let base = Surface {
        viewport: Size { width: 240., height: 180. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let tap = |_, _, _| Tap {
        local: Point { x: 0., y: 0. },
        window: Point { x: 0., y: 0. },
        modifiers: 0,
    };
    let label = |text: &str, _: f32, _: f32| {
        Ok(Label {
            block: 1,
            width: text.len() as f64 * 6.,
            height: 12.,
            ascent: 9.,
        })
    };
    let bounds = Frame { x: 0., y: 0., width: 240., height: 180. };
    let render_line = |page: &Page| {
        let snap = page.snapshot().unwrap();
        let src = snap
            .display
            .drawing()
            .unwrap()
            .commands
            .iter()
            .find_map(|c| c.chart(snap.session, snap.layout).unwrap())
            .unwrap();
        let step = src.stroke_chart(bounds, 2., false).unwrap().unwrap();
        let drawing = StepFills::step_chart(&src, &snap, bounds, label).unwrap().unwrap();
        (step, drawing)
    };

    let (before_step, before_draw) = render_line(&page);
    assert!(before_step.overlay.is_none());
    assert!(before_draw.list().shadows.is_empty());

    let hover = [TimedInput {
        time: 0.1,
        event: Input::Hover {
            point: Point { x: 120., y: 90. },
            leave_local: None,
            content_changed: false,
        },
    }];
    page.step_inputs(&[], &hover, Surface { now: 0.1, ..base }, &mut Room, tap)
        .unwrap();
    let (hovered_step, hovered_draw) = render_line(&page);
    let overlay = hovered_step.overlay.as_ref().expect("hover overlay");
    assert!(overlay.crosshair.is_some());
    assert_eq!(overlay.bullets.len(), 2);
    let tip = overlay.tooltip.as_ref().expect("tooltip");
    assert!(tip.tooltip.shows_arrow);
    assert_eq!(tip.tooltip.rows.len(), 2);
    let hovered_list = hovered_draw.list();
    assert_eq!(hovered_list.shadows.len(), 1);
    assert!(hovered_list.quads.iter().any(|q| q.border == 2.));
    assert!(hovered_list.quads.iter().any(|q| q.border == 1.));
    assert!(hovered_list.paths.len() > before_draw.list().paths.len());

    let leave = [TimedInput {
        time: 0.2,
        event: Input::Leave,
    }];
    page.step_inputs(&[], &leave, Surface { now: 0.2, ..base }, &mut Room, tap)
        .unwrap();
    let (after_step, after_draw) = render_line(&page);
    assert!(after_step.overlay.is_none());
    assert!(after_draw.list().shadows.is_empty());

    let pie_src = r##"
Chart(
    type: .pie,
    series: [
        ["id": "a", "name": "Alpha", "color": "#2ea6ff", "values": [60]],
        ["id": "b", "name": "Beta", "color": "#ff4455", "values": [40]]
    ],
    x: [1704067200]
).frame(width: 240, height: 180)
"##;
    let pie_bytes = compiled(pie_src);
    let mut pie_page = Page::open_bytes(&pie_bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let pie_step = |page: &Page| {
        let snap = page.snapshot().unwrap();
        let src = snap
            .display
            .drawing()
            .unwrap()
            .commands
            .iter()
            .find_map(|c| c.chart(snap.session, snap.layout).unwrap())
            .unwrap();
        src.stroke_chart(bounds, 2., false).unwrap().unwrap()
    };
    let idle_pie = pie_step(&pie_page);
    assert!(idle_pie.overlay.is_none());

    let pie_hover = [TimedInput {
        time: 0.1,
        event: Input::Hover {
            point: Point { x: 110., y: 110. },
            leave_local: None,
            content_changed: false,
        },
    }];
    pie_page
        .step_inputs(&[], &pie_hover, Surface { now: 0.1, ..base }, &mut Room, tap)
        .unwrap();
    let pop = |page: &Page| {
        let shown = pie_step(page);
        let ways = shown.sectors.iter().zip(&idle_pie.sectors).map(|(a, b)| {
            let (a, b) = (a.path.points[0], b.path.points[0]);
            (a[0] - b[0]).hypot(a[1] - b[1])
        });
        ways.fold(0., f64::max)
    };
    assert_eq!(pop(&pie_page), 0.);
    let hovered_pie = pie_step(&pie_page);
    let pie_overlay = hovered_pie.overlay.as_ref().expect("pie hover overlay");
    assert!(pie_overlay.crosshair.is_none());
    assert!(pie_overlay.bullets.is_empty());
    assert!(pie_overlay.tooltip.is_some());
    let mut follow = |from: i32, inputs: &[TimedInput]| {
        let steps = (from..from + 10).map(|step| {
            let now = f64::from(step) * 0.05;
            let inputs = if step == from { inputs } else { &[] };
            pie_page.step_inputs(&[], inputs, Surface { now, ..base }, &mut Room, tap).unwrap();
            pop(&pie_page)
        });
        steps.collect::<Vec<_>>()
    };
    let out = follow(3, &[]);
    let full = out[9];
    assert!(full > 1.);
    assert!(out.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!((out[0] / full - (1. - (-0.9f64).exp())).abs() < 0.001, "{out:?}");
    let back = follow(13, &[TimedInput { time: 0.65, event: Input::Leave }]);
    assert_eq!((back[0], back[9]), (full, 0.), "{back:?}");
    assert!(back.windows(2).all(|pair| pair[0] >= pair[1]));
}

#[test]
fn a_bar_under_the_pointer_keeps_its_colour_and_the_others_have_half_of_it() {
    use loom_render::{TableRange, step_fills::{Label, StepFills}};
    use loom_runtime::{
        controls::{Point, actions::Tap, batch::{Input, TimedInput}},
        page::{Page, Surface},
    };
    let bounds = Frame { x: 0., y: 0., width: 240., height: 260. };
    let label = |text: &str, _, _| Ok(Label { block: 1, width: text.len() as f64 * 6., height: 12., ascent: 9. });
    let surface = Surface { viewport: Size { width: 240., height: 260. }, ..Surface::default() };
    for kind in ["bars", "stackedBars", "line", "area", "step", "stackedArea", "percent"] {
        let bytes = compiled(&format!(r##"
Chart(type: .{kind}, series: [
    ["id": "a", "color": "#ff0000", "values": [10, 40, 20]],
    ["id": "b", "color": "#0000ff", "values": [5, 15, 30]]
], x: [1704067200, 1704153600, 1704240000]).frame(width: 240, height: 260)
"##));
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let mut now = 0.;
        let mut hover = |page: &mut Page<'_>, x, y| {
            now += 0.1;
            let point = Point { x, y };
            let event = TimedInput { time: now, event: Input::Hover { point, leave_local: None, content_changed: false } };
            let tap = |_, _, _| Tap { local: point, window: point, modifiers: 0 };
            page.step_inputs(&[], &[event], Surface { now, ..surface }, &mut Room, tap).unwrap();
        };
        let shown = |page: &Page<'_>| {
            let snap = page.snapshot().unwrap();
            let commands = &snap.display.drawing().unwrap().commands;
            let chart = commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
            let drawing = StepFills::step_chart(&chart, &snap, bounds, label).unwrap().unwrap();
            let list = drawing.list();
            [0xff0000, 0x0000ff].map(|rgb| {
                let bars = list.quads.iter().filter(|quad| quad.color >> 8 == rgb);
                let corners = |f: Frame| [f.x, f.y, f.x + f.width, f.y, f.x + f.width, f.y + f.height, f.x, f.y + f.height];
                let bars = bars.map(|quad| (corners(quad.shape.frame).map(|v| v as f32).to_vec(), quad.color & 255));
                let paths = list.paths.iter().filter(|path| path.color >> 8 == rgb);
                let points = |range: TableRange| list.coordinates[range.start as usize..][..range.count as usize].to_vec();
                let paths = paths.map(|path| (points(path.coordinates), path.color & 255));
                (bars.collect::<Vec<_>>(), paths.collect::<Vec<_>>())
            })
        };
        let still = shown(&page);
        if !kind.to_lowercase().ends_with("bars") {
            assert!(still.iter().all(|(bars, paths)| bars.is_empty() && paths.iter().any(|path| path.1 == 255)), "{kind}");
            hover(&mut page, 120., 200.);
            assert_eq!(shown(&page), still, "{kind}");
            continue;
        }
        assert!(still.iter().all(|(bars, paths)| bars.len() == 3 && bars.iter().all(|bar| bar.1 == 255) && paths.is_empty()), "{kind}");
        for (place, x) in [40., 120., 200.].into_iter().enumerate() {
            hover(&mut page, x, 200.);
            for ((marked, others), (still, _)) in shown(&page).iter().zip(&still) {
                assert_eq!(*marked, still[place..=place], "{kind} at {place}");
                let all = still.iter().flat_map(|bar| bar.0.iter().copied()).collect();
                assert_eq!(*others, [(all, 128)], "{kind} at {place}");
            }
        }
        hover(&mut page, 120., 250.);
        assert_eq!(shown(&page), still, "{kind}");
    }
}

#[test]
fn chart_legend_shortens_a_title_only_between_whole_characters() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled(r#"
ChartLegend(series: [
    ["id": "a", "name": "A🇺🇦BC"],
    ["id": "b", "name": "B👍🏽CD"],
    ["id": "c", "name": "Cat"]
], visible: ["a"]).frame(width: 96, height: 120)
"#);
    let viewport = Size { width: 96., height: 120. };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], Surface { viewport, ..Surface::default() }, &mut Room).unwrap();
    let snap = page.snapshot().unwrap();
    let drawing = snap.display.drawing().unwrap();
    let source = drawing.commands.iter().find_map(|c| c.chart(snap.session, snap.layout).unwrap()).unwrap();
    let width = |s: &str| s.chars().count() as f64 * 8.;
    let mut titles = Vec::new();
    StepFills::chart_legend(
        &source,
        &snap,
        Frame { x: 0., y: 0., width: viewport.width, height: viewport.height },
        |s| Ok(width(s)),
        |s, _, _| {
            titles.push(s.to_owned());
            Ok(Label { block: 1, width: width(s), height: 14., ascent: 11. })
        },
    ).unwrap();
    assert_eq!(titles, ["✓ A…", "B…", "Cat"]);
}

#[test]
fn chart_legend_shakes_last_visible_chip_and_settles_back_to_zero() {
    use loom_render::step_fills::{Label, StepFills};
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
    };
    let source = r##"
ChartLegend(
    series: [
        ["id": "a", "name": "Alpha", "color": "#2ea6ff"],
        ["id": "b", "name": "Beta", "color": "#ff4455"]
    ],
    visible: ["a"]
).frame(width: 240, height: 40)
"##;
    let bytes = compiled(source);
    let base = Surface {
        viewport: Size { width: 240., height: 40. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let tap = |_, _, _| Tap {
        local: Point { x: 0., y: 0. },
        window: Point { x: 0., y: 0. },
        modifiers: 0,
    };
    let bounds = Frame { x: 0., y: 0., width: 240., height: 40. };
    let chip_x = |page: &Page| {
        let snap = page.snapshot().unwrap();
        let src = snap
            .display
            .drawing()
            .unwrap()
            .commands
            .iter()
            .find_map(|c| c.chart(snap.session, snap.layout).unwrap())
            .unwrap();
        let drawing = StepFills::chart_legend(
            &src,
            &snap,
            bounds,
            |s| Ok(s.len() as f64 * 7.),
            |s, _, _| Ok(Label { block: 1, width: s.len() as f64 * 7., height: 14., ascent: 11. }),
        )
        .unwrap()
        .unwrap();
        drawing.list().quads[0].shape.frame.x
    };
    let resting_x = chip_x(&page);
    let click_pt = Point { x: resting_x + 12., y: 14. };
    let click = [
        TimedInput {
            time: 1.0,
            event: Input::ClickPress { point: click_pt, clicks: 1 },
        },
        TimedInput {
            time: 1.0,
            event: Input::Release {
                point: click_pt,
                window_local: Some(click_pt),
                cancelled: false,
            },
        },
    ];
    page.step_inputs(&[], &click, Surface { now: 1.0, ..base }, &mut Room, tap)
        .unwrap();
    assert!(page.snapshot().unwrap().moves_on);

    page.step_inputs(&[], &[], Surface { now: 1.2, ..base }, &mut Room, tap)
        .unwrap();
    assert_eq!(chip_x(&page), resting_x);
    assert!(page.snapshot().unwrap().moves_on);

    page.step_inputs(&[], &[], Surface { now: 1.245, ..base }, &mut Room, tap)
        .unwrap();
    assert!((chip_x(&page) - resting_x).abs() > 2.);
    assert!(page.snapshot().unwrap().moves_on);

    page.step_inputs(&[], &[], Surface { now: 1.55, ..base }, &mut Room, tap)
        .unwrap();
    assert!((chip_x(&page) - resting_x).abs() < 1e-6);
    assert!(!page.snapshot().unwrap().moves_on);
}

#[test]
fn percent_chart_local_pie_zoom_and_paged_preview_match_swift() {
    use loom_render::step_fills::StepFills;
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Change, Input, TimedInput},
        },
        display::Step,
        layout::tree::Kind,
        page::{Page, Surface},
    };
    let source = r##"
VStack(spacing: 0) {
    Chart(
        type: .percent,
        series: [
            ["id": "a", "name": "Alpha", "color": "#2ea6ff", "values": [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]],
            ["id": "b", "name": "Beta", "color": "#ff4455", "values": [90, 80, 70, 60, 50, 40, 30, 20, 10, 0]]
        ],
        x: [1704067200, 1704153600, 1704240000, 1704326400, 1704412800, 1704499200, 1704585600, 1704672000, 1704758400, 1704844800],
        options: ["zoomToPie": true]
    ).frame(width: 240, height: 180)
    ChartPreview(
        type: .percent,
        series: [
            ["id": "a", "name": "Alpha", "color": "#2ea6ff", "values": [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]],
            ["id": "b", "name": "Beta", "color": "#ff4455", "values": [90, 80, 70, 60, 50, 40, 30, 20, 10, 0]]
        ],
        x: [1704067200, 1704153600, 1704240000, 1704326400, 1704412800, 1704499200, 1704585600, 1704672000, 1704758400, 1704844800],
        options: ["zoomToPie": true]
    ).frame(width: 240, height: 48)
}.frame(width: 240, height: 228)
"##;
    struct PieRoom;
    impl AccessHost for PieRoom {}
    impl TextHost for PieRoom {
        fn weighted_width(&mut self, label: &str, _: f32, _: &str) -> Option<f64> {
            Some(label.chars().count() as f64 * 7.)
        }
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer { size: Size { width: 10., height: 16. }, reusable: true }
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }
    let bytes = compiled(source);
    let base = Surface {
        viewport: Size { width: 240., height: 228. },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut PieRoom).unwrap();
    let tap = |_, _, _| Tap {
        local: Point { x: 0., y: 0. },
        window: Point { x: 0., y: 0. },
        modifiers: 0,
    };
    let chart_bounds = Frame { x: 0., y: 0., width: 240., height: 180. };
    let preview_bounds = Frame { x: 0., y: 180., width: 240., height: 48. };
    let read_pair = |page: &Page| {
        let snap = page.snapshot().unwrap();
        let drawing = snap.display.drawing().unwrap();
        let chart_src = drawing
            .commands
            .iter()
            .find(|c| matches!(c.step, Step::Control { kind: Kind::Chart, .. }))
            .unwrap()
            .chart(snap.session, snap.layout)
            .unwrap()
            .unwrap();
        let preview_src = drawing
            .commands
            .iter()
            .find(|c| matches!(c.step, Step::Control { kind: Kind::ChartPreview, .. }))
            .unwrap()
            .chart(snap.session, snap.layout)
            .unwrap()
            .unwrap();
        let chart = chart_src.stroke_chart(chart_bounds, 2., false).unwrap().unwrap();
        let preview = preview_src
            .stroke_preview(
                Frame { x: 16., y: 181., width: 208., height: 46. },
                2.,
                false,
            )
            .unwrap()
            .unwrap();
        let preview_fills = StepFills::step_preview(&preview_src, &snap, preview_bounds)
            .unwrap()
            .unwrap();
        (chart, preview, preview_fills)
    };

    let (before_chart, before_preview, _) = read_pair(&page);
    assert!(before_chart.sectors.is_empty());
    assert_eq!(before_chart.bands.len(), 2);
    assert!(before_chart.zoom.is_none());
    assert!(before_preview.bars.is_empty());

    let click_day = Point { x: 120., y: 90. };
    let open = [
        TimedInput {
            time: 0.1,
            event: Input::ClickPress { point: click_day, clicks: 1 },
        },
        TimedInput {
            time: 0.1,
            event: Input::Release {
                point: click_day,
                window_local: Some(click_day),
                cancelled: false,
            },
        },
    ];
    let (_, changes) = page
        .step_inputs(&[], &open, Surface { now: 0.1, ..base }, &mut PieRoom, tap)
        .unwrap();
    assert!(!changes.iter().any(|c| matches!(c, Change::ChartZoom { .. })));

    let (pie_chart, pie_preview, pie_fills) = read_pair(&page);
    assert_eq!(pie_chart.sectors.len(), 2);
    assert!(pie_chart.bands.is_empty());
    assert!(pie_chart.zoom.is_some());
    assert!(!pie_chart.title.contains(" - "));
    assert!(!pie_preview.bars.is_empty());
    assert!((pie_preview.upper - pie_preview.lower - 1. / 7.).abs() < 1e-6);
    assert!(pie_fills.list().quads.len() > 6);
    let first_day_title = pie_chart.title.clone();

    let click_other_day = Point { x: 30., y: 204. };
    let pick_day = [
        TimedInput {
            time: 0.2,
            event: Input::ClickPress { point: click_other_day, clicks: 1 },
        },
        TimedInput {
            time: 0.2,
            event: Input::Release {
                point: click_other_day,
                window_local: Some(click_other_day),
                cancelled: false,
            },
        },
    ];
    let (_, range_changes) = page
        .step_inputs(&[], &pick_day, Surface { now: 0.2, ..base }, &mut PieRoom, tap)
        .unwrap();
    assert!(!range_changes.iter().any(|c| matches!(c, Change::ChartRange { .. })));
    let (moved_chart, moved_preview, _) = read_pair(&page);
    assert_eq!(moved_chart.sectors.len(), 2);
    assert_ne!(moved_chart.title, first_day_title);
    assert!(moved_preview.lower < 1e-6);
    assert!((moved_preview.upper - 1. / 7.).abs() < 1e-6);

    let zoom_out_pt = Point { x: 24., y: 20. };
    let close = [
        TimedInput {
            time: 0.3,
            event: Input::ClickPress { point: zoom_out_pt, clicks: 1 },
        },
        TimedInput {
            time: 0.3,
            event: Input::Release {
                point: zoom_out_pt,
                window_local: Some(zoom_out_pt),
                cancelled: false,
            },
        },
    ];
    let (_, close_changes) = page
        .step_inputs(&[], &close, Surface { now: 0.3, ..base }, &mut PieRoom, tap)
        .unwrap();
    assert!(!close_changes.iter().any(|c| matches!(c, Change::ChartZoomOut { .. })));
    let (restored_chart, restored_preview, _) = read_pair(&page);
    assert!(restored_chart.sectors.is_empty());
    assert_eq!(restored_chart.bands.len(), 2);
    assert!(restored_chart.zoom.is_none());
    assert!(restored_preview.bars.is_empty());
}

#[test]
fn a_slice_of_an_opened_day_moves_out_and_back_under_the_pointer() {
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
    };
    let source = r#"Chart(type: .percent, zoomToPie: true, x: [1, 2, 3, 4], series: [
        ["id": "a", "values": [1, 2, 3, 4]], ["id": "b", "values": [4, 3, 2, 1]]
    ])"#;
    let bytes = compiled(source);
    let mut surface = Surface {
        viewport: Size {
            width: 240.,
            height: 180.,
        },
        ..Surface::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
    let raised = |page: &Page| {
        let shown = page.snapshot().unwrap();
        let commands = &shown.display.drawing().unwrap().commands;
        let chart = commands
            .iter()
            .find_map(|c| c.chart(shown.session, shown.layout).unwrap())
            .unwrap();
        let drawing = chart
            .stroke_chart(
                Frame {
                    x: 0.,
                    y: 0.,
                    width: 240.,
                    height: 180.,
                },
                1.,
                false,
            )
            .unwrap()
            .unwrap();
        let places: Vec<_> = drawing
            .sectors
            .iter()
            .map(|sector| sector.label.as_ref().unwrap().2)
            .collect();
        (places, shown.moves_on)
    };
    let mut step = |time: f64, events: &[Input]| {
        surface.now = time;
        let events: Vec<_> = events
            .iter()
            .map(|&event| TimedInput { time, event })
            .collect();
        page.step_inputs(&[], &events, surface, &mut Room, |_, _, _| Tap::default())
            .unwrap();
        raised(&page)
    };
    let hover = |x, y| Input::Hover {
        point: Point { x, y },
        leave_local: None,
        content_changed: false,
    };
    let point = Point { x: 80., y: 90. };
    step(
        1.,
        &[
            Input::ClickPress { point, clicks: 1 },
            Input::Release {
                point,
                window_local: None,
                cancelled: false,
            },
        ],
    );
    let (rest, _) = step(2., &[hover(20., 20.)]);
    step(2., &[hover(150., 100.)]);
    step(2.02, &[]);
    let (early, moves) = step(2.04, &[]);
    assert!(moves);
    let (out, moves) = (0..60).fold((early.clone(), true), |_, frame| {
        step(2.06 + 0.02 * f64::from(frame), &[])
    });
    assert!(!moves);
    let moved: Vec<_> = (0..2).filter(|&index| out[index] != rest[index]).collect();
    let [slice] = moved[..] else {
        panic!("{rest:?} {out:?}")
    };
    let way = |from: [f64; 2], to: [f64; 2]| (to[0] - from[0]).hypot(to[1] - from[1]);
    let whole = way(rest[slice], out[slice]);
    assert!(way(rest[slice], early[slice]) > 0. && way(rest[slice], early[slice]) < whole);
    step(4., &[hover(20., 20.)]);
    step(4.02, &[]);
    let (back, moves) = step(4.04, &[]);
    assert!(moves && back[slice] != out[slice] && back[slice] != rest[slice]);
}

#[test]
fn a_hidden_slice_of_a_pie_narrows_and_a_shown_one_grows() {
    use loom_runtime::{
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{Page, Surface},
        session::Event,
    };
    let bounds = Frame {
        x: 0.,
        y: 0.,
        width: 240.,
        height: 180.,
    };
    for (kind, rest) in [("pie", [0.5, 0.5]), ("percent", [0.4, 0.6])] {
        let bytes = compiled(&format!(
            r#"
state all = true
on press() {{ all = !all }}
Chart(type: .{kind}, zoomToPie: true, x: [1, 2, 3, 4], visible: all ? ["a", "b", "c"] : ["a", "b"], series: [
    ["id": "a", "values": [1, 2, 3, 4]], ["id": "b", "values": [4, 3, 2, 1]], ["id": "c", "values": [5, 5, 5, 5]]
])"#
        ));
        let mut surface = Surface {
            viewport: Size {
                width: bounds.width,
                height: bounds.height,
            },
            ..Surface::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let point = Point { x: 80., y: 90. };
        let click = [
            Input::ClickPress { point, clicks: 1 },
            Input::Release {
                point,
                window_local: None,
                cancelled: false,
            },
            Input::Leave,
        ]
        .map(|event| TimedInput { time: 0., event });
        page.step_inputs(&[], &click, surface, &mut Room, |_, _, _| Tap::default())
            .unwrap();
        let mut slices = |time: f64, events: &[Event<'_>]| {
            surface.now = time;
            page.step(events, &[], surface, &mut Room).unwrap();
            let shown = page.snapshot().unwrap();
            let commands = &shown.display.drawing().unwrap().commands;
            let chart = commands
                .iter()
                .find_map(|c| c.chart(shown.session, shown.layout).unwrap())
                .unwrap();
            let drawing = chart.stroke_chart(bounds, 1., false).unwrap().unwrap();
            let slices = drawing.sectors.iter().map(|sector| sector.slice);
            let fractions: Vec<_> = slices.map(|slice| (slice.series, slice.fraction)).collect();
            (fractions, shown.moves_on)
        };
        let press = [Event::Handler("press", &[])];
        let hidden = |weight: f64| weight / (1. + weight);
        let near = |found: &[(usize, f64)], third: f64| {
            let wanted = [rest[0] * (1. - third), rest[1] * (1. - third), third];
            assert_eq!(found.len(), 3, "{kind}: {found:?}");
            for (at, &(series, fraction)) in found.iter().enumerate() {
                assert!(series == at && (fraction - wanted[at]).abs() < 1e-9, "{kind}: {found:?} {wanted:?}");
            }
        };
        near(&slices(2., &[]).0, 0.5);
        near(&slices(5., &press).0, 0.5);
        let (narrow, moves) = slices(5.05, &[]);
        near(&narrow, hidden((-0.9_f64).exp()));
        assert!(moves, "{kind}");
        let (gone, moves) = (2..60).fold((narrow, true), |_, frame| slices(5. + 0.05 * f64::from(frame), &[]));
        assert_eq!(gone, [(0, rest[0]), (1, rest[1])], "{kind}");
        assert!(!moves, "{kind}");
        assert_eq!(slices(10., &press).0, gone, "{kind}");
        near(&slices(10.05, &[]).0, hidden(1. - (-0.9_f64).exp()));
    }
}

#[test]
fn a_zoomed_pie_strip_is_told_and_stepped_by_its_pages() {
    use loom_runtime::{
        access::{Role, offered_actions},
        controls::{
            Point,
            actions::Tap,
            batch::{Input, TimedInput},
        },
        page::{AccessAction, Page, Surface},
    };
    let series = r##"[
            ["id": "a", "name": "Alpha", "color": "#2ea6ff", "values": [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]],
            ["id": "b", "name": "Beta", "color": "#ff4455", "values": [90, 80, 70, 60, 50, 40, 30, 20, 10, 0]]
        ]"##;
    let days = "[1704067200, 1704153600, 1704240000, 1704326400, 1704412800, 1704499200, 1704585600, 1704672000, 1704758400, 1704844800]";
    let source = format!(
        r##"
VStack(spacing: 0) {{
    Chart(type: .percent, series: {series}, x: {days}, options: ["zoomToPie": true]).frame(width: 240, height: 180)
    ChartPreview(type: .percent, series: {series}, x: {days}, options: ["zoomToPie": true]).frame(width: 240, height: 48)
}}.frame(width: 240, height: 228)
"##
    );
    let base = Surface { viewport: Size { width: 240., height: 228. }, accessibility: true, ..Surface::default() };
    let bytes = compiled(&source);
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
    let strip = |page: &Page| {
        let shown = page.snapshot().unwrap();
        let row = shown.access.iter().position(|node| node.role == Role::Slider).unwrap();
        let offered = offered_actions(shown.session, shown.layout, shown.access[row].instance).unwrap();
        let names: Vec<_> = offered.into_iter().map(|offered| offered.name).collect();
        (shown.revision, row as u32, names, shown.access[row].value.clone().unwrap_or_default())
    };
    let step = |page: &mut Page, index| {
        let (revision, row, ..) = strip(page);
        page.accessibility_action(revision, row, AccessAction::Chart(index), Tap::default(), &mut Room).unwrap()
    };
    assert_eq!(strip(&page).2, ["Shorter Period", "Longer Period", "Reset Range"]);

    let day = Point { x: 120., y: 90. };
    let open = [
        TimedInput { time: 0.1, event: Input::ClickPress { point: day, clicks: 1 } },
        TimedInput { time: 0.1, event: Input::Release { point: day, window_local: Some(day), cancelled: false } },
    ];
    page.step_inputs(&[], &open, Surface { now: 0.1, ..base }, &mut Room, |_, _, _| Tap::default()).unwrap();
    let (_, _, names, first) = strip(&page);
    assert_eq!(names, ["Previous", "Next"]);
    assert_ne!(first, "0%–100%");

    let mut told = vec![first.clone()];
    while step(&mut page, 1) {
        told.push(strip(&page).3);
        assert!(told.len() <= 7);
    }
    assert_eq!(told.last().unwrap(), "86%–100%");
    assert!(told.windows(2).all(|pair| pair[0] != pair[1]));
    assert!(!step(&mut page, 2));
    for _ in 1..told.len() {
        assert!(step(&mut page, 0));
    }
    assert_eq!(strip(&page).3, first);
}

#[test]
fn keyframe_start_angle_animates_conic_gradient_without_missing_operands() {
    use loom_render::scene_drawing::SceneDrawing;
    use loom_runtime::{
        display::{GradientShape, Step},
        page::{Page, Surface},
    };
    let source = r##"
Rect()
    .gradient(type: "conic", colors: ["#ff0000", "#0000ff"], startAngle: 0)
    .keyframes(duration: 1.0, curve: "linear", startAngle: [0, 3.141592653589793])
    .frame(width: 80, height: 80)
"##;
    let bytes = compiled(source);
    let viewport = Size { width: 80., height: 80. };
    let frame = Frame { x: 0., y: 0., width: 80., height: 80. };
    let surface = |now| Surface { viewport, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.0), &mut Room).unwrap();
    let conic_angle = |page: &mut Page, now: f64| {
        let shot = page.step(&[], &[], surface(now), &mut Room).unwrap();
        let scene = shot.display.drawing().unwrap();
        assert!(scene.missing.is_empty());
        let drawing = SceneDrawing::new(scene, frame, &(), shot.display).unwrap();
        assert_eq!(drawing.list().gradients.len(), 1);
        let angle = scene
            .commands
            .iter()
            .find_map(|c| match c.step {
                Step::Shade { gradient, .. } => match scene.gradients[gradient as usize].shape {
                    GradientShape::Conic { angle, .. } => Some(angle),
                    _ => None,
                },
                _ => None,
            })
            .unwrap();
        (angle, shot.moves_on)
    };
    let (a0, moving0) = conic_angle(&mut page, 0.0);
    assert!(a0.abs() < 1e-6);
    assert!(moving0);
    let (a25, moving25) = conic_angle(&mut page, 0.25);
    assert!((a25 - std::f64::consts::FRAC_PI_4).abs() < 1e-3);
    assert!(moving25);
    let (a50, moving50) = conic_angle(&mut page, 0.5);
    assert!((a50 - std::f64::consts::FRAC_PI_2).abs() < 1e-3);
    assert!(moving50);
    let (a75, moving75) = conic_angle(&mut page, 0.75);
    assert!((a75 - 3. * std::f64::consts::FRAC_PI_4).abs() < 1e-3);
    assert!(moving75);
    let (a100, moving100) = conic_angle(&mut page, 1.0);
    assert!(a100.abs() < 1e-6);
    assert!(!moving100);
}

#[test]
fn the_mask_of_a_word_opens_with_its_box_after_the_first_paint() {
    use loom_runtime::{display::{Op, Step}, page::{Page, Surface}, session::Event};
    struct Word;
    impl loom_runtime::access::AccessHost for Word {}
    impl TextHost for Word {
        fn text(&mut self, _: TextItem<'_>, width: f64) -> TextAnswer {
            TextAnswer { size: Size { width: width.min(80.), height: 16. }, reusable: false }
        }

        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
    }
    let bytes = compiled(r##"
state open = false
on toggle() { withAnimation(0.3) { open = !open } }
ZStack(align: .topLeading) {
    HStack(spacing: 0) {
        Text("Row of words").mask { Rect().fill("#000000") }
    }.frame(width: open ? 120 : 0)
}.frame(width: 160, height: 32, align: .topLeading)
"##);
    let mut surface = Surface { viewport: Size { width: 160., height: 32. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Word).unwrap();
    let _ = page.snapshot().unwrap();
    let mut frames = Vec::new();
    for _ in 0..3 {
        for delay in [0., 0.15, 0.85] {
            surface.now += delay;
            let toggle = [Event::Handler("toggle", &[])];
            let events = if delay == 0. { toggle.as_slice() } else { &[] };
            let frame = page.step(events, &[], surface, &mut Word).unwrap();
            let commands = &frame.display.drawing().unwrap().commands;
            let text = commands.iter().any(|c| matches!(c.step, Step::Content(Op::Text { .. })));
            let mask = commands.iter().find_map(|c| match c.step {
                Step::Fill { shell, .. } => Some(shell.frame.width),
                _ => None,
            });
            frames.push((text, mask));
        }
    }
    assert_eq!(frames[0], (true, Some(80.)));
    assert_eq!(frames[1], (true, Some(80.)));
    assert_eq!(frames[5], (false, None));
    assert_eq!(frames[6].1, None);
    assert!(matches!(frames[7], (true, Some(width)) if width > 0. && width < 80.));
    assert_eq!(frames[8], (true, Some(80.)));
}

#[test]
fn the_corners_of_a_keyframe_mask_follow_the_mask_before_the_view() {
    use loom_runtime::{
        display::{Effect, Step},
        page::{Page, Surface},
    };
    let smooth = |mask: &str, view: &str, now: f64| {
        let bytes = compiled(&format!(
            "Rect().fill(\"#ff0000\").frame(width: 100, height: 60).cornerRadius(8, curve: \"{view}\").keyframes(maskWidth: [1, 2], maskRadius: [0.5, 1]{mask}, duration: 1, curve: \"linear\")"
        ));
        let surface = Surface { viewport: Size { width: 100., height: 60. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let shot = page.step(&[], &[], Surface { now, ..surface }, &mut Room).unwrap();
        let scene = shot.display.drawing().unwrap();
        let found = scene.commands.iter().find_map(|command| match &command.step {
            Step::Group { effect: Effect::Clip(shell), .. } if shell.frame.width <= 2. => Some(shell.smooth),
            _ => None,
        });
        found.unwrap()
    };
    for (mask, expected) in [("", [false, true]), (", maskCurve: \"circular\"", [false; 2]), (", maskCurve: \"continuous\"", [true; 2])] {
        for now in [0.5, 2.] {
            assert_eq!(["circular", "continuous"].map(|view| smooth(mask, view, now)), expected, "{mask} {now}");
        }
    }
}

#[test]
fn keyframe_inverted_continuous_round_mask_draws_smooth_cutout_without_missing_operands() {
    use loom_render::{list::Surface as PaintSurface, scene_drawing::SceneDrawing};
    use loom_runtime::{
        display::MaskOperand,
        page::{Page, Surface},
    };
    let smooth_source = r##"
Rect()
    .background("#ff0000")
    .keyframes(
        duration: 1.0,
        curve: "linear",
        maskWidth: [80, 60],
        maskHeight: [80, 60],
        maskRadius: [20, 15],
        maskInvert: true,
        maskCurve: "continuous"
    )
    .frame(width: 100, height: 100)
"##;
    let circular_source = r##"
Rect()
    .background("#ff0000")
    .keyframes(
        duration: 1.0,
        curve: "linear",
        maskWidth: [80, 60],
        maskHeight: [80, 60],
        maskRadius: [20, 15],
        maskInvert: true,
        maskCurve: "circular"
    )
    .frame(width: 100, height: 100)
"##;
    let viewport = Size { width: 100., height: 100. };
    let frame = Frame { x: 0., y: 0., width: 100., height: 100. };
    let surface = |now| Surface { viewport, now, ..Surface::default() };

    let smooth_bytes = compiled(smooth_source);
    let mut smooth_page = Page::open_bytes(&smooth_bytes, Trust::App, &[], &[], surface(0.0), &mut Room).unwrap();
    let smooth_shot = smooth_page.step(&[], &[], surface(0.5), &mut Room).unwrap();
    let smooth_scene = smooth_shot.display.drawing().unwrap();
    assert!(smooth_scene.missing.is_empty());
    let smooth_drawing = SceneDrawing::new(smooth_scene, frame, &(), smooth_shot.display).unwrap();
    assert!(!smooth_drawing.list().paths.is_empty());
    let smooth_data = match &smooth_scene.masks[0] {
        MaskOperand::Path { data, even_odd, .. } => {
            assert!(*even_odd);
            data.as_ref()
        }
        _ => panic!("expected inverted path mask"),
    };
    assert!(!smooth_data.contains(" A"));

    let circular_bytes = compiled(circular_source);
    let mut circular_page = Page::open_bytes(&circular_bytes, Trust::App, &[], &[], surface(0.0), &mut Room).unwrap();
    let circular_shot = circular_page.step(&[], &[], surface(0.5), &mut Room).unwrap();
    let circular_scene = circular_shot.display.drawing().unwrap();
    assert!(circular_scene.missing.is_empty());
    let circular_data = match &circular_scene.masks[0] {
        MaskOperand::Path { data, .. } => data.as_ref(),
        _ => panic!("expected circular path mask"),
    };
    assert!(circular_data.contains(" A"));
    assert_ne!(smooth_data, circular_data);

    let paint_surface = PaintSurface { width: 100., height: 100., scale: 1., effects: true };
    let circular_drawing = SceneDrawing::new(circular_scene, frame, &(), circular_shot.display).unwrap();
    let smooth_layer = loom_render::software::paint(paint_surface, smooth_drawing.list(), &smooth_drawing.content).unwrap();
    let circular_layer = loom_render::software::paint(paint_surface, circular_drawing.list(), &circular_drawing.content).unwrap();
    let smooth_pixels = smooth_layer.bgra();
    let circular_pixels = circular_layer.bgra();
    let center = (50 * 100 + 50) * 4;
    assert_eq!(smooth_pixels[center + 3], 0);
    let border = (5 * 100 + 5) * 4;
    assert_eq!(smooth_pixels[border + 2], 255);
    assert_eq!(smooth_pixels[border + 3], 255);
    let diff = smooth_pixels
        .chunks_exact(4)
        .zip(circular_pixels.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(diff > 0);
}

#[test]
fn a_keyframe_mask_far_larger_than_its_view_keeps_its_size_and_place() {
    use loom_render::{list::Surface as PaintSurface, scene_drawing::SceneDrawing};
    use loom_runtime::page::{Page, Surface};
    let viewport = Size { width: 100., height: 60. };
    let shown = |width: &str, x: &str, inverted: bool, now: f64| {
        let bytes = compiled(&format!(
            "Rect().fill(\"#ff0000\").frame(width: 100, height: 60).keyframes(maskWidth: {width}, maskX: {x}, maskInvert: {inverted}, duration: 1, curve: \"linear\")"
        ));
        let surface = Surface { viewport, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let shot = page.step(&[], &[], Surface { now, ..surface }, &mut Room).unwrap();
        let scene = shot.display.drawing().unwrap();
        assert!(scene.missing.is_empty());
        let drawing = SceneDrawing::new(scene, Frame { x: 0., y: 0., width: 100., height: 60. }, &(), shot.display).unwrap();
        let paint = PaintSurface { width: 100., height: 60., scale: 1., effects: true };
        let layer = loom_render::software::paint(paint, drawing.list(), &drawing.content).unwrap();
        layer.bgra().chunks_exact(4).filter(|pixel| pixel[3] == 255).count()
    };
    let huge = "[pow(10, 300), pow(10, 300)]";
    for now in [0.5, 2.] {
        for (width, x) in [("[2000000, 2000000]", "[750000, 750000]"), (huge, "[0, 0]")] {
            assert_eq!(shown(width, x, false, now), 6000, "{width} {now}");
            assert_eq!(shown(width, x, true, now), 0, "{width} {now}");
        }
    }
    for (width, x) in [("[20, 20]", huge), ("[20, pow(10, 308) * 10]", "[0, pow(10, 300)]")] {
        assert_eq!(shown(width, x, false, 2.), 0, "{width}");
        assert_eq!(shown(width, x, true, 2.), 6000, "{width}");
    }
}

#[test]
fn keyframe_text_reveal_plays_holds_and_respects_precedence() {
    use loom_runtime::{
        display::{Effect, Step},
        page::{Page, Surface},
    };
    let source = r##"
Text("Hello world")
    .keyframes(duration: 1.0, curve: "linear", reveal: [0, 5])
    .frame(width: 120, height: 30)
"##;
    let bytes = compiled(source);
    let viewport = Size { width: 120., height: 30. };
    let surface = |now| Surface { viewport, now, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(0.0), &mut Room).unwrap();
    let sample = |page: &mut Page, now: f64| {
        let shot = page.step(&[], &[], surface(now), &mut Room).unwrap();
        let scene = shot.display.drawing().unwrap();
        assert!(scene.missing.is_empty());
        let reveal = scene.commands.iter().find_map(|c| match c.step {
            Step::Group { effect: Effect::TextReveal { reveal, .. }, .. } => Some(reveal),
            _ => None,
        });
        (reveal, scene.reveals.len(), shot.moves_on)
    };
    let (r0, n0, m0) = sample(&mut page, 0.0);
    assert_eq!(n0, 1);
    assert!(m0);
    assert_eq!(r0.unwrap().count(11), 0);

    let (r50, n50, m50) = sample(&mut page, 0.5);
    assert_eq!(n50, 1);
    assert!(m50);
    let mid = r50.unwrap();
    assert!((mid.progress - 0.5).abs() < 1e-3);
    assert_eq!(mid.count(11), 3);

    let (r_hold, n_hold, m_hold) = sample(&mut page, 2.0);
    assert_eq!(n_hold, 1);
    assert!(!m_hold);
    let held = r_hold.unwrap();
    assert_eq!(held.progress, 1.0);
    assert_eq!(held.count(11), 5);

    let masked_source = r##"
Text("Hello world")
    .keyframes(duration: 1.0, curve: "linear", reveal: [0, 5], maskWidth: [20, 80], maskHeight: [30, 30])
    .frame(width: 120, height: 30)
"##;
    let masked_bytes = compiled(masked_source);
    let mut masked_page = Page::open_bytes(&masked_bytes, Trust::App, &[], &[], surface(0.0), &mut Room).unwrap();
    let masked_shot = masked_page.step(&[], &[], surface(0.5), &mut Room).unwrap();
    let masked_scene = masked_shot.display.drawing().unwrap();
    assert!(masked_scene.missing.is_empty());
    assert!(masked_scene.reveals.is_empty());
    assert!(masked_scene.commands.iter().all(|c| !matches!(c.step, Step::Group { effect: Effect::TextReveal { .. }, .. })));
}

#[test]
fn reduced_motion_shows_the_end_of_a_keyframe_mask_and_of_a_text_reveal() {
    use loom_runtime::{
        display::{Effect, Step},
        page::{Page, Surface},
    };
    let viewport = Size { width: 120., height: 80. };
    let masks = "maskWidth: [20, 60], maskHeight: [10, 40], maskRadius: [5, 20], maskX: [0, 8]";
    let text = "Text(\"Hello world\").frame(width: 120, height: 30)";
    let rect = "Rect().fill(\"#ff0000\").frame(width: 80, height: 60)";
    let draw = |view: &str, keys: &str, now: f64, reduces_motion: bool| {
        let bytes = compiled(&format!("{view}.keyframes({keys}, duration: 1)"));
        let surface = Surface { viewport, reduces_motion, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let shot = page.step(&[], &[], Surface { now, ..surface }, &mut Room).unwrap();
        let scene = shot.display.drawing().unwrap();
        let effects: Vec<_> = scene.commands.iter().filter_map(|command| match &command.step {
            Step::Group { effect: effect @ (Effect::Clip(_) | Effect::TextReveal { .. } | Effect::Mask { .. }), .. } => Some(format!("{effect:?}")),
            _ => None,
        }).collect();
        (effects, scene.masks.len(), shot.moves_on)
    };
    for (view, keys) in [
        (rect, masks.to_string()),
        (rect, format!("{masks}, maskCurve: \"circular\", maskInvert: true")),
        (rect, format!("{masks}, repeat: 0")),
        (text, "reveal: [0, 5]".to_string()),
        (text, format!("{masks}, reveal: [0, 5]")),
    ] {
        let calm = draw(view, &keys, 0.25, true);
        assert_eq!(calm.0.len(), 1, "{keys}: {calm:?}");
        assert!(!calm.2);
        assert_eq!(calm, draw(view, &keys.replace(", repeat: 0", ""), 2., false), "{keys}");
    }
    let still = |view: &str, keys: &str| draw(view, keys, 0.25, true).0.len();
    assert_eq!(still(rect, "maskRect: [[0, 0, 10, 10], [0, 0, 20, 20]]"), 0);
    assert_eq!(still(rect, "reveal: [0, 5]"), 0);
    assert_eq!(still(&format!("{rect}.scrub(by: 0.5)"), masks), 0);
}

#[test]
fn optical_glass_radius_uses_scalar_corner_radius_while_fallback_keeps_corners() {
    use loom_runtime::display::{Scene, Step};
    let bytes = drawing_document(r#"
VStack {
    ZStack {}.frame(width: 160, height: 72).cornerRadius(topLeading: 10, topTrailing: 10, bottomLeading: 10, bottomTrailing: 10).glass()
    ZStack {}.frame(width: 160, height: 72).cornerRadius(8).cornerRadius(topLeading: 4, topTrailing: 15, bottomLeading: 31, bottomTrailing: 9).glass()
    ZStack {}.frame(width: 160, height: 72).cornerRadius(topLeading: 4, topTrailing: 15, bottomLeading: 31, bottomTrailing: 9).glass()
}
"#);
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene, size) = (PageLayout::default(), Scene::default(), Size { width: 200., height: 240. });
    page.show(&mut session, &mut Lines, size).unwrap();
    page.scene(size, Grid::default(), &mut scene);
    let got: Vec<_> = scene.glass.iter().map(|(r, style)| {
        let radii = scene.commands[r.start as usize..(r.start + r.count) as usize].iter().find_map(|c| match c.step {
            Step::Fill { shell, .. } => Some(shell.radii),
            _ => None,
        }).unwrap();
        (style.radius, radii)
    }).collect();
    assert_eq!(got, [(Some(16.), [10.; 4]), (Some(8.), [4., 15., 9., 31.]), (Some(16.), [4., 15., 9., 31.])]);
}

#[test]
fn a_field_whose_frame_the_app_draws_has_no_plate_and_its_text_starts_at_the_edge() {
    use loom_runtime::{controls::{field_label::FieldLabel, field_style::FieldHost}, display::{Op, Step}, layout::tree::Kind, page::{Page, Surface}};
    for (look, rtl) in [("", false), ("", true), (".background(\"#ff0000\")", false), (" }.opacity(0.5)", false)] {
        let faded = look.starts_with(' ');
        let group = if faded { "VStack { " } else { "" };
        let bytes = compiled(&format!("state text = \"abc\"\n{group}TextField(\"Name\", text: $text).frame(width: 200, height: 30){look}"));
        let base = Surface { viewport: Size { width: 200., height: 30. }, right_to_left: rtl, grid: loom_runtime::display::Grid { factor: 1., backing: 1. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
        for bare in [false, true, false] {
            let fields = FieldHost { hosts_text_fields: bare, ..FieldHost::PLAIN };
            page.step(&[], &[], Surface { fields, ..base }, &mut Room).unwrap();
            let view = page.snapshot().unwrap();
            let fills = match view.display.drawing() {
                Some(scene) => scene.commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count(),
                None => view.display.ops.iter().filter(|op| matches!(op, Op::Fill { .. })).count(),
            };
            assert_eq!(view.display.drawing().is_some(), faded);
            assert_eq!(fills, usize::from(!bare), "{look} {rtl} {bare}");
            let field = view.session.instances().iter().position(|i| Kind::from_code(i.kind) == Some(Kind::TextField)).unwrap() as u32;
            let layer = view.display.layers.iter().find(|layer| layer.instance == field).unwrap();
            let label = FieldLabel::read(view.layout, view.session, layer).unwrap().unwrap();
            let place = match (bare, rtl) {
                (false, _) => (10., 180.),
                (true, false) => (0., 192.),
                (true, true) => (8., 192.),
            };
            assert_eq!((label.frame.x, label.frame.width), place, "{look} {rtl} {bare}");
        }
    }
}

struct FieldViews;
impl loom_runtime::access::AccessHost for FieldViews {}
impl TextHost for FieldViews {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        Room.text(item, width)
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn page_control(&mut self, _: u32, width: f64, _: &Session<'_>) -> Option<Size> {
        Some(Size { width, height: 34. })
    }
    fn page_hosts_field(&mut self, _: u32, width: f64, _: &Session<'_>) -> bool {
        width == 100.
    }
}

#[test]
fn only_a_field_the_app_gives_a_view_loses_the_page_text() {
    use loom_runtime::{controls::field_style::FieldHost, display::Op, page::{Page, Surface}};
    for (value, opacity) in [("", ""), ("abc", ""), ("abc", ".opacity(0.5)")] {
        let source = format!("state text = \"{value}\"\nVStack {{ TextField(\"Name\", text: $text).lineLimit(3).frame(width: 200)\nTextField(\"Bio\", text: $text).lineLimit(3).frame(width: 100) }}{opacity}");
        let bytes = compiled(&source);
        let base = Surface { viewport: Size { width: 200., height: 80. }, grid: loom_runtime::display::Grid { factor: 1., backing: 1. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut FieldViews).unwrap();
        for hosts_text_fields in [false, true, false] {
            let fields = FieldHost { hosts_text_fields, ..FieldHost::PLAIN };
            page.step(&[], &[], Surface { fields, ..base }, &mut FieldViews).unwrap();
            let view = page.snapshot().unwrap();
            let texts = view.display.ops.iter().filter(|op| matches!(op, Op::Text { .. })).count();
            assert_eq!(texts, if hosts_text_fields { 1 } else { 2 }, "{value} {opacity} {hosts_text_fields}");
            let (plain_index, plain) = view.display.layers.iter().enumerate().find(|(_, layer)| {
                view.layout.layout.tree.n(layer.element).kind == loom_runtime::layout::tree::Kind::TextField
                    && layer.frame.width == 200.
            }).unwrap();
            assert_eq!(plain.frame.height, 34.);
            assert!(view.display.ops(plain_index).iter().any(|op| matches!(op, Op::Text { .. })));
        }
    }
}

#[test]
fn a_field_takes_its_inset_and_its_side_from_the_app() {
    use loom_runtime::{controls::{field_label::FieldLabel, field_style::FieldHost}, layout::{style::Align, tree::Kind}, page::{Page, Surface}};
    let (latin, hebrew) = ("abc", "\u{5d0}\u{5d1}");
    for (text, limit, by_text) in [(latin, 1, Align::Start), (hebrew, 1, Align::End), ("", 1, Align::Start), (hebrew, 3, Align::Start)] {
        let bytes = compiled(&format!("state text = \"{text}\"\nTextField(\"\u{5d2}\", text: $text).lineLimit({limit}).frame(width: 200, height: 60)"));
        let base = Surface { viewport: Size { width: 200., height: 60. }, grid: loom_runtime::display::Grid { factor: 1., backing: 1. }, ..Surface::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], base, &mut Room).unwrap();
        for (inset, follows) in [(8., false), (0., false), (3., true), (8., false)] {
            let fields = FieldHost { text_field_inset: inset, aligns_by_writing_direction: follows, ..FieldHost::PLAIN };
            page.step(&[], &[], Surface { fields, ..base }, &mut Room).unwrap();
            let view = page.snapshot().unwrap();
            let field = view.session.instances().iter().position(|i| Kind::from_code(i.kind) == Some(Kind::TextField)).unwrap() as u32;
            let layer = view.display.layers.iter().find(|layer| layer.instance == field).unwrap();
            let label = FieldLabel::read(view.layout, view.session, layer).unwrap().unwrap();
            let edge = if limit > 1 { 10. } else { inset + 2. };
            assert_eq!((label.frame.x, label.frame.width), (edge, 200. - 2. * edge), "{text} {limit} {inset}");
            assert_eq!(label.align, if follows { by_text } else { Align::Start }, "{text} {limit} {inset}");
        }
        assert!(page.step(&[], &[], Surface { fields: FieldHost { text_field_inset: f64::NAN, ..FieldHost::PLAIN }, ..base }, &mut Room).is_err());
    }
}

#[test]
fn a_dash_added_mid_animation_does_not_pick_up_a_new_phase_track() {
    use loom_runtime::{display::{Grid, Scene, Stage, Step}, model::SlotId, session::{Event, Input}};

    for (initial, plays) in [("nil", false), ("[]", true), ("[8, 4]", true)] {
        let source = format!(r#"
state dashed = false
Rect().frame(width: 80, height: 44).cornerRadius(topLeading: 12, topTrailing: 2, bottomLeading: 6, bottomTrailing: 12).border("accent", width: 3)
    .dash(dashed ? [8, 4] : {initial}).keyframes(lineDashPhase: [0, 48], lineWidth: [2, 5], duration: 1)
"#);
        let bytes = compiled(&source);
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let size = Size { width: 100., height: 60. };
        let mut scene = Scene::default();
        page.show(&mut session, &mut Lines, size).unwrap();
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        session.step(&[Event::Set(SlotId(0), Input::Bool(true))]).unwrap();
        page.show(&mut session, &mut Lines, size).unwrap();
        page.scene_at(Stage::at(0.25), size, Grid::default(), &mut scene);
        let stroke = scene.commands.iter().find_map(|c| match c.step {
            Step::Path { stroke: Some(stroke), .. } | Step::Border { stroke, .. } if stroke.dash.count == 2 => Some(stroke),
            _ => None,
        }).unwrap();
        assert!(stroke.width > 2. && stroke.width < 5.);
        if plays {
            assert_eq!(stroke.phase, 12.);
        } else {
            assert_eq!(stroke.phase, 0.);
        }
    }
}

#[test]
fn a_hovered_view_that_hides_goes_or_moves_away_is_left_under_a_resting_pointer() {
    use loom_runtime::{controls::{Point, batch::{Input as Control, TimedInput}, actions::Tap}, model::SlotId, session::{Event, Input}};
    use loom_runtime::page::{Page, Surface};
    let surface = Surface { viewport: Size { width: 300., height: 200. }, ..Surface::default() };
    let pad = r##"Rect().fill("#204060").frame(width: 100, height: 100)"##;
    let hover = r#".onHover { heard = heard + (hovering ? "+" : "-") }"#;
    let cases = [
        ("hidden ancestor", format!("VStack {{ {pad}{hover} }}.hidden(gone)")),
        ("removed", format!("ZStack(alignment: .topLeading) {{ if !gone {{ {pad}{hover} }} }}")),
        ("moved away", format!("HStack(spacing: 0) {{ Rect().frame(width: gone ? 150 : 0, height: 100); {pad}{hover} }}")),
    ];
    let rest = Point { x: 20., y: 20. };
    for (name, body) in cases {
        let source = format!("state heard = \"\"\nstate gone = false\nZStack(alignment: .topLeading) {{ {body} }}.fillWidth().fillHeight()");
        let bytes = compiled(&source);
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        page.set_keeps_hovered(true);
        let look = |page: &mut Page<'_>| {
            let input = TimedInput { time: 0., event: Control::Hover { point: rest, leave_local: None, content_changed: true } };
            page.step_inputs(&[], &[input], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
        };
        let heard = |page: &Page<'_>| {
            let session = page.snapshot().unwrap().session;
            session.values().text(session.state()[0]).unwrap().to_string()
        };
        let input = TimedInput { time: 0., event: Control::HoverAction { point: Some(rest), slide: None } };
        page.step_inputs(&[], &[input], surface, &mut Room, |_, _, _| Tap::default()).unwrap();
        assert_eq!(heard(&page), "+", "{name}");
        assert!(!page.hover_moves(rest, None).unwrap(), "{name}");
        page.step(&[Event::Set(SlotId(1), Input::Bool(true))], &[], surface, &mut Room).unwrap();
        assert!(page.hover_moves(rest, None).unwrap(), "{name}");
        look(&mut page);
        look(&mut page);
        assert_eq!(heard(&page), "+-", "{name}");
        assert!(!page.hover_moves(rest, None).unwrap(), "{name}");
    }
}

#[test]
fn single_side_borders_have_whole_pixel_thickness_across_scales() {
    use loom_runtime::display::{Grid, Scene, Step};
    let rows = (0..5).map(|_| r##"Rect().fill("#ffffff").frame(width: 40, height: 41).border("#ff0000", bottom: 1)"##).collect::<Vec<_>>().join("\n");
    let rows_bytes = compiled(&format!("VStack(spacing: 0) {{\n{rows}\n}}.frame(width: 40, height: 205)"));
    let corner_bytes = compiled(r##"Rect().fill("#ffffff").frame(width: 30, height: 30).border("#ff0000", top: 1, leading: 1)"##);
    let thick_bytes = compiled(r##"Rect().fill("#ffffff").frame(width: 40, height: 40).border("#ff0000", bottom: 1.5)"##);
    let red_fills = |bytes: &[u8], size: Size, grid: Grid| -> Vec<Frame> {
        let mut session = Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        page.show(&mut session, &mut Lines, size).unwrap();
        page.scene(size, grid, &mut scene);
        scene.commands.iter().filter_map(|c| match c.step { Step::Fill { shell, color } if color[0] > 0.9 && color[1] < 0.1 => Some(shell.frame), _ => None }).collect()
    };
    assert_eq!(red_fills(&thick_bytes, Size { width: 40., height: 40. }, Grid { factor: 1.0, backing: 1.0 })[0].height, 1.5);
    assert_eq!(red_fills(&rows_bytes, Size { width: 40., height: 205. }, Grid { factor: 2.0, backing: 1.0 })[0].height, 1.0);
    for (scale, expected) in [(1.0, 1.0), (1.25, 1.0), (1.5, 1.0), (1.75, 2.0), (2.0, 2.0)] {
        let grid = Grid { factor: 1.0, backing: scale };
        let fills = red_fills(&rows_bytes, Size { width: 40., height: 205. }, grid);
        assert_eq!(fills.len(), 5, "scale {scale}");
        for (i, f) in fills.iter().enumerate() {
            assert!((f.height * scale - expected).abs() < 1e-9 && (f.y + f.height - ((i + 1) * 41) as f64).abs() < 1e-9, "row {i} at {scale}: {f:?}");
        }
        let sides = red_fills(&corner_bytes, Size { width: 30., height: 30. }, grid);
        assert_eq!(sides.len(), 2);
        assert!((sides[0].height * scale - expected).abs() < 1e-9 && (sides[1].width * scale - expected).abs() < 1e-9 && (sides[1].y - sides[0].height).abs() < 1e-9);
    }
}

#[test]
fn fractional_path_follows_its_fractionally_shifted_parent() {
    use loom_render::scene_strokes::AnchoredPaths;
    use loom_runtime::{display::{Grid, Step}, page::{Page, Surface}};
    let bytes = compiled(r#"
ZStack(alignment: .topLeading) {
    ZStack {
        Path("M0 0 L12 6 L0 12 Z").fill("red").frame(width: 6.5, height: 6.5).pixelSnap(false)
    }.frame(width: 6.5, height: 6.5).pixelSnap(false).offset(x: 0.75, y: 0.75)
}.frame(width: 8, height: 8)
"#);
    for backing in [1., 2.] {
        let surface = Surface {
            viewport: Size { width: 8., height: 8. },
            grid: Grid { factor: 1., backing },
            ..Surface::default()
        };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let snap = page.snapshot().unwrap();
        let scene = snap.display.drawing().unwrap();
        let paths = AnchoredPaths::new(scene, RuntimeFrame { display: snap.display, resources: snap.layout });
        let (at, frame) = scene.commands.iter().enumerate().find_map(|(at, c)| match c.step {
            Step::Path { frame, .. } => Some((at, frame)),
            _ => None,
        }).unwrap();
        assert_eq!(paths.frame(at, frame), frame);
    }
}

#[test]
fn an_endless_arc_is_drawn_from_its_clock_and_the_page_can_rest_without_it() {
    use loom_runtime::{display::Endless, page::{Page, Surface}};
    let bytes = compiled("VStack { InfiniteProgress(nil, lineWidth: 2).frame(width: 20, height: 20) Text(\"A\") }");
    let surface = |now, inactive| Surface { viewport: Size { width: 100., height: 100. }, now, inactive, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(1., false), &mut Room).unwrap();
    let arc = |page: &Page<'_>| -> Option<(Option<Endless>, Vec<[f64; 2]>)> {
        let view = page.snapshot().unwrap();
        let scene = view.display.drawing().unwrap();
        let points = scene.outline(0)?.with_prefix(|_, points, _| points.to_vec())?;
        Some(((0..scene.commands.len()).find_map(|at| scene.arc_at(at)), points))
    };
    assert_eq!((arc(&page), page.schedule_without(true).1.is_finite()), (None, true));
    let mut first = None;
    for (now, inactive) in [(1.1, false), (1.15, false), (1.3, false), (7., false), (7.01, true), (30.3, true), (30.31, false), (37., false)] {
        page.step(&[], &[], surface(now, inactive), &mut Room).unwrap();
        let (mark, shown) = arc(&page).unwrap();
        assert_eq!((mark.is_none(), page.schedule_without(true)), (inactive, (false, f64::INFINITY)));
        let (is_moving, due) = page.motion_schedule();
        assert!(!is_moving && if inactive { due.is_infinite() } else { due > now && due <= now + 0.017 }, "{now} {due}");
        let far = |known: &[[f64; 2]]| known.len() != shown.len() || known.as_flattened().iter().zip(shown.as_flattened()).any(|(a, b)| (a - b).abs() > 1e-9);
        let Some(mark) = mark else { continue };
        assert!(!far(&mark.path(now).unwrap().points), "at {now}");
        if now < 7.01 {
            let first = *first.get_or_insert(mark);
            assert!(!far(&first.path(now).unwrap().points), "by the first clock at {now}");
        }
    }
    page.set_native_loops();
    page.set_host_insets(Some([1., 0.])).unwrap();
    page.step(&[], &[], surface(38., false), &mut Room).unwrap();
    assert!(arc(&page).unwrap().0.is_none());
}

#[test]
fn software_chart_draws_the_prepared_plot_and_labels() {
    use loom_render::{
        bindings::{PageScene, Prepared}, list::{Surface as Target, TextLine}, scene_drawing::SceneDrawing,
        software::{Glyph, GlyphMask, GlyphSource, PaintError, paint_with_text}, step_fills::{Label, StepFills},
    };
    use loom_runtime::{display::{Scene, Shell, Step}, page::{Page, Surface}};

    struct Letters;
    impl GlyphSource for Letters {
        fn glyphs(&self, line: TextLine, scale: f32, draw: &mut dyn FnMut(Glyph<'_>) -> Result<(), PaintError>) -> Result<(), PaintError> {
            assert_eq!(line.block, 7);
            draw(GlyphMask {
                origin: [(line.x * scale) as i32, (line.baseline * scale) as i32],
                width: 1, coverage: &[255], rgba: [0., 0., 0., 1.],
            }.into())
        }
    }

    for kind in ["line", "area", "stackedArea", "bars", "stackedBars", "percent"] {
        let bytes = compiled(&format!(r#"Chart(type: .{kind}, series: [["id": "visits", "values": [9, 3, 5]], ["id": "replies", "values": [2, 4, 3]]], x: [1, 2, 3])"#));
        for scale in [1., 2.] {
            let frame = Frame { width: 200., height: 160., ..Frame::default() };
            let surface = Surface {
                viewport: Size { width: frame.width, height: frame.height },
                grid: Grid { factor: 1., backing: scale }, ..Surface::default()
            };
            let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
            let snap = page.snapshot().unwrap();
            let scene = snap.display.drawing().unwrap();
            let [cmd] = scene.commands.as_slice() else { panic!("expected isolated Chart") };
            let src = cmd.chart(snap.session, snap.layout).unwrap().unwrap();
            let drawing = StepFills::step_chart(&src, &snap, frame, |_, _, _|
                Ok(Label { block: 7, width: 8., height: 12., ascent: 9. })
            ).unwrap().unwrap();
            let steps = [(cmd.instance, drawing)];
            let page_scene = PageScene::new(&snap, Prepared { steps: &steps, ..Default::default() });
            let runtime = page_scene.frame();
            let prepared = steps[0].1.list();
            assert!(!prepared.text.is_empty());
            assert!(prepared.dashes.is_empty());
            let software = SceneDrawing::new(scene, frame, runtime.resources, snap.display).unwrap();
            let target = Target { width: 200., height: 160., scale: scale as f32, effects: true };
            let target_frame = software.frame(runtime);
            let reference = paint_with_text(target, prepared, target_frame, &Letters).unwrap();
            assert!(reference.bgra().iter().any(|&v| v != 0));
            let actual = paint_with_text(target, software.list(), target_frame, &Letters).unwrap();
            assert!(actual.bgra() == reference.bgra(), "{kind} at {scale}x");

            let fill = loom_runtime::display::Command {
                step: Step::Fill { shell: Shell { frame, radii: [0.; 4], smooth: false }, color: [1.; 4] }, ..*cmd
            };
            let mut neighbors = Scene::default();
            neighbors.commands = vec![fill, *cmd, fill];
            let mixed = SceneDrawing::new(&neighbors, frame, runtime.resources, snap.display).unwrap();
            let whole = mixed.list().whole;
            let (first, rest) = whole.quads.split_first().unwrap();
            let (last, chart) = rest.split_last().unwrap();
            assert!(*first && *last && !chart.iter().any(|&v| v));
            assert!(!whole.layers.iter().any(|&v| v));
        }
    }
}

#[path = "runtime/checkmark.rs"]
mod checkmark;
#[path = "runtime/pie_chart.rs"]
mod pie_chart;
