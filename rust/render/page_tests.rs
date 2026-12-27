use super::*;
use loom_render::{
    bindings::{PageResources, Prepared},
    runtime::{AccessHost, Page, PageSurface, Scroll, Size},
    text::{FirstLineIndent, LineGrid, TextAnswer, TextHost, TextItem},
};
use std::collections::HashMap;

#[derive(Default)]
struct NativeHost {
    blocks: HashMap<u32, resources::ShapedText>,
    measures: usize,
}

fn grid() -> LineGrid {
    LineGrid::field_line(20., 15.)
}

fn indent(width: f64) -> FirstLineIndent {
    FirstLineIndent::new(0., width, false)
}

impl TextHost for NativeHost {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        let face = resources::Face {
            family: ".SystemUIFont",
            size: 15.,
            weight: 400.,
            flags: 0,
            color: 0xffffffff,
        };
        let bytes = TableRange {
            start: 0,
            count: item.text.len() as u32,
        };
        let span = resources::Span {
            bytes,
            face,
            gap: 0.,
            kern: 0.,
            attachment: None,
        };
        let block = resources::ShapedText::prepare(
            item.text,
            face,
            &[span],
            &[resources::Row { bytes, cut: None }],
        )
        .unwrap();
        let answer = block
            .layout(&mut Vec::new(), width, grid(), indent(width), false)
            .unwrap()
            .answer(true);
        self.blocks.insert(item.instance, block);
        self.measures += 1;
        answer
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}
impl AccessHost for NativeHost {}

#[test]
fn measured_page_text_reaches_the_window_and_its_retained_scene() {
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(320., 160., 1.).unwrap();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 320.,
            height: 160.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(
        include_bytes!("../../Tests/Fixtures/format/format.v9.loomb"),
        Trust::App,
        &[],
        &[],
        surface,
        &mut host,
    )
    .unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut resources = PageResources::default();
    let mut painted = Vec::new();
    let mut widths = Vec::new();
    resources
        .text
        .prepare(&snapshot, |request, output| {
            let block = host.blocks.get(&request.instance).ok_or(Error::Resource)?;
            let measured = block.layout(
                &mut widths,
                request.inner.width,
                grid(),
                indent(request.inner.width),
                false,
            )?;
            measured.paint(&request, output)?;
            painted.push(request.text);
            Ok(())
        })
        .unwrap();
    assert_eq!(painted, ["$3", "B, A", "many", "show", "Clear"]);
    let scene = resources.scene(&snapshot, Prepared::default());
    let shot = capture
        .render(scene.revision(), scene.frame())
        .unwrap()
        .unwrap();
    assert!(
        shot.pixels()
            .filter(|p| p[0] > 128 && p[1] > 128 && p[2] > 128)
            .count()
            > 30
    );
    let measures = host.measures;
    let idle = page.step(&[], &[], surface, &mut host).unwrap();
    assert_eq!(host.measures, measures);
    assert!(
        !resources
            .text
            .prepare(&idle, |_, _| panic!("idle shaping"))
            .unwrap()
    );
    let next = resources.scene(&idle, Prepared::default());
    assert!(
        capture
            .render(next.revision(), next.frame())
            .unwrap()
            .is_none()
    );
    assert!(capture.expose().unwrap() == shot);
}

#[test]
fn what_moves_inside_a_leaving_row_keeps_moving() {
    assert_eq!(leaving(0, false), [[[20, 0, 30, 10], [0, 30, 40, 50]], [[40, 0, 50, 10], [0, 30, 60, 50]]]);
}

#[test]
fn a_leaving_row_that_moves_itself_is_moved_once() {
    assert_eq!(leaving(10, false), [[[20, 0, 30, 10], [0, 30, 40, 50]], [[45, 0, 55, 10], [5, 30, 65, 50]]]);
}

#[test]
fn a_leaving_shape_that_moves_and_grows_is_moved_once() {
    let none = [100, 60, 0, 0];
    assert_eq!(leaving(20, true), [[none, [0, 0, 20, 20]], [none, [10, 0, 50, 20]]]);
}

fn leaving(shift: i64, alone: bool) -> [[[usize; 4]; 2]; 2] {
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 60., 1.).unwrap();
    let mut resources = PageResources::default();
    let mut boxes = Vec::new();
    leaving_row(shift, alone, |snapshot| {
        resources.text.prepare(snapshot, |_, _| Ok(())).unwrap();
        let scene = resources.scene(snapshot, Prepared::default());
        let Some(shot) = capture.render(scene.revision(), scene.frame()).unwrap() else { return };
        let pixels: Vec<_> = shot.pixels().map(|p| [p[0], p[1], p[2]].map(i32::from)).collect();
        let area = |ink: usize| {
            let found = pixels.iter().enumerate().filter(|(_, p)| p[ink] > p[2 - ink] + 50).map(|(at, _)| [at % 100, at / 100]);
            found.fold([100, 60, 0, 0], |[x, y, r, b], [px, py]| [x.min(px), y.min(py), r.max(px + 1), b.max(py + 1)])
        };
        boxes.push([area(2), area(0)]);
    });
    [boxes[0], boxes[boxes.len() - 1]]
}

pub(in super::super) fn leaving_row(shift: i64, alone: bool, mut show: impl FnMut(&loom_render::runtime::Snapshot<'_, '_>)) {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};
    let hex = include_str!("tests/fixtures/leaving-row.txt").trim_end();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect();
    let mut host = NativeHost::default();
    let mut surface = PageSurface { viewport: Size { width: 100., height: 60. }, ..Default::default() };
    let state = [(SlotId(2), StateInput::Int(shift)), (SlotId(3), StateInput::Bool(alone))];
    let mut page = Page::open_bytes(&bytes, Trust::App, &state, &[], surface, &mut host).unwrap();
    for (now, event) in [(0., None), (1., Some((0, true))), (1., Some((1, false))), (1.5, None)] {
        surface.now = now;
        let events: Vec<_> = event.map(|(slot, value)| PageEvent::Set(SlotId(slot), StateInput::Bool(value))).into_iter().collect();
        show(&page.step(&events, &[], surface, &mut host).unwrap());
    }
}

