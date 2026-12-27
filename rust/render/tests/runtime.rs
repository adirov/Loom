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
        departing_pictures: &[(true, picture)],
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
            (format!("{:?} {:?}", scene.commands, paths.collect::<Vec<_>>()), scene.wake)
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
    assert_eq!(drawn("", false), "disc, ink");
    assert_eq!(drawn(", cutout: true", false), "group 3, disc, erase 1, black");
    assert_eq!(drawn(", badge: [24, 19, 22, 22]", false), "group 4, disc, ink, erase 1, black");
    assert_eq!(drawn(", cutout: true, badge: [24, 19, 22, 22]", false), "group 4, disc, erase 2, black, black");
    assert_eq!(drawn(", badge: [24, 19, 0, 22]", false), "group 2, disc, ink");
    assert_eq!(drawn(", cutout: true, badge: [24, 19, 22, 22]", true), "disc, ink");
}

#[test]
fn what_moves_gets_an_even_beat_from_a_host_that_calls_with_every_refresh() {
    use loom_runtime::page::{Page, Surface};
    let bytes = compiled("VStack { Text(\"A\").keyframes(scale: [1, 1.5, 1], duration: 60) }");
    let surface = |now| Surface { viewport: Size { width: 100., height: 100. }, now, ..Surface::default() };
    for opened in [10., 1_798_390_000.] {
        for (rate, pictures, latest) in [(60, 60, 0.002), (75, 75, 0.0005), (90, 45, 0.002), (120, 60, 0.002), (144, 72, 0.001)] {
            for late in [0., latest] {
                let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface(opened + late), &mut Room).unwrap();
                page.set_native_loops();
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
                assert_eq!(shown, even, "{rate} calls a second, {late} s late, opened at {opened}");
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
    use loom_render::{geometry::Affine, scene_lens::tab_programs};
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
    let draw = |look: &TabLook, scale| tab_programs(look, Affine::IDENTITY, viewport, scale, 1.);
    let inside = look("tabs.items");
    assert!(!inside.whole);
    let rest = draw(&inside, 2.).unwrap();
    assert_eq!(rest.len(), 1);
    let raised = draw(&TabLook { optics: 1., lift: 1., ..inside }, 2.).unwrap();
    assert_eq!(raised.len(), 2);
    assert!(raised.iter().all(|program| *program != rest[0]));
    let faded = draw(&TabLook { opacity: 0.5, ..inside }, 2.).unwrap();
    assert_ne!(faded, rest);
    assert_ne!(draw(&TabLook { dark: false, ..inside }, 2.).unwrap(), rest);
    let whole = look("row");
    assert!(whole.whole);
    let lens = draw(&whole, 2.).unwrap();
    assert_eq!(lens.len(), 1);
    assert_ne!(lens, rest);
    for scale in [0., f64::INFINITY] {
        assert!(draw(&inside, scale).is_none());
    }
    assert!(draw(&TabLook { frame: Frame { width: 0.5, ..inside.frame }, ..inside }, 2.).is_none());
}

#[test]
fn active_pager_slide_targets_pager_rest_after_raw_scroll() {
    use loom_runtime::display::Stage;
    use loom_runtime::layout::{slides::Slides, tree::Kind};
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
    page.show(&mut session, &mut Lines, size).unwrap();
    slides.display(&mut page, Stage::at(0.0), size, Grid::default(), &mut display);

    session.step(&[Event::Set(SlotId(0), Input::Int(0))]).unwrap();
    page.show(&mut session, &mut Lines, size).unwrap();
    slides.display(&mut page, Stage::at(0.0), size, Grid::default(), &mut display);
    let pager = page.layout.tree.nodes.iter().position(|n| n.kind == Kind::HScroll).unwrap() as u32;
    assert_eq!(page.layout.offset(pager).x, 320.);

    page.follow_scroll(pager, 240.);
    assert_eq!(page.layout.offset(pager).x, 560.);
    slides.display(&mut page, Stage::at(0.0), size, Grid::default(), &mut display);
    assert_eq!(page.layout.offset(pager).x, 320.);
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
    let order = |glass: &str| {
        let bytes = compiled(&format!(
            r##"
ZStack {{ Text("2") }}.frame(width: 40, height: 40).background("#3388cc").glass({glass})
"##
        ));
        let surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Room).unwrap();
        let scene = page.snapshot().unwrap().display.drawing().unwrap();
        let blue = [51. / 255., 136. / 255., 204. / 255., 1.];
        let own = scene.commands.iter().position(|c| {
            matches!(c.step, Step::Fill { color, .. } if (0..4).all(|i| (color[i] - blue[i]).abs() < 1e-6))
        });
        let [(range, _)] = scene.glass[..] else { panic!("one glass panel") };
        (own.unwrap(), range.start as usize, (range.start + range.count) as usize)
    };
    for glass in ["radius: 12, interactive: false", r#"radius: 12, look: "baked""#] {
        let (own, start, _) = order(glass);
        assert!(own < start, "{glass}");
    }
    let (own, _, end) = order("radius: 12, forceBlur: true");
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
fn capture_frame_refines_heavy_3d_shaders_to_full_resolution() {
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
    let mut progressive = ScenePictures::default();
    assert!(progressive.prepare(&snap, 1.).unwrap());
    assert!(progressive.refining());
    let coarse = progressive.images()[0].pixels.clone();
    while progressive.refining() {
        assert!(progressive.prepare(&snap, 1.).unwrap());
    }
    let refined = progressive.images()[0].pixels.clone();
    assert_ne!(coarse, refined);
    let mut captured = ScenePictures::default();
    assert!(captured.prepare_frame(&snap, 1., true).unwrap());
    assert!(!captured.refining());
    assert_eq!(captured.images()[0].pixels, refined);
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
fn a_view_that_leaves_shrinks_around_the_center_where_it_is_shown() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    for (look, center) in [
        ("", [50., 40.]),
        (".offset(x: 6, y: -4)", [56., 36.]),
        (".anchor(x: 0, y: 0).scale(0.5)", [45., 35.]),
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
        let frame = sample.frame;
        assert!(sample.pose.scale < 1., "{look}");
        assert_eq!([frame.x + frame.width / 2., frame.y + frame.height / 2.], center, "{look}");
        assert_eq!(sample.zoom, look.contains("keyframes").then_some((1.5, center)), "{look}");
    }
}

#[test]
fn a_growing_view_keeps_its_center_inside_moved_stacks_when_it_or_its_parent_leaves() {
    use loom_runtime::{page::{Page, Surface}, session::{Event, Input}};
    for (inner, outer, center) in [
        ("", "", [50., 40.]),
        (".offset(x: 6, y: -4)", "", [56., 36.]),
        (".offset(x: 6, y: -4)", ".offset(x: 8, y: 8)", [64., 44.]),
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
            Ok(Some(ShownTexture { picture: picture.clone(), is_moving: false }))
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
    let sinks = departure.sinks;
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
                sinks,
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
                sinks: false,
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
        ([icon, prompt], view.display.drawing().and_then(|scene| scene.wake))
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
fn an_open_search_field_that_loads_turns_a_spinner_in_place_of_the_cross() {
    use loom_render::{drawing::Step, page_text::{PageText, field_clip}, search_field::SearchField};
    use loom_runtime::{
        controls::batch::{Input as Press, TimedInput},
        model::SlotId,
        page::{Page, Snapshot, Surface},
        session::{Event, Input},
    };
    fn fins(view: &Snapshot<'_, '_>) -> Vec<(f64, f64)> {
        let commands = view.display.drawing().into_iter().flat_map(|scene| &scene.commands);
        commands
            .filter_map(|c| match c.step {
                Step::Path { frame, stroke: Some(stroke), .. } => Some((frame.x, stroke.color[3])),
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
            (fins(&view), icons(&view), view.display.drawing().and_then(|scene| scene.wake))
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

    let inputs = [
        TimedInput { time: 0.01, event: Input::Press { point } },
        TimedInput {
            time: 0.02,
            event: Input::Release { point, window_local: None, cancelled: false },
        },
    ];
    let changes = page
        .step_inputs(&[], &inputs, surface, &mut Room, |_, local, _| Tap {
            local: local.unwrap_or_default(),
            window: point,
            modifiers: 0,
        })
        .unwrap()
        .1
        .to_vec();
    assert!(!changes.is_empty(), "hitThrough must not block Loom onTap");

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
    let t1 = page.tooltip_target_at(p_first).unwrap();
    tips.aim(t1, Some(p_first), 0.);
    tips.advance(0.8, |id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.1));
    assert!(!tips.is_shown());

    tips.advance(1.1, |id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.1));
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten()),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    tips.aim(t1, Some(Point { x: 150., y: 40. }), 1.2);
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten()),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    let t2 = page.tooltip_target_at(p_second).unwrap();
    tips.aim(t2, Some(p_second), 1.3);
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten()),
        Some(ShownTooltip { text: "Second", at: p_second })
    );

    tips.dismiss();
    tips.aim(t2, Some(Point { x: 25., y: 70. }), 2.0);
    tips.advance(4.0, |id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.1));
    assert!(!tips.is_shown());

    tips.exit();
    let t1_again = page.tooltip_target_at(p_first).unwrap();
    tips.aim(t1_again, Some(p_first), 4.0);
    tips.advance(5.1, |id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.1));
    assert!(tips.is_shown());

    page.step(&[Event::Set(SlotId(1), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(page.tooltip_at(p_first).unwrap(), None);
    assert_eq!(tips.current(|id| page.tooltip_for_identity(id).ok().flatten()), None);

    page.step(&[Event::Set(SlotId(1), Input::Bool(false))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(
        tips.current(|id| page.tooltip_for_identity(id).ok().flatten()),
        Some(ShownTooltip { text: "First", at: p_first })
    );

    page.step(&[Event::Set(SlotId(0), Input::Double(100.))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(tips.current(|id| page.tooltip_for_identity(id).ok().flatten()), None);

    tips.exit();
    let moved_p = Point { x: 20., y: 120. };
    let t_moved = page.tooltip_target_at(moved_p).unwrap();
    tips.aim(t_moved, Some(moved_p), 6.0);
    tips.advance(7.1, |id| page.tooltip_for_identity(id).ok().flatten().map(|x| x.1));
    assert!(tips.is_shown());

    page.step(&[Event::Set(SlotId(2), Input::Bool(true))], &[], surface, &mut Room)
        .unwrap();
    assert_eq!(tips.current(|id| page.tooltip_for_identity(id).ok().flatten()), None);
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