#[test]
#[ignore = "reads the chatlist.pane binary from the shared runtime proof"]
fn recorded_chatlist_pane_positions_and_clips_the_hosted_rows() {
    use loom_render::{
        bindings::PageScene,
        page_paint::PagePaint,
        runtime::{PageEvent, SlotId, StateInput},
    };
    let _guard = media::tests::exclusive();
    let bytes = std::fs::read(std::env::var_os("LOOM_CHATLIST_PANE").unwrap()).unwrap();
    let mut host = NativeHost::default();
    let view = Size {
        width: 350.,
        height: 660.,
    };
    let surface = PageSurface {
        viewport: view,
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let doc = snapshot.session.document();
    let slot = |name| {
        SlotId(
            doc.slots
                .iter()
                .position(|s| doc.constants.string(s.name) == Some(name))
                .unwrap() as u32,
        )
    };
    let contacts = slot("contacts");
    let events = [
        PageEvent::Set(slot("width"), StateInput::Int(350)),
        PageEvent::Set(slot("height"), StateInput::Int(660)),
        PageEvent::Set(slot("list"), StateInput::Text("rows")),
        PageEvent::Set(slot("listTop"), StateInput::Int(90)),
        PageEvent::Set(slot("header"), StateInput::Bool(true)),
    ];
    let mut capture = Capture::open(350., 660., 1.).unwrap();
    let frame = Frame {
        x: 0.,
        y: 0.,
        width: 350.,
        height: 660.,
    };
    let mut child = Display::default();
    child.layers.push(DisplayLayer {
        element: 0,
        instance: 0,
        frame,
        clip: frame,
        ops: 0,
        opacity: 1.,
    });
    child.ops.push(Op::Fill {
        frame,
        color: [0., 1., 0., 1.],
        radius: 0.,
        ellipse: false,
    });
    child.ops.push(Op::Fill {
        frame: Frame {
            height: 100.,
            ..frame
        },
        color: [1., 0., 0., 1.],
        radius: 0.,
        ellipse: false,
    });
    let rows = RuntimeFrame {
        display: &child,
        resources: &(),
    };
    let mut views = Vec::new();
    let mut clock = loom_render::bindings::HostedRevisions::default();
    let mut recolored = Display::default();
    recolored.layers.extend_from_slice(&child.layers);
    recolored.ops.push(Op::Fill {
        frame,
        color: [0., 0., 1., 1.],
        radius: 0.,
        ellipse: false,
    });
    for step in [
        &events[..],
        &[PageEvent::Set(contacts, StateInput::Bool(true))][..],
    ] {
        let snapshot = page.step(step, &[], surface, &mut host).unwrap();
        let mut slots = Vec::new();
        PagePaint::new(snapshot.session)
            .hosted_pages(snapshot.display, &mut views, |layer, slot| {
                slots.push((slot.source.to_string(), layer.frame, layer.clip));
                Ok((slot.source == "rows").then_some(rows))
            })
            .unwrap();
        assert!(slots.iter().any(|(name, ..)| name == "header"), "{slots:?}");
        let (_, position, clip) = slots.iter().find(|(name, ..)| name == "rows").unwrap();
        assert_eq!(views.len(), 1);
        let stamp = Revision {
            session: 7,
            display: 1,
            resources: 0,
        };
        let id = views[0].instance;
        let scene = PageScene::new(
            &snapshot,
            Prepared {
                hosted: &views,
                ..Default::default()
            },
        )
        .track_children(&mut clock, &[(id, stamp)])
        .unwrap();
        let shot = capture
            .render(scene.revision(), scene.frame())
            .unwrap()
            .unwrap();
        let x = 175;
        let expected = |y: f64| {
            if y < position.y
                || y < clip.y
                || y >= clip.y + clip.height
                || y >= position.y + position.height
            {
                [0, 0, 0, 255]
            } else if y < position.y + 100. {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            }
        };
        for y in 0..660 {
            assert_eq!(
                shot.get_pixel(x, y).0,
                expected(y as f64 + 0.5),
                "row {y}, {slots:?}"
            );
        }
        assert!(shot.pixels().any(|p| p.0 == [0, 255, 0, 255]));
        assert!(
            capture
                .render(scene.revision(), scene.frame())
                .unwrap()
                .is_none()
        );
        assert!(capture.expose().unwrap() == shot);
        views[0].page = RuntimeFrame {
            display: &recolored,
            resources: &(),
        };
        let updated = PageScene::new(
            &snapshot,
            Prepared {
                hosted: &views,
                ..Default::default()
            },
        )
        .track_children(
            &mut clock,
            &[(
                id,
                Revision {
                    display: 2,
                    ..stamp
                },
            )],
        )
        .unwrap();
        let next = capture
            .render(updated.revision(), updated.frame())
            .unwrap()
            .unwrap();
        assert_ne!(next.get_pixel(175, 300), shot.get_pixel(175, 300));
        assert_eq!(next.get_pixel(175, 300).0, [0, 0, 255, 255]);
        assert!(
            capture
                .render(updated.revision(), updated.frame())
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn released_page_handle_refuses_before_preparing_window_resources() {
    assert!(matches!(
        with_page_scene(
            0,
            &mut Default::default(),
            |_| panic!("missing handle was prepared"),
            |_| Ok(())
        ),
        Err(Error::Resource)
    ));
}

#[test]
fn entering_child_keeps_fading_in_as_its_parent_leaves() {
    use loom_render::runtime::PageEvent;

    let hex = concat!(
        "4c4f4f4d040008000573686f776e0723666630303030072366666666666611666164652f302e327c",
        "666164652f302e321c6e6f6e657c736872696e6b40302e30312f302e322f656173654f7574047368",
        "6f770468696465000101010003010100010002010001020100000101000002071100030a0003500b",
        "00035012000502001100030a0003280b00032812000503000200030a0003280b0003283300050401",
        "010200030a0003500b0003503300050502000213000001030f000126010001040200000105060206",
        "0000070001000700",
    );
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 96.,
            height: 96.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface {
        width: 96.,
        height: 96.,
        scale: 1.,
        effects: true,
    };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        presenter
            .scene
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Quad(_, _, Fill::Solid(color), ..) if color.l == 1. => {
                    Some((color.a * 255.).round() as u8)
                }
                _ => None,
            })
    };
    assert_eq!(draw(page.snapshot().unwrap()), None);
    let show = PageEvent::Handler("show", &[]);
    assert_eq!(draw(page.step(&[show], &[], surface, &mut host).unwrap()), None);
    let hide = PageEvent::Handler("hide", &[]);
    assert_eq!(draw(page.step(&[hide], &[], surface, &mut host).unwrap()), None);
    let tick = PageSurface {
        now: 1. / 60.,
        ..surface
    };
    assert_eq!(draw(page.step(&[], &[], tick, &mut host).unwrap()), Some(3));
}

#[test]
fn a_child_keeps_scaling_as_its_parent_leaves() {
    use loom_render::runtime::PageEvent;

    let centered = concat!(
        "4c4f4f4d06000d000573686f776e0723666630303030072366666666666605637572766508647572",
        "6174696f6e057363616c650573696e63650574696d6573066c696e6561720b6e6f6e657c66616465",
        "2f310473686f77046869646501050405060708000101010003010100010002010001020100000101",
        "000002061100030a0003500b00035012000502001200050a0003280b000328120005034800080005",
        "09030206020302030403000602030003023300050a000200030a0003500b0003503300050a020001",
        "13000001020f00012601000103020000010405020b00000c000100070000",
    );
    let corner = concat!(
        "4c4f4f4d06000e000573686f776e072366663030303007236666666666660a746f704c656164696e",
        "67056375727665086475726174696f6e057363616c650573696e63650574696d6573066c696e6561",
        "720b6e6f6e657c666164652f310473686f7704686964650105050607080900010101000301010001",
        "0002010001020100000101000002061100030a0003500b00035012000502001200060a0003280b00",
        "0328120005035500050448000800050a030206020302030403000602030003023300050b00020003",
        "0a0003500b0003503300050b02000113000001020f00012601000103020000010405020c00000d00",
        "0100070000",
    );
    for (hex, offset) in [(centered, -2.5), (corner, 0.)] {
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let _guard = media::tests::exclusive();
        let mut host = NativeHost::default();
        let surface = PageSurface {
            viewport: Size {
                width: 96.,
                height: 96.,
            },
            ..Default::default()
        };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let screen = Surface {
            width: 96.,
            height: 96.,
            scale: 1.,
            effects: true,
        };
        let resources = PageResources::default();
        let mut presenter = Presenter::default();
        let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
            let scene = resources.scene(&snapshot, Prepared::default());
            presenter
                .update(screen, scene.revision(), scene.frame())
                .unwrap();
            presenter
                .scene
                .as_ref()
                .unwrap()
                .items()
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::Quad(bounds, _, Fill::Solid(color), ..) if color.l == 1. => {
                        Some((f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width)))
                    }
                    _ => None,
                })
        };
        assert_eq!(draw(page.snapshot().unwrap()), None);
        let show = PageEvent::Handler("show", &[]);
        let (x, y, width) = draw(page.step(&[show], &[], surface, &mut host).unwrap()).unwrap();
        assert_eq!(width, 20.);
        let hide = PageEvent::Handler("hide", &[]);
        assert_eq!(draw(page.step(&[hide], &[], surface, &mut host).unwrap()), Some((x, y, width)));
        let tick = PageSurface {
            now: 0.25,
            ..surface
        };
        assert_eq!(draw(page.step(&[], &[], tick, &mut host).unwrap()), Some((x + offset, y + offset, 25.)));
    }
}

const BOX: &str = concat!(
    "4c4f4f4d040007000473686f77072330303030303007236666666666661c736f667447726f774030",
    "2e30312f302e347c736f6674536872696e6b0a746f704c656164696e670468696465000101010003",
    "01010001000201000102010000010100000205110003110005020a0003c0010b0003c00100110004",
    "110005030a0003500b000328330005040013000001010f00012601000102020003020005050a0003",
    "c0010b0003c0010200030402010000060001000700",
);

fn boxes_drawn(hex: &str, steps: &[(f64, Option<&str>)]) -> Vec<Vec<(i32, i32)>> {
    let widths = |drawn: Vec<([f32; 4], i32)>| drawn.into_iter().map(|([left, _, right, _], alpha)| ((right - left).round() as i32, alpha)).collect();
    edges_drawn(hex, steps).into_iter().map(widths).collect()
}

fn edges_drawn(hex: &str, steps: &[(f64, Option<&str>)]) -> Vec<Vec<([f32; 4], i32)>> {
    use loom_render::runtime::PageEvent;

    let edges = |b: &gpui::Bounds<gpui::Pixels>| [b.left(), b.top(), b.right(), b.bottom()].map(f32::from);
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 160.,
            height: 96.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface {
        width: 160.,
        height: 96.,
        scale: 1.,
        effects: true,
    };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        presenter
            .scene
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Quad(bounds, _, Fill::Solid(color), ..) if color.l == 1. => Some((
                    edges(bounds),
                    (color.a * 255.).round() as i32,
                )),
                Shape::Path(outline, Fill::Solid(color)) => Some((
                    edges(&outline.bounds),
                    (color.a * 255.).round() as i32,
                )),
                Shape::Turned(turned) => Some((
                    edges(&turned.bounds()),
                    (turned.opacity * 255.).round() as i32,
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut boxes = vec![draw(page.snapshot().unwrap())];
    for &(now, handler) in steps {
        let events: Vec<_> = handler.iter().map(|name| PageEvent::Handler(name, &[])).collect();
        let surface = PageSurface { now, ..surface };
        boxes.push(draw(page.step(&events, &[], surface, &mut host).unwrap()));
    }
    boxes
}

#[test]
fn an_element_removed_before_its_second_frame_still_leaves() {
    let boxes = boxes_drawn(BOX, &[(0., Some("show")), (5., Some("hide")), (5.05, None), (6., None)]);
    let [before, shown, hidden, leaving, gone] = &boxes[..] else { panic!("five frames") };
    assert!(before.is_empty() && shown.is_empty() && gone.is_empty(), "{boxes:?}");
    assert_eq!(hidden[..], [(40, 255)]);
    assert!(matches!(leaving[..], [(width, alpha)] if width < 40 && alpha < 255), "{boxes:?}");
}

#[test]
fn an_element_removed_while_it_enters_leaves_from_where_it_is() {
    let exit = [(0.09, Some("hide")), (0.11, None), (0.14, None), (0.24, None)];
    let swift = [(24, 160), (22, 135), (15, 100), (5, 15)];
    for entered in [&[0.03, 0.06, 0.09][..], &[0.03]] {
        let steps: Vec<_> = entered.iter().map(|&now| (now, None)).collect();
        let boxes = boxes_drawn(BOX, &[&[(0., Some("show"))][..], &steps, &exit].concat());
        for (drawn, (width, alpha)) in boxes[steps.len() + 2..].iter().zip(swift) {
            let [(w, a)] = drawn[..] else { panic!("one box in each frame: {boxes:?}") };
            assert!((w - width).abs() <= 1 && (a - alpha).abs() <= 1, "{boxes:?}");
        }
    }
}

#[test]
fn an_element_with_a_path_shrinks_as_it_leaves() {
    let hex = concat!(
        "4c4f4f4d040008000473686f7707233030303030300d4d30203048343056323048305a0723666666",
        "6666661c736f667447726f7740302e30312f302e347c736f6674536872696e6b0a746f704c656164",
        "696e6704686964650001010100030101000100020100010201000001010000020511000311000502",
        "0a0003c0010b0003c0010011000550000503120005040a0003500b00032833000505001300000101",
        "0f00012601000102020003020005060a0003c0010b0003c0010200030402010000070001000700",
    );
    let boxes = boxes_drawn(hex, &[(0., Some("show")), (5., None), (5., Some("hide")), (5.02, None), (5.05, None)]);
    for (drawn, (width, alpha)) in boxes[2..].iter().zip([(40, 255), (40, 255), (36, 214), (24, 159)]) {
        let [(w, a)] = drawn[..] else { panic!("one path in each frame: {boxes:?}") };
        assert!((w - width).abs() <= 2 && (a - alpha).abs() <= 1, "{boxes:?}");
    }
}

#[test]
fn a_glass_that_clips_itself_is_not_merged_with_its_group() {
    use loom_render::runtime::PageEvent;

    let hex = concat!(
        "4c4f4f4d0600070005617061727405676c617373086d6174657269616c0672616469757304636c697003637574010203",
        "040001010100020400050200031401000c030304050100020101000001031100030a00033c0b00033c57010000110003",
        "0a00033c0b00033c5700080005020314000100020100030cc7000318020001020106000000070000",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface { viewport: Size { width: 96., height: 96. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface { width: 96., height: 96., scale: 1., effects: true };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut lenses = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let items = presenter.scene.as_ref().unwrap().items();
        items.iter().filter(|item| matches!(item.shape, Shape::Glass(_))).count()
    };
    assert_eq!(lenses(page.snapshot().unwrap()), 1);
    let cut = PageEvent::Handler("cut", &[]);
    assert_eq!(lenses(page.step(&[cut], &[], surface, &mut host).unwrap()), 2);
}

#[test]
fn a_picture_plays_from_its_first_look_and_rests_after_its_last_frame() {
    use crate::desktop::media::{loom_image_duration, loom_image_open, loom_image_state, tests::fixture};

    let _guard = media::tests::exclusive();
    let path = safer_ffi::char_p::new(fixture("sample.gif"));
    let image = loom_image_open(path.as_ref());
    media::tests::wait_until(|| loom_image_state(image) == 1);
    let length = loom_image_duration(image);
    let mut players = resources::MediaPlayers::default();
    let mut look = |name: &str, now: f64, active: bool| {
        players.begin(now, active, [7].into_iter());
        let time = players.time(7, name, image);
        (time, players.moves(), players.waits(active))
    };
    let (first, moves, waits) = look("gif:a:once", 40., true);
    assert!(first < length / 2. && moves && !waits);
    let (last, moves, waits) = look("gif:a:once", 40. + 2. * length, true);
    assert!(last > first && last < length && !moves && waits);
    assert_eq!(look("gif:b", 90., true).0, first);
    assert!(!look("gif:b", 99., false).1);
    assert_eq!(look("gif:a:last", 99., true), (last, false, true));
    assert!(!players.waits(false));
}

#[test]
fn an_element_shrinks_to_its_anchor_as_it_leaves() {
    let hex = concat!(
        "4c4f4f4d06000c000473686f77072330303030303007236666666666660178017905637572766508",
        "6475726174696f6e07656173654f75741c736f667447726f7740302e30312f302e347c736f667453",
        "6872696e6b0a746f704c656164696e67046869646502020405020607000101020002010100010001",
        "010100000105110003110005020a0003c0020b0003c00100110008110005030a0003c8010b000338",
        "690003506700032855000800049a9999999999c93f03022b0008010508049a9999999999c93f3300",
        "05090013000001010f000126010001020200030200050a0a0003c0020b0003c00102000304010b00",
        "0000070000",
    );
    let boxes = edges_drawn(hex, &[(0., Some("hide")), (0.05, None), (0.1, None), (0.13, None)]);
    let swift = [([40., 20., 140., 48.], 255), ([48., 31.5, 107.5, 48.], 159), ([54.5, 40.5, 82., 48.], 80), ([56.5, 43., 75., 48.], 43)];
    for (drawn, (place, alpha)) in boxes[1..].iter().zip(swift) {
        let [(edges, a)] = drawn[..] else { panic!("one box in each frame: {boxes:?}") };
        assert!(edges.iter().zip(place).all(|(edge, at)| (edge - at).abs() <= 1.) && (a - alpha).abs() <= 1, "{boxes:?}");
    }
}

#[test]
fn exiting_shadow_fades_before_alpha_is_packed() {
    use loom_render::runtime::PageEvent;

    let hex = concat!(
        "4c4f4f4d06000a000573686f776e072366663030666605636f6c6f72076f70616369747906726164",
        "69757301780179072330303030303004686964650105030405060700010102000201010001000101",
        "0106c8010100000104110004110005020a0003280b0003284c000800050804000000000000d03f03",
        "04033c03020013000001000f000126010001010200000102030109000000070000",
    );
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface {
        viewport: Size {
            width: 96.,
            height: 96.,
        },
        ..Default::default()
    };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let screen = Surface {
        width: 96.,
        height: 96.,
        scale: 1.,
        effects: false,
    };
    let resources = PageResources::default();
    let mut presenter = Presenter::default();
    let mut draw = |snapshot: loom_render::runtime::Snapshot<'_, '_>| {
        let scene = resources.scene(&snapshot, Prepared::default());
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        presenter
            .scene
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .find_map(|item| match &item.shape {
                Shape::Shadow(_, _, shadow) => Some((shadow.color.a * 255.).round() as u8),
                _ => None,
            })
    };
    assert_eq!(draw(page.snapshot().unwrap()), Some(64));
    let hide = PageEvent::Handler("hide", &[]);
    assert_eq!(
        draw(page.step(&[hide], &[], surface, &mut host).unwrap()),
        Some(64)
    );
    let tick = PageSurface {
        now: 1. / 60.,
        ..surface
    };
    assert_eq!(
        draw(page.step(&[], &[], tick, &mut host).unwrap()),
        Some(58)
    );
}

#[test]
fn a_mask_larger_than_its_group_shows_nothing_beyond_the_group() {
    let hex = concat!(
        "4c4f4f4d040004000723666630303030072330303030303007636f6e74656e74000000000006110004110005010a0003",
        "280b0003282c000318000200000100110003110005020a0003780b0003780002000161000201020200014f0005030201",
        "030200020a0003c0010b0003c00101040500000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut host = NativeHost::default();
    let surface = PageSurface { viewport: Size { width: 96., height: 96. }, ..Default::default() };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let resources = PageResources::default();
    let snapshot = page.snapshot().unwrap();
    let scene = resources.scene(&snapshot, Prepared::default());
    let mut capture = Capture::open(96., 96., 1.).unwrap();
    let shot = capture.render(scene.revision(), scene.frame()).unwrap().unwrap();
    let red: Vec<_> = shot.enumerate_pixels().filter(|(.., pixel)| pixel[0] > 0).map(|(x, y, _)| (x, y)).collect();
    let expected: Vec<_> = (38..58).flat_map(|y| (50..59).map(move |x| (x, y))).collect();
    assert_eq!(red, expected);
}

#[test]
fn symbols_keep_their_picture_while_a_page_scrolls() {
    let _guard = media::tests::exclusive();
    let hex = include_str!("../runtime/tests/fixtures/kept-symbols.txt").trim();
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 100. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
    let (mut native, mut presenter) = (NativePage::default(), Presenter::default());
    let mut show = |surface: PageSurface, distance: f64| {
        let instance = {
            let s = page.snapshot().unwrap();
            let scrolls = |&i: &usize| s.layout.element(i).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_render::Kind::Scroll);
            (0..s.session.instances().len()).find(scrolls).unwrap() as u32
        };
        let snapshot = page.step(&[], &[Scroll { instance, distance }], surface, &mut host).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        let screen = Surface { width: 100., height: 100., scale: surface.grid.backing as f32, effects: false };
        presenter.update(screen, scene.revision(), scene.frame()).unwrap();
        let shown: std::collections::HashSet<_> = presenter.scene.as_ref().unwrap().items().iter().filter_map(|item| match &item.shape {
            Shape::Image(draw) => Some(draw.data.id),
            _ => None,
        }).collect();
        shown
    };
    let first = show(surface, 0.);
    assert_eq!(first.len(), 2);
    for _ in 0..4 {
        assert_eq!(show(surface, 5.), first);
    }
    surface.dark = true;
    let dark = show(surface, 1.);
    assert_eq!((dark.len(), dark.is_disjoint(&first)), (2, true));
    surface.grid.backing = 2.;
    let sharp = show(surface, 1.);
    assert_eq!((sharp.len(), sharp.is_disjoint(&dark)), (2, true));
    let away = show(surface, 200.);
    assert!(away.len() == 1 && away.is_subset(&sharp));
    let back = show(surface, -200.);
    assert_eq!((back.len(), back.intersection(&sharp).count()), (2, 1));
}

const HALVES: [[u8; 4]; 2] = [[255; 4], [0, 0, 0, 255]];

fn host_pictures<T>(
    hex: &str,
    picture: [f64; 2],
    width: f64,
    look: impl Fn(&media::Draw) -> T,
) -> [Vec<T>; 2] {
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;
    use std::cell::Cell;

    thread_local! { static PICTURE: Cell<(u32, [f64; 2])> = const { Cell::new((0, [0.; 2])) }; }
    extern "C" fn supply(
        _: char_p::Raw,
        _: char_p::Raw,
        _: f64,
        _: f64,
        _: f64,
        _: u32,
    ) -> HostPicture {
        let (id, [width, height]) = PICTURE.get();
        HostPicture {
            id,
            width,
            height,
            ..Default::default()
        }
    }

    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let _guard = media::tests::exclusive();
    let decoded = resources::DecodedPicture::rgba(2, 1, HALVES.as_flattened()).unwrap();
    PICTURE.set((decoded.handle().unwrap(), picture));
    loom_host_page_image_source(Some(supply));
    let pictures = [1., 2.].map(|scale| {
        let mut measure = DesktopMeasurer::new(scale);
        let viewport = Size { width, height: 24. };
        let mut surface = PageSurface {
            viewport,
            ..Default::default()
        };
        surface.grid.backing = scale;
        let page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let scene = native.proof_scene(&page.snapshot().unwrap()).unwrap();
        let screen = Surface {
            width: viewport.width as f32,
            height: viewport.height as f32,
            scale: scale as f32,
            effects: false,
        };
        let mut presenter = Presenter::default();
        presenter
            .update(screen, scene.revision(), scene.frame())
            .unwrap();
        let items = presenter.scene.as_ref().unwrap().items();
        items
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Image(draw) => Some(look(draw)),
                _ => None,
            })
            .collect()
    });
    loom_host_page_image_source(None);
    pictures
}

fn picture_place(draw: &media::Draw) -> [f32; 4] {
    let (origin, size) = (draw.image.origin, draw.image.size);
    [origin.x, origin.y, size.width, size.height].map(f32::from)
}

#[test]
fn a_symbol_size_places_the_picture_a_host_supplies() {
    let hex = concat!(
        "4c4f4f4d0900070009686f73742e69636f6e0473697a650663656e7465720466696c6c09486f7374",
        "5f49636f6e03746f700101020000000000070400041d0005010e04080003240a0003300b00033000",
        "0400041d0005010e04080003500a0003300b000330000400051d0005010e040800049a9999999999",
        "2e407e0005030a0003300b000330000400051d0005010e04080003247e0005040a0003300b000330",
        "000400041d0005050e04080003240a0003300b000330000400031d0005010a0003300b0003300001",
        "0002010003000200050606000102030405060000070000",
    );
    let [once, twice] = host_pictures(hex, [24., 12.], 144., picture_place);
    let row = |centered: [f32; 4]| {
        [
            [3., 7.5, 18., 9.],
            [24., 6., 24., 12.],
            centered,
            [60., 0., 48., 24.],
            [96., 6., 24., 12.],
            [120., 6., 24., 12.],
        ]
    };
    assert_eq!(once, row([52., 8., 16., 8.]));
    assert_eq!(twice, row([52.25, 8.125, 15.5, 7.75]));
}

#[test]
fn a_blurred_symbol_softens_its_own_picture_at_its_own_place() {
    use crate::desktop::blur;

    let hex = concat!(
        "4c4f4f4d0900040009686f73742e69636f6e0473697a6503746f700101020000000000030400051d",
        "0005010e040800032c0a00031e0b00031e4d0004666666666666e63f000400051d0005010e040800",
        "03240a0003300b0003304d0004666666666666e63f00010002010003000200050302000102000007",
        "0000",
    );
    let soft = |[x, y, side]: [f32; 3]| {
        let reach = blur::REACH * 0.7;
        let whole = side + 2. * reach;
        let shape = blur::Shape::new([side; 2], [0., 0., side, side], 0.7).unwrap();
        let own = blur::blur(&HALVES, (2, 1), true, shape).unwrap();
        ([x - reach, y - reach, whole, whole], own.pixels)
    };
    let expected = [[0., 0., 15.], [18., 3., 18.]].map(soft);
    for pictures in host_pictures(hex, [24., 24.], 39., |draw| {
        (picture_place(draw), draw.data.as_bytes(0).unwrap().to_vec())
    }) {
        assert!(pictures == expected);
    }
}

#[test]
fn a_roll_turns_the_digits_in_and_ends_as_the_plain_text() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d04000c0006616d6f756e740524312e32350770656e64696e67026174066c696e656172086475726174696f6e0574",
        "75726e730563757276650a6d6f6e6f73706163656407236666303030300a746f704c656164696e6700030105020301040300",
        "000201010006010101020003040003040005050c050304060708000203000600010019000328ac0005091200050a1b000302",
        "ad0101000200030200050b0a0003c8010b00035001000100000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 40., 2.).unwrap();
    let mut measure = DesktopMeasurer::new(2.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 40. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let mut native = NativePage::default();
    let mut shown = |amount: &str, pending, at, now| {
        surface.now = now;
        let state = [StateInput::Text(amount), StateInput::Bool(pending), StateInput::Double(at)];
        let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
        let snapshot = page.step(&events, &[], surface, &mut measure).unwrap();
        let moves_on = snapshot.moves_on;
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        (capture.expose().unwrap(), moves_on)
    };
    let (zeros, _) = shown("$0.00", false, 0., 1.);
    let (plain, _) = shown("$1.25", false, 0., 2.);
    let (other, _) = shown("$1.26", false, 0., 3.);
    assert!(shown("$1.25", true, 0., 4.) == (zeros.clone(), false));
    assert!(shown("$1.25", false, 5., 5.) == (zeros.clone(), true));
    let (rolling, moves_on) = shown("$1.25", false, 5., 6.);
    assert!(moves_on && rolling != plain && rolling != zeros);
    assert!((0..80).all(|y| (0..24).all(|x| rolling.get_pixel(x, y) == plain.get_pixel(x, y))));
    assert!(shown("$1.25", false, 5., 7.) == (plain.clone(), false));
    assert!(shown("$1.25", false, 8., 9.).0 == rolling);
    assert!(shown("$1.26", false, 8., 9.1).0 == other);
    assert!(shown("$1.26", false, 8., 9.2).0 == other);
    assert!(shown("$1.25", false, 11., 12.).0 == rolling);
    let mut hosted = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    hosted.set_native_loops();
    let start = [PageEvent::Set(SlotId(2), StateInput::Double(surface.now))];
    assert!(!hosted.step(&start, &[], surface, &mut measure).unwrap().moves_on);
}

#[test]
fn a_glyph_range_draws_only_its_part_of_the_text() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let pages = [
        concat!(
            "4c4f4f4d090006000466726f6d02746f0631322020333407236666303030300a746f704c656164696e670000020103000203",
            "c601000103010001010b02000203000400000503190003281200050410050000020003020005050a0003c8010b0003500100",
            "010000070000",
        ),
        concat!(
            "4c4f4f4d090007000466726f6d02746f06313220203334072366663030303009746578744d6f7270680a746f704c65616469",
            "6e670000020103000203c601000103010001010b020002030005000005031900032812000504950005051005000002000302",
            "0005060a0003c8010b0003500100010000070000",
        ),
        concat!(
            "4c4f4f4d090006000466726f6d02746f0631322020333407236666303030300a746f704c656164696e670000020103000203",
            "c601000103010001010b02000203000500000503190003281200050483000210050000020003020005050a0003c8010b0003",
            "500100010000070000",
        ),
    ];
    let _guard = media::tests::exclusive();
    for hex in pages {
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut capture = Capture::open(100., 40., 1.).unwrap();
        let mut measure = DesktopMeasurer::new(1.);
        let mut surface = PageSurface { viewport: Size { width: 100., height: 40. }, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut native = NativePage::default();
        let mut shown = |from, to| {
            surface.now += 1.;
            let bounds = [(0, from), (1, to)].map(|(slot, unit)| PageEvent::Set(SlotId(slot), StateInput::Int(unit)));
            let snapshot = page.step(&bounds, &[], surface, &mut measure).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            capture.expose().unwrap()
        };
        let [whole, left, right, none, back] = [(0, 99), (0, 3), (3, 6), (3, 3), (-9, 99)].map(|(from, to)| shown(from, to));
        let inked = |image: &image::RgbaImage| image.pixels().any(|p| p.0[0] != 0);
        assert!(inked(&left) && inked(&right) && !inked(&none));
        assert!(whole.pixels().zip(left.pixels()).zip(right.pixels()).all(|((whole, left), right)| {
            whole == left && right.0[0] == 0 || whole == right && left.0[0] == 0
        }));
        assert!(whole == back);
    }
}

#[test]
fn a_view_leaves_inside_a_see_through_or_blurred_container() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040008000573686f776e08737472656e67746804736f6674072330306666303007236666303030300e7c666164652f31",
        "2f6c696e6561720a746f704c656164696e67000301020204000000000000e03f0303000003010100010101010102000611000311",
        "0005040a0003500b00035000110004110005050a0003280b000328330005060013000001010f0001260100010202000302000507",
        "1601014d01020200030200010200050701040500000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let leave = |before: [f64; 2], last: [f64; 2], after: [f64; 2]| {
        let mut capture = Capture::open(40., 40., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut shown = |is_shown, [strength, soft]: [f64; 2], now| {
            surface.now = now;
            let state = [StateInput::Bool(is_shown), StateInput::Double(strength), StateInput::Double(soft)];
            let events: Vec<_> = state.into_iter().enumerate().map(|(slot, value)| PageEvent::Set(SlotId(slot as u32), value)).collect();
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            [picture.get_pixel(8, 8).0, picture.get_pixel(32, 32).0].map(|[r, g, b, _]| [r, g, b])
        };
        shown(true, before, 1.);
        shown(true, last, 2.);
        shown(false, after, 3.);
        [shown(false, after, 3.5), shown(false, after, 4.5)]
    };
    let near = |shown: [[[u8; 3]; 2]; 2], expected: [[[u8; 3]; 2]; 2]| {
        let colors = shown.as_flattened().as_flattened().iter().zip(expected.as_flattened().as_flattened());
        assert!(colors.into_iter().all(|(a, b)| a.abs_diff(*b) <= 1), "{shown:?} {expected:?}");
    };
    let (half, whole) = ([0, 128, 0], [0, 255, 0]);
    near(leave([0.5, 0.], [0.5, 0.], [0.5, 0.]), [[[64, 64, 0], half], [half, half]]);
    near(leave([0.5, 0.], [0.5, 0.], [1., 0.]), [[[128, 128, 0], whole], [whole, whole]]);
    near(leave([1., 0.], [1., 0.], [0.5, 0.]), [[[64, 64, 0], half], [half, half]]);
    near(leave([1., 1.], [1., 1.], [1., 1.]), [[[128, 128, 0], whole], [whole, whole]]);
    near(leave([1., 1.], [1., 1.], [1., 0.]), [[[128, 128, 0], whole], [whole, whole]]);
    for before in [[0.5, 0.], [1., 1.]] {
        near(leave(before, [1., 0.], [1., 0.]), [[[128, 128, 0], whole], [whole, whole]]);
    }
}

#[test]
fn a_view_that_shrinks_beside_a_rounded_corner_is_cut_where_it_is() {
    use loom_render::runtime::{PageEvent, SlotId, StateInput};

    let hex = concat!(
        "4c4f4f4d040007000573686f776e0261740723666630303030147c736872696e6b40302e322f312f6c696e6561720a746f704c65",
        "6164696e670723303066663030000201020204000000000000154000020101010101000004110006110005030a0003300b000330",
        "2c01002d0100330005040013000001000f00012601010101020006020005050a0003500b00035011000506130003202a00020102",
        "0300000700",
    );
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let half_gone = |at| {
        let mut capture = Capture::open(40., 40., 1.).unwrap();
        let mut surface = PageSurface { viewport: Size { width: 40., height: 40. }, ..Default::default() };
        let mut host = NativeHost::default();
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut row = |is_shown, now| {
            surface.now = now;
            let events = [PageEvent::Set(SlotId(0), StateInput::Bool(is_shown)), PageEvent::Set(SlotId(1), StateInput::Double(at))];
            let snapshot = page.step(&events, &[], surface, &mut host).unwrap();
            let scene = native.proof_scene(&snapshot).unwrap();
            capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
            let picture = capture.expose().unwrap();
            (0..40).map(|x| picture.get_pixel(x, 14).0[0]).collect::<Vec<_>>()
        };
        row(true, 1.);
        row(false, 2.);
        row(false, 2.5)
    };
    let covered = |span: std::ops::Range<usize>| (0..40).map(|x| if span.contains(&x) { 128 } else { 0 }).collect::<Vec<_>>();
    assert_eq!(half_gone(5.25), covered(10..24));
    assert_eq!(half_gone(-4.), covered(1..15));
}

fn clicked_link(page: &mut Page<'_>, surface: PageSurface, measure: &mut DesktopMeasurer, x: f64, y: f64) -> Option<String> {
    use loom_render::runtime::{PageInput, Point, Tap, TimedInput};
    let point = Point { x, y };
    let release = PageInput::Release { point, window_local: None, cancelled: false };
    let inputs = [PageInput::Press { point }, release].map(|event| TimedInput { time: surface.now, event });
    let tap = |_, _, _| Tap { local: point, window: point, modifiers: 0 };
    page.step_inputs(&[], &inputs, surface, measure, tap).unwrap();
    page.take_unhandled_link()
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "Swift's answers are in IBM Plex Sans, which only Linux takes from Loom")]
fn links_are_where_swift_finds_them() {
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let mut answers = 0;
    for part in include_str!("tests/link_areas.txt").split("page ").skip(1) {
        let mut lines = part.lines();
        let [name, direction, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut measure = DesktopMeasurer::new(1.);
        let viewport = Size { width: 200., height: 120. };
        let surface = PageSurface { viewport, right_to_left: direction == "rtl", ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        for line in lines {
            let mut words = line.split(' ');
            let mut row = || words.next().unwrap().parse::<u32>().unwrap();
            let rows = [row(), row()];
            let areas: Vec<_> = words
                .map(|word| {
                    let (range, target) = word.split_once('=').unwrap();
                    let (from, to) = range.split_once('-').unwrap();
                    (from.parse::<u32>().unwrap()..to.parse().unwrap(), target)
                })
                .collect();
            for (row, area) in rows.iter().flat_map(|row| areas.iter().map(move |(area, _)| (*row, area))) {
                for column in [area.start.wrapping_sub(1), area.start, area.end - 1, area.end] {
                    if column >= 400 {
                        continue;
                    }
                    let expected = areas.iter().find(|(area, _)| area.contains(&column)).map(|(_, target)| *target);
                    let [x, y] = [column, row].map(|half| f64::from(half) / 2. + 0.25);
                    let found = clicked_link(&mut page, surface, &mut measure, x, y);
                    assert_eq!(found.as_deref(), expected, "{name} {x} {y}");
                    answers += 1;
                }
            }
        }
    }
    assert!(answers > 1000, "{answers}");
}

#[test]
fn a_text_longer_than_its_field_moves_with_its_caret_and_marks() {
    use loom_render::{
        page_text::{field::TextEdit, field_display::FieldUpdate},
        runtime::{PageInput, TimedInput},
    };
    let hex = "4c4f4f4d0900070001711c612074657874206c6f6e676572207468616e20697473206669656c64044e616d6507236666303030300723303030303030072366666666666600000101050200000001090007210005032502001d04050412000505110005060a0003c8010b00034000000000070000";
    let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let _guard = media::tests::exclusive();
    let mut capture = Capture::open(100., 32., 1.).unwrap();
    let mut measure = DesktopMeasurer::new(1.);
    let mut surface = PageSurface { viewport: Size { width: 100., height: 32. }, ..Default::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
    let identity = page.snapshot().unwrap().session.instances()[0].identity;
    let mut native = NativePage::default();
    let mut shown = |edit: Option<&TextEdit>| {
        surface.now += 1.;
        let time = surface.now;
        let focus = TimedInput { time, event: PageInput::Focus(edit.map(|_| 0)) };
        let update = edit.map(|edit| TimedInput { time, event: PageInput::Field(FieldUpdate { identity, edit, key_window: true }) });
        let inputs: Vec<_> = [focus].into_iter().chain(update).collect();
        let (snapshot, _) = page.step_inputs(&[], &inputs, surface, &mut measure, |_, _, _| unreachable!()).unwrap();
        let scene = native.proof_scene(&snapshot).unwrap();
        capture.render(scene.revision(), Input::Runtime(scene.frame())).unwrap();
        capture.expose().unwrap()
    };
    let columns = |image: &image::RgbaImage, rows: std::ops::Range<u32>, found: fn([u8; 4]) -> bool| -> Vec<u32> {
        (0..100).filter(|&x| rows.clone().any(|y| found(image[(x, y)].0))).collect()
    };
    let caret = |image: &image::RgbaImage| columns(image, 0..32, |[r, g, b, _]| r > 200 && g < 120 && b < 120);
    let ink = |image: &image::RgbaImage| columns(image, 8..24, |[r, g, b, _]| r < 100 && g < 100 && b < 100);
    let mut edit = TextEdit::new("a text longer than its field", 0, false);
    let mut at = |anchor, to| {
        edit.select(anchor, to);
        shown(Some(&edit))
    };

    let end = at(28, 28);
    let [right, ..] = caret(&end)[..] else { panic!("no caret at the end") };
    assert!((86..90).contains(&right), "{right}");
    assert!(*ink(&end).iter().rfind(|x| **x < right).unwrap() > right - 4);

    let before = at(27, 27);
    let step = right - caret(&before)[0];
    assert!((1..12).contains(&step), "{step}");
    let kept = |image: &image::RgbaImage| ink(image).into_iter().filter(|x| *x < right - 14).collect::<Vec<_>>();
    assert_eq!(kept(&before), kept(&end));

    let start = at(0, 0);
    assert_eq!(caret(&start)[0], 10);

    let all = at(0, 28);
    let chosen = columns(&all, 8..24, |[r, _, b, _]| b > 200 && r < 230);
    assert_eq!((chosen[0], *chosen.last().unwrap()), (10, right - 1));
    assert!(caret(&all).is_empty());

    edit.select(28, 28);
    edit.mark("WW", None);
    let marked = shown(Some(&edit));
    let line = (0..32).find_map(|y| {
        let dark = columns(&marked, y..y + 1, |[r, g, b, _]| r < 100 && g < 100 && b < 100);
        (dark.len() > 20 && dark.windows(2).all(|pair| pair[1] == pair[0] + 1)).then_some(dark)
    });
    let line = line.expect("no line under the marked text");
    assert!((right - 1..=right).contains(line.last().unwrap()), "{line:?} {right}");

    assert_eq!(ink(&shown(None))[..3], ink(&start)[..].iter().copied().filter(|x| *x > 10).take(3).collect::<Vec<_>>()[..]);
}

#[test]
fn the_links_of_a_text_are_told_where_swift_finds_them() {
    use loom_render::Frame;
    let _guard = media::tests::exclusive();
    crate::desktop::text::tests::install_bundled();
    let joined = |all: &mut Vec<(String, [f64; 4])>, target: &str, [left, top, right, bottom]: [f64; 4]| {
        match all.iter_mut().find(|(name, _)| name == target) {
            Some((_, edges)) => {
                *edges = [edges[0].min(left), edges[1].min(top), edges[2].max(right), edges[3].max(bottom)];
            }
            None => all.push((target.to_owned(), [left, top, right, bottom])),
        }
    };
    let mut compared = 0;
    for part in include_str!("tests/link_areas.txt").split("page ").skip(1) {
        let mut lines = part.lines();
        let [name, direction, hex] = lines.next().unwrap().split(' ').collect::<Vec<_>>()[..] else { panic!("{part}") };
        let bytes: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let mut measure = DesktopMeasurer::new(1.);
        let viewport = Size { width: 200., height: 120. };
        let surface = PageSurface { viewport, right_to_left: direction == "rtl", accessibility: true, ..Default::default() };
        let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let mut areas = Vec::new();
        for line in lines {
            let words: Vec<_> = line.split(' ').collect();
            let [top, bottom] = [words[0], words[1]].map(|row| row.parse::<f64>().unwrap());
            for word in &words[2..] {
                let (range, target) = word.split_once('=').unwrap();
                let (left, right) = range.split_once('-').unwrap();
                let [left, right] = [left, right].map(|half| half.parse::<f64>().unwrap());
                joined(&mut areas, target, [left / 2., top / 2., right / 2., (bottom + 1.) / 2.]);
            }
        }
        let view = page.snapshot().unwrap();
        let place = |instance| view.display.layers.iter().find(|layer| layer.instance == instance).unwrap().frame;
        let links = |node| loom_render::text::text_links(view.session, view.layout, node).unwrap();
        let rows: Vec<_> = view.access.iter().map(|node| (place(node.instance), links(node))).collect();
        let mut told = Vec::new();
        for (row, (at, links)) in rows.iter().enumerate() {
            let frames = page.link_frames(row as u32, &mut measure).unwrap();
            assert_eq!(frames.len(), links.len());
            for (link, frame) in links.iter().zip(frames) {
                let Some(Frame { x, y, width, height }) = frame else { continue };
                joined(&mut told, &link.target, [at.x + x, at.y + y, at.x + x + width, at.y + y + height]);
            }
        }
        if ["trailing", "turned"].contains(&name) {
            continue;
        }
        let sized = ["sizes", "over-links", "cut-big-base-tail", "cut-big-base-middle"].contains(&name);
        told.retain(|(target, _)| name != "spoiler" || target == "a");
        areas.retain(|(target, _)| name != "spoiler" || target == "a");
        assert_eq!(told.len(), areas.len(), "{name} {told:?}");
        for (target, [left, top, right, bottom]) in &areas {
            let [x, y, end, under] = told.iter().find(|(name, _)| name == target).unwrap().1;
            assert!((x.max(0.) - left).abs() <= 0.5 && (end - right).abs() <= 0.5, "{name} {target}");
            assert!(sized || (y - top).abs() < 1.5 && (under.min(viewport.height) - bottom).abs() < 1.5, "{name} {target}");
        }
        compared += areas.len();
    }
    assert!(compared > 30, "{compared}");
}
