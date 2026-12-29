#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    display::{self, Step},
    host::Effect,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Trust, Value},
    page::{Page, Scroll, Surface},
    session::{Event, HostRows, Input, OpenError, Session},
    values::Error,
};

fn document() -> Vec<u8> {
    let hex = "4c4f4f4d09000600016e04526f772005726f7773200775706461746564046d6f72650000010103060005010100010200030005020200060003010000030206000300050301000600010200000304040104040300020001020b000328001000032701002801012204032801000d000001010c00000102030105000000070000";
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[derive(Default)]
struct Host {
    calls: usize,
    fault: bool,
    media: f64,
}

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        assert!(!self.fault);
        self.calls += 1;
        TextAnswer {
            size: Size {
                width: (item.text.len() as f64 * 7.).min(max_width),
                height: 16.,
            },
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
    fn page_media(&mut self, _: u32, offered: Size, _: &Session<'_>) -> Option<Size> {
        Some(Size { width: offered.width, height: self.media })
    }
}

fn surface() -> Surface {
    Surface {
        viewport: Size {
            width: 320.,
            height: 150.,
        },
        accessibility: true,
        ..Surface::default()
    }
}

#[test]
fn accessibility_press_prefers_the_app_action_and_falls_back_to_tap() {
    use loom_runtime::{controls::actions::Tap, model::SlotId, page::AccessAction, session::Input};

    let hex = concat!(
        "4c4f4f4d0900070006726573756c740864697361626c6564046275737904426f74680354",
        "61700a5072657373206f6e6c790000030103000201030100060100030201000304010101",
        "010102010003060100030804010000000100000101000004010000050403000500000504",
        "230300df03013a010203050300030002000005052303020003000200000506df03030000",
        "000003000102030000070000",
    );
    let data: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let surface = surface();
    let row = |page: &Page<'_>, label: &str| {
        let view = page.snapshot().unwrap();
        let index = view
            .access
            .iter()
            .position(|node| node.label == label)
            .unwrap();
        (view.revision, u32::try_from(index).unwrap())
    };
    let press = |page: &mut Page<'_>, host: &mut Host, (revision, row)| {
        page.accessibility_action(revision, row, AccessAction::Press, Tap::default(), host)
            .unwrap()
    };
    let result = |page: &Page<'_>| page.snapshot().unwrap().session.state()[0];

    for trust in [Trust::Untrusted, Trust::User] {
        let mut page = Page::open_bytes(&data, trust, &[], &[], surface, &mut host).unwrap();
        let both = row(&page, "Both");
        assert!(press(&mut page, &mut host, both));
        assert_eq!(result(&page), Value::Int(1));
    }

    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
    let stale = row(&page, "Both");
    let tap = row(&page, "Tap");
    assert!(press(&mut page, &mut host, tap));
    assert!(!press(&mut page, &mut host, stale));
    assert_eq!(result(&page), Value::Int(3));

    for flag in [SlotId(1), SlotId(2)] {
        let enabled = Event::Set(flag, Input::Bool(true));
        page.step(&[enabled], &[], surface, &mut host).unwrap();
        let both = row(&page, "Both");
        assert!(!press(&mut page, &mut host, both));
        assert_eq!(result(&page), Value::Int(3));
        let cleared = Event::Set(flag, Input::Bool(false));
        page.step(&[cleared], &[], surface, &mut host).unwrap();
    }

    let both = row(&page, "Both");
    assert!(press(&mut page, &mut host, both));
    assert_eq!(result(&page), Value::Int(2));
    let authored = row(&page, "Press only");
    assert!(press(&mut page, &mut host, authored));
    assert_eq!(result(&page), Value::Int(4));
}

#[test]
fn an_accessibility_adjust_handler_receives_the_direction_before_the_default_step() {
    use loom_runtime::{
        access::Role, controls::actions::Tap, model::SlotId, page::AccessAction, session::Input,
    };

    let hex = concat!(
        "4c4f4f4d09000e0006726573756c740576616c756505706c61696e0473746570036f6666",
        "0777616974696e6706437573746f6d0f417574686f72656420736c696465720c506c6169",
        "6e20736c69646572034f6e650354776f0554687265650e417574686f7265642073746570",
        "730000060103000204000000000000e03f0304000000000000e03f04030205010601000a",
        "010200030100000302060003010000030406010101040101050301000003140600030100",
        "00032806010101030301000003c801060003010000039003060103010700010000010100",
        "000201070001000005010000060107000100000801000009051100060a0003280b000328",
        "31000507ff03003a0103030504000a00062502011f000300200003028000040000000000",
        "00d03f31000508ff0301000a00052502021f00030020000302800004000000000000d03f",
        "31000509001600041e010741000603050a050b050c3100050dff03020000000004000102",
        "03040000070000",
    );
    let data: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let surface = surface();
    let row = |page: &Page<'_>, label: &str| {
        let view = page.snapshot().unwrap();
        let (index, node) = view
            .access
            .iter()
            .enumerate()
            .find(|(_, node)| node.label == label)
            .unwrap();
        assert_eq!(node.role, Role::Slider);
        (view.revision, u32::try_from(index).unwrap())
    };
    let adjust = |page: &mut Page<'_>, host: &mut Host, (revision, row), direction| {
        page.accessibility_action(revision, row, direction, Tap::default(), host)
            .unwrap()
    };
    let (up, down) = (AccessAction::Increment, AccessAction::Decrement);
    for trust in [Trust::App, Trust::User, Trust::Untrusted] {
        let mut page = Page::open_bytes(&data, trust, &[], &[], surface, &mut host).unwrap();
        for (label, increment, decrement) in [
            ("Custom", 1, -1),
            ("Authored slider", 9, -11),
            ("Authored steps", 89, -111),
        ] {
            let first = row(&page, label);
            assert!(adjust(&mut page, &mut host, first, up), "increment {label}");
            assert!(!adjust(&mut page, &mut host, first, down), "stale {label}");
            assert_eq!(
                page.snapshot().unwrap().session.state()[0],
                Value::Int(increment)
            );
            let current = row(&page, label);
            assert!(
                adjust(&mut page, &mut host, current, down),
                "decrement {label}"
            );
            assert_eq!(
                page.snapshot().unwrap().session.state()[0],
                Value::Int(decrement)
            );
        }
        let normal = row(&page, "Plain slider");
        {
            use loom_runtime::access::{ControlAction::Slider, control_actions};
            let snapshot = page.snapshot().unwrap();
            let slider = snapshot.access[normal.1 as usize].instance;
            let offered = control_actions(snapshot.session, snapshot.layout, slider).unwrap();
            assert!(matches!(offered.as_slice(), [Slider(true), Slider(false)]));
        }
        assert!(adjust(&mut page, &mut host, normal, up));
        assert_eq!(
            page.snapshot().unwrap().session.state()[..4],
            [
                Value::Int(-111),
                Value::Double(0.5),
                Value::Double(0.75),
                Value::Int(1)
            ]
        );
        for slot in [SlotId(4), SlotId(5)] {
            page.step(
                &[Event::Set(slot, Input::Bool(true))],
                &[],
                surface,
                &mut host,
            )
            .unwrap();
            let disabled = row(&page, "Custom");
            assert!(!adjust(&mut page, &mut host, disabled, up));
            assert_eq!(
                page.snapshot().unwrap().session.state()[0],
                Value::Int(-111)
            );
            page.step(
                &[Event::Set(slot, Input::Bool(false))],
                &[],
                surface,
                &mut host,
            )
            .unwrap();
        }
    }
}

#[test]
fn accessibility_adjust_keeps_its_direction_when_the_tap_shares_the_action() {
    use loom_runtime::{controls::actions::Tap, page::AccessAction};

    let hex = concat!(
        "4c4f4f4d0400060003696e630364656303746170054c6576656c06736c69646572000000",
        "010102000201070001040100010402000104030001030005000005043100050445000505",
        "ff0300230300000000000700",
    );
    let data: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let at = page.snapshot().unwrap();
    assert_eq!(at.access[0].label, "Level");
    let revision = at.revision;
    assert!(
        page.accessibility_action(
            revision,
            0,
            AccessAction::Increment,
            Tap::default(),
            &mut host
        )
        .unwrap()
    );
    let at = page.snapshot().unwrap();
    let [Effect::Emit { name, .. }] = at.session.effects() else {
        panic!("expected one direction-specific event");
    };
    assert_eq!(at.session.values().string(*name).unwrap(), "inc");
}

#[test]
fn rows_preserve_emitted_values_and_idle_reuses_the_snapshot() {
    let data = document();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let first = page.snapshot().unwrap();
    assert!(!first.display.layers.is_empty());
    assert!(!first.access.is_empty());
    let count = first.session.instances().len();
    let updated = page
        .step(&[Event::Handler("more", &[])], &[], surface(), &mut host)
        .unwrap();
    assert_eq!(updated.session.state()[0], Value::Int(4));
    assert!(updated.session.instances().len() > count);
    let [Effect::Emit { name, args, .. }] = updated.session.effects() else {
        panic!()
    };
    let values = updated.session.values();
    assert_eq!(values.string(*name).unwrap(), "updated");
    assert_eq!(values.text(args[0]).unwrap(), "rows 4");
    let revision = updated.revision;
    let layers = updated.display.layers.as_ptr();
    let calls = host.calls;
    assert!(calls > 0);
    let idle = page
        .step(&[Event::Clock(1.)], &[], surface(), &mut host)
        .unwrap();
    assert_eq!(idle.revision, revision);
    assert_eq!(idle.display.layers.as_ptr(), layers);
    assert_eq!(host.calls, calls);
    assert!(idle.session.effects().is_empty());
}

#[test]
fn on_a_screen_with_another_scale_repeats_go_on_and_movements_arrive() {
    let hex = include_str!("fixtures/view-clock.txt").lines().next().unwrap().strip_prefix("page ").unwrap();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let places = |backings: [f64; 4]| {
        let mut host = Host::default();
        let mut shown = Surface { now: 1., ..surface() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], shown, &mut host).unwrap();
        page.set_scene_only(true);
        page.step(&[Event::Handler("turn", &[Input::Int(1)])], &[], shown, &mut host).unwrap();
        backings.into_iter().zip([1.1, 1.5, 1.7, 2.5]).map(|(backing, now)| {
            shown.now = now;
            shown.grid.backing = backing;
            page.step(&[], &[], shown, &mut host).unwrap();
            let view = page.snapshot().unwrap();
            ["plain", "global", "inside"].map(|id| {
                let element = view.layout.element(page.named_instance(id).unwrap() as usize).unwrap();
                let commands = view.display.drawing().unwrap().commands.iter().filter(|command| command.element == element);
                commands.map(|command| match command.step {
                    Step::Group { effect: display::Effect::Transform(moved), .. } => moved.tx,
                    Step::Fill { shell, .. } => shell.frame.x,
                    _ => 0.,
                }).sum::<f64>()
            })
        }).collect::<Vec<_>>()
    };
    let [same, other] = [places([1.; 4]), places([1., 2., 2., 1.])];
    assert_eq!([same[1][0], same[2][0], same[3][0]].map(f64::round), [25., 35., 75.]);
    assert!(same[2][2] < 40.);
    for (same, other) in same.iter().zip(&other).skip(1) {
        assert_eq!(other, &[same[0], same[1], 40.]);
    }
}

#[test]
fn presentation_keys_cover_resource_changes_and_new_sessions() {
    let data = document();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let other = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let first = page.snapshot().unwrap();
    assert_ne!(first.session_id, other.snapshot().unwrap().session_id);
    let (mut revision, mut resources) = (first.revision, first.resources);
    let mut next = surface();
    for i in 0..3 {
        match i {
            0 => next.dark = true,
            1 => next.grid.backing = 2.,
            _ => next.resources += 1,
        }
        let calls = host.calls;
        let view = page.step(&[], &[], next, &mut host).unwrap();
        assert!(view.revision > revision && view.resources > resources);
        assert!(host.calls > calls);
        (revision, resources) = (view.revision, view.resources);
    }
    assert!(matches!(
        page.step(
            &[],
            &[Scroll {
                instance: u32::MAX,
                distance: 1.
            }],
            next,
            &mut host
        ),
        Err(Error::InvalidReference)
    ));
    next.grid.factor = f64::NAN;
    assert!(matches!(
        page.step(&[], &[], next, &mut host),
        Err(Error::InvalidReference)
    ));
    assert_eq!(page.snapshot().unwrap().revision, revision);
}

#[test]
fn malformed_open_and_failed_projection_cannot_publish_partial_output() {
    let data = document();
    let mut host = Host::default();
    assert!(matches!(
        Page::open_bytes(&data[..3], Trust::Untrusted, &[], &[], surface(), &mut host),
        Err(OpenError::Decode(_))
    ));
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    host.fault = true;
    let next = Surface {
        resources: 1,
        ..surface()
    };
    assert!(matches!(
        page.step(&[], &[], next, &mut host),
        Err(Error::PageFault)
    ));
    assert!(matches!(page.snapshot(), Err(Error::PageFault)));
    assert!(matches!(
        page.step(&[], &[], surface(), &mut host),
        Err(Error::PageFault)
    ));
}

#[test]
fn focus_survives_a_control_action_and_a_new_presentation() {
    use loom_runtime::controls::batch::{Change, Input, TimedInput};
    let data = include_bytes!("../../../Tests/Fixtures/format/format.v6.loomb");
    let mut host = Host::default();
    let mut surface = surface();
    surface.viewport = Size {
        width: 400.,
        height: 700.,
    };
    let mut page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut host).unwrap();
    let input = |event| TimedInput { time: 1., event };
    let initial = page.snapshot().unwrap().revision;
    let (after, changes) = page
        .step_inputs(
            &[Event::Clock(1.)],
            &[
                input(Input::Traverse { forward: true }),
                input(Input::Key("return")),
            ],
            surface,
            &mut host,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    assert!(matches!(
        changes,
        [Change::Focus(Some(_)), Change::Activate { .. }]
    ));
    assert!(after.revision > initial);
    surface.dark = true;
    page.step(&[], &[], surface, &mut host).unwrap();
    let (_, changes) = page
        .step_inputs(
            &[],
            &[input(Input::Key("return"))],
            surface,
            &mut host,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    assert!(matches!(changes, [Change::Activate { .. }]));
}

#[test]
fn new_environment_and_direction_invalidate_measurement_and_keep_the_session() {
    use loom_runtime::environment::Environment;
    let data = document();
    let mut host = Host::default();
    let mut config = surface();
    config.row_keep = Some(4.);
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], config, &mut host).unwrap();
    let first = page.snapshot().unwrap();
    let (id, initial) = (first.session_id, first.resources);
    config.right_to_left = true;
    let rtl = page.step(&[], &[], config, &mut host).unwrap();
    assert!(rtl.layout.layout.right_to_left);
    assert_eq!(rtl.layout.row_keep, Some(4.));
    assert!(rtl.resources > initial);
    let prior = rtl.resources;
    let calls = host.calls;
    let changed = page
        .refresh_environment(Environment::default(), config, &mut host)
        .unwrap();
    assert!(changed.resources > prior && host.calls > calls);
    assert_eq!(changed.session_id, id);
    config.row_keep = Some(f64::INFINITY);
    assert!(matches!(
        page.step(&[], &[], config, &mut host),
        Err(Error::InvalidReference)
    ));
}

#[test]
fn a_disappearing_view_runs_before_the_replacement_and_idle_never_repeats_either() {
    use loom_runtime::{model::SlotId, session::Input};
    let hex = "4c4f4f4d090009000473686f77036c6f670141014201430144024f6e034f6666000002010202050000050301010005030600030101000504060003010100050506000301010005060600010100040100010001000101010001020100010306030003000005070b07000c0701001300000100030003000005080b07020c07030013000001020f00012601040201030000000104050000070000";
    let data: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let log = |p: &Page<'_>| {
        let s = p.snapshot().unwrap().session;
        s.values().text(s.state()[1]).unwrap()
    };
    assert_eq!(log(&page), "A");
    page.step(
        &[Event::Set(SlotId(0), Input::Bool(false))],
        &[],
        surface(),
        &mut host,
    )
    .unwrap();
    assert_eq!(log(&page), "ABC");
    page.step(&[], &[], surface(), &mut host).unwrap();
    page.step(&[Event::Refresh], &[], surface(), &mut host)
        .unwrap();
    assert_eq!(log(&page), "ABC");
    page.step(
        &[Event::Set(SlotId(0), Input::Bool(true))],
        &[],
        surface(),
        &mut host,
    )
    .unwrap();
    assert_eq!(log(&page), "ABCDA");
}

#[test]
fn ticks_fixed_starts_its_interval_on_appearance_and_keeps_it_through_idle() {
    let hex = "4c4f4f4d09000400077365636f6e6473084d6573736167657306616363656e740000010103000003040003f00101000908010600010004fca9f1d24d62903f0301000004fca9f1d24d62903f060001010c0101000001000002030300010000050200110003110005030a01000b00030800000002010003100b0700020001020000070000";
    let data: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    assert_eq!(
        page.snapshot().unwrap().session.next_deadline(),
        Some(0.016)
    );
    for tick in [1, 2, 3] {
        let now = 0.016 * tick as f64;
        page.step(&[Event::Clock(now - 0.001)], &[], surface(), &mut host)
            .unwrap();
        let view = page
            .step(&[Event::Clock(now)], &[], surface(), &mut host)
            .unwrap();
        assert_eq!(view.session.state()[0], Value::Double(now));
    }
}

fn scrolling_document() -> Vec<u8> {
    let hex = "4c4f4f4d0400140004726f7773097363726f6c6c2e746f0f7363726f6c6c2e746f4f6666736574097363726f6c6c2e62790d7363726f6c6c2e72657665616c04526f772002722d017303746f70066265666f7265076265747765656e05616674657208696e66696e697479066f666673657402627905676c6964650672657665616c056d6978656403726f77000101060004020304050c0101000102000300050602000a020300050702000a02010005080100050901000101000201000320010003280100031401020107010800030405060108010304010601080203040106010801030401070108030301080605040a00080203040906040b00080203040a06040c0001080003010b06050300040001020b00033c0d00050d3001030010000227010028010101000d000001010c00021000030230000508010200000101000300010304070900000e01010f0102100103110104120005130206000700";
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn scroll_place(snapshot: &loom_runtime::page::Snapshot<'_, '_>) -> (u32, f64) {
    let layout = snapshot.layout;
    for i in 0..snapshot.session.instances().len() {
        let Some(element) = layout.element(i) else {
            continue;
        };
        if layout.id(snapshot.session, element) == "s" {
            return (i as u32, layout.layout.offset(element).y);
        }
    }
    panic!()
}

#[test]
fn document_scrolls_apply_once_after_layout_and_reach_lazy_rows() {
    use loom_runtime::{model::SlotId, session::Input};
    let data = scrolling_document();
    let mut host = Host::default();
    let rows: Vec<_> = (0..300).map(Input::Int).collect();
    let mut page = Page::open_bytes(
        &data,
        Trust::Untrusted,
        &[(SlotId(0), Input::List(&rows))],
        &[],
        surface(),
        &mut host,
    )
    .unwrap();
    for (name, arguments, expected) in [
        ("offset", vec![Input::Int(1000)], 1000.),
        ("by", vec![Input::Int(-40)], 960.),
        ("top", vec![], 0.),
        ("row", vec![Input::Text("r-245"), Input::Text("top")], 7350.),
        ("reveal", vec![Input::Text("r-18")], 524.),
    ] {
        let shot = page
            .step(
                &[Event::Handler(name, &arguments)],
                &[],
                surface(),
                &mut host,
            )
            .unwrap();
        assert!(!shot.moves_on);
        assert!(shot.session.effects().is_empty());
        assert_eq!(scroll_place(&shot).1, expected, "{name}");
        assert!(shot.display.ops.iter().any(|op| matches!(op, loom_runtime::display::Op::Text { .. })));
        let revision = shot.revision;
        let idle = page
            .step(
                &[],
                &[],
                Surface {
                    now: 1.,
                    ..surface()
                },
                &mut host,
            )
            .unwrap();
        assert_eq!(idle.revision, revision);
        assert_eq!(scroll_place(&idle).1, expected);
    }
    let shot = page
        .step(&[Event::Handler("mixed", &[])], &[], surface(), &mut host)
        .unwrap();
    assert_eq!(scroll_place(&shot).1, 554.);
    let names: Vec<_> = shot
        .session
        .effects()
        .iter()
        .map(|e| {
            let Effect::Emit { name, .. } = e else {
                panic!()
            };
            shot.session.values().string(*name).unwrap()
        })
        .collect();
    assert_eq!(names, ["before", "between", "after"]);
}

#[test]
fn page_scroll_uses_the_frame_clock_and_stops_on_manual_scroll_or_reduced_motion() {
    use loom_runtime::{model::SlotId, session::Input};
    let data = scrolling_document();
    let mut host = Host::default();
    let rows: Vec<_> = (0..300).map(Input::Int).collect();
    let mut page = Page::open_bytes(
        &data,
        Trust::App,
        &[(SlotId(0), Input::List(&rows))],
        &[],
        surface(),
        &mut host,
    )
    .unwrap();
    let glide = || Event::Handler("glide", &[Input::Int(600)]);
    let time = |now| Surface { now, ..surface() };
    let start = page.step(&[glide()], &[], time(1.), &mut host).unwrap();
    assert!(start.moves_on);
    let moving = page.step(&[], &[], time(1.05), &mut host).unwrap();
    let (instance, y) = scroll_place(&moving);
    assert!(moving.moves_on && y > 0. && y < 600., "offset {y}");
    let stopped = page
        .step(
            &[],
            &[Scroll {
                instance,
                distance: 10.,
            }],
            time(1.06),
            &mut host,
        )
        .unwrap();
    let offset = scroll_place(&stopped).1;
    assert!(!page.motion_schedule().0);
    let later = page.step(&[], &[], time(2.5), &mut host).unwrap();
    assert!(!later.moves_on);
    assert_eq!(scroll_place(&later).1, offset);
    assert!(
        page.step(&[glide()], &[], time(3.), &mut host)
            .unwrap()
            .moves_on
    );
    let end = page.step(&[], &[], time(4.), &mut host).unwrap();
    assert!(!end.moves_on);
    assert_eq!(scroll_place(&end).1, 600.);
    page.step(&[Event::Handler("top", &[])], &[], time(5.), &mut host)
        .unwrap();
    let reduced = page
        .step(
            &[glide()],
            &[],
            Surface {
                reduces_motion: true,
                ..time(6.)
            },
            &mut host,
        )
        .unwrap();
    assert!(!reduced.moves_on);
    assert_eq!(scroll_place(&reduced).1, 600.);
    assert!(matches!(
        page.step(&[], &[], time(f64::NAN), &mut host),
        Err(Error::InvalidReference)
    ));
}

#[test]
fn owned_page_survives_the_document_buffer_for_both_trust_levels() {
    for trust in [Trust::App, Trust::Untrusted] {
        let mut host = Host::default();
        let mut page =
            Page::open_owned(&document(), trust, &[], &[], surface(), &mut host).unwrap();
        let session_id = page.snapshot().unwrap().session_id;
        let snapshot = page.step(&[], &[], surface(), &mut host).unwrap();
        assert_eq!(snapshot.session_id, session_id);
        assert!(!snapshot.display.ops.is_empty());
    }
}

#[test]
fn a_page_releases_host_binding_names_after_open() {
    let mut host = Host::default();
    let page = {
        let name = String::from("ui.send");
        let binding = loom_runtime::host::NamedBinding {
            name: &name,
            kind: loom_runtime::host::Kind::Action,
            access: Trust::App,
            min_arguments: 0,
            max_arguments: 1,
            replies: &[],
        };
        Page::open_owned(
            &document(),
            Trust::App,
            &[],
            &[binding],
            surface(),
            &mut host,
        )
        .unwrap()
    };
    assert!(!page.snapshot().unwrap().display.layers.is_empty());
}

fn view_size_document() -> Vec<u8> {
    let hex = "4c4f4f4d0600080004776964650474616c6c0b54776f20636f6c756d6e730a4f6e6520636f6c756d6e07636f6c756d6e730b68656967687453746174650a7769647468537461746501020607000201030002030000010701000003a0060609080600050307070005040001030002000100300005050000000008000502050100";
    (0..hex.len()).step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
#[allow(non_snake_case)]
fn testADocumentFollowsTheSizeOfItsWindow() {
    let data = view_size_document();
    let mut host = Host::default();
    let mut surface = surface();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
    for (width, height, label) in [
        (300.5, 200., "One column"),
        (640., 480.75, "Two columns"),
        (640., 300., "Two columns"),
    ] {
        surface.viewport = Size { width, height };
        let frame = page.step(&[], &[], surface, &mut host).unwrap();
        assert_eq!(frame.session.state(), &[Value::Int(width as i64), Value::Int(height as i64)]);
        assert_eq!(frame.access.iter().map(|n| n.label.as_str()).collect::<Vec<_>>(), [label]);
    }
}

#[test]
#[allow(non_snake_case)]
fn testAFrameOfTheSameSizeKeepsAChangedState() {
    use loom_runtime::{model::SlotId, session::Input};
    let data = view_size_document();
    let mut host = Host::default();
    let surface = Surface { viewport: Size { width: 300., height: 200. }, ..surface() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
    let change = Event::Set(SlotId(0), Input::Int(500));
    let frame = page.step(&[change], &[], surface, &mut host).unwrap();
    assert_eq!(frame.session.state(), &[Value::Int(500), Value::Int(200)]);
}

#[test]
fn a_layout_proposal_preserves_viewport_state_until_a_window_shows_it() {
    use loom_runtime::{binary::DecodeProfile, document::decode, layout::page::PageLayout, session::Session};
    let bytes = view_size_document();
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let initial = session.state().to_vec();
    let proposal = Size { width: 400., height: 300. };
    let mut layout = PageLayout::default();
    let mut host = Host::default();
    session.arrange(&mut layout, &mut host, proposal).unwrap();
    assert_eq!(session.state(), initial);
    session.show(&mut layout, &mut host, proposal).unwrap();
    assert_eq!(session.state(), &[Value::Int(400), Value::Int(300)]);
}

#[test]
fn a_field_that_first_appears_after_open_gets_its_label() {
    use loom_runtime::{display::Op, model::SlotId, session::Input};

    let hex = "4c4f4f4d040005000573686f776e05717565727906736561726368055469746c65000201010205030001010100000503000100000504000900022502010a0003f0010013000001010f000126010001020000000200030400000700";
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let labels = |ops: &[Op]| ops.iter().filter(|op| matches!(op, Op::Text { .. })).count();
    assert_eq!(labels(&page.snapshot().unwrap().display.ops), 1);
    for shown in [true, false, true] {
        let event = Event::Set(SlotId(0), Input::Bool(shown));
        let view = page.step(&[event], &[], surface(), &mut host).unwrap();
        assert_eq!(labels(&view.display.ops), 1 + usize::from(shown));
    }
}

#[test]
fn focused_editor_draws_preedit_without_committing_and_restarts_the_clock() {
    use loom_runtime::{
        controls::{
            batch::{Input, TimedInput},
            field::TextEdit,
            field_display::FieldUpdate,
            field_label::FieldLabel,
        },
        layout::tree::Kind,
    };
    let hex = include_str!("fixtures/motion-parts.txt")
        .split_whitespace()
        .nth(1)
        .unwrap();
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut surface = surface();
    surface.viewport = Size {
        width: 480.,
        height: 850.,
    };
    surface.now = 1.;
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
    let before = page.snapshot().unwrap();
    let instance = before
        .session
        .instances()
        .iter()
        .position(|i| Kind::from_code(i.kind) == Some(Kind::TextField))
        .unwrap() as u32;
    let identity = before.session.instances()[instance as usize].identity;
    let mut edit = TextEdit::new("ab", 0, false);
    edit.select(0, 2);
    edit.mark("文字", Some(0..1));
    let (view, _) = page
        .step_inputs(
            &[],
            &[
                TimedInput {
                    time: 1.,
                    event: Input::Focus(Some(instance)),
                },
                TimedInput {
                    time: 1.,
                    event: Input::Field(FieldUpdate {
                        identity,
                        edit: &edit,
                        key_window: true,
                    }),
                },
            ],
            surface,
            &mut host,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    let active = view.layout.active_field(instance).unwrap();
    assert_eq!(active.edit.marked(), Some(0..2));
    assert_eq!(active.edit.selection(), 0..1);
    let layer = view
        .display
        .layers
        .iter()
        .find(|l| l.instance == instance)
        .unwrap();
    let label = FieldLabel::read(view.layout, view.session, layer)
        .unwrap()
        .unwrap();
    assert_eq!(label.text, "文字");
    assert_eq!(view.layout.content(view.session, instance).unwrap().0, "ab");
    let mut buffer = String::from("previous value");
    let storage = buffer.as_ptr();
    view.layout.content_into(view.session, instance, &mut buffer).unwrap();
    assert_eq!(buffer, "ab");
    assert_eq!(buffer.as_ptr(), storage);
    let edit = TextEdit::new("ab", 0, false);
    surface.now = 1.1;
    let (view, _) = page
        .step_inputs(
            &[],
            &[TimedInput {
                time: surface.now,
                event: Input::Field(FieldUpdate {
                    identity,
                    edit: &edit,
                    key_window: true,
                }),
            }],
            surface,
            &mut host,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    assert_eq!(view.display.drawing().unwrap().next_wake(), Some(0.51));
    let revision = view.revision;
    surface.now = 1.4;
    assert_eq!(
        page.step(&[], &[], surface, &mut host).unwrap().revision,
        revision
    );
    surface.now = 1.62;
    let next = page.step(&[], &[], surface, &mut host).unwrap();
    assert!(next.revision > revision);
    assert!((next.display.drawing().unwrap().next_wake().unwrap() - 0.49).abs() < 1e-10);
    let (blur, _) = page
        .step_inputs(
            &[],
            &[TimedInput {
                time: surface.now,
                event: Input::Focus(None),
            }],
            surface,
            &mut host,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    assert!(blur.layout.active_field(instance).is_none());
    assert_eq!(blur.display.drawing().unwrap().next_wake(), None);
}

#[test]
fn the_suffix_of_a_field_has_the_color_of_a_hint() {
    use loom_runtime::controls::field_label::FieldLabel;
    let hex = include_str!("fixtures/field-suffix.txt").trim_end();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let view = page.snapshot().unwrap();
    let labels = view.display.layers.iter().filter_map(|layer| FieldLabel::read(view.layout, view.session, layer).unwrap());
    let [label] = labels.collect::<Vec<_>>().try_into().ok().unwrap();
    assert_eq!(label.text, "@bot");
    assert_eq!(label.color, view.layout.theme.token("text"));
    assert_eq!(label.suffix, Some((1, view.layout.theme.token("secondary"))));
}

#[test]
fn an_offscreen_or_empty_viewport_focused_field_does_not_schedule_caret_wakes() {
    use loom_runtime::controls::{
        batch::{Input, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
    };
    let hex = include_str!("fixtures/field-suffix.txt").trim_end();
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut surface = surface();
    surface.now = 1.;
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
    let view = page.snapshot().unwrap();
    let instance = view
        .session
        .instances()
        .iter()
        .position(|i| i.kind == 9)
        .unwrap() as u32;
    let identity = view.session.instances()[instance as usize].identity;
    let edit = TextEdit::new("ab", 0, false);
    let (view, _) = page
        .step_inputs(
            &[],
            &[
                TimedInput {
                    time: surface.now,
                    event: Input::Focus(Some(instance)),
                },
                TimedInput {
                    time: surface.now,
                    event: Input::Field(FieldUpdate {
                        identity,
                        edit: &edit,
                        key_window: true,
                    }),
                },
            ],
            surface,
            &mut host,
            |_, _, _| unreachable!(),
        )
        .unwrap();
    assert_eq!(view.display.drawing().unwrap().next_wake(), Some(0.51));
    surface.viewport = Size {
        width: 0.0,
        height: 0.0,
    };
    surface.now = 1.1;
    let hidden = page.step(&[], &[], surface, &mut host).unwrap();
    assert_eq!(hidden.display.drawing().unwrap().next_wake(), None);
    surface.viewport = Size {
        width: 320.0,
        height: 240.0,
    };
    surface.now = 1.2;
    let restored = page.step(&[], &[], surface, &mut host).unwrap();
    assert!(restored.display.drawing().unwrap().next_wake().is_some());
}

#[test]
fn a_view_of_the_host_decides_the_height_of_its_place() {
    let hex = "4c4f4f4d04000300077072657669657708696e66696e6974790000000000031700021d0005010d000502001100020a0003280b00032800000001010003000200010200000700";
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host { media: 40., ..Host::default() };
    let mut next = surface();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], next, &mut host).unwrap();
    let heights = |page: &Page| {
        let s = page.snapshot().unwrap();
        [1, 2].map(|at| s.layout.layout.tree.n(s.layout.element(at).unwrap()).frame)
    };
    let first = heights(&page);
    assert_eq!((first[0].width, first[0].height), (320., 40.));
    host.media = 90.;
    next.resources += 1;
    page.step(&[], &[], next, &mut host).unwrap();
    let second = heights(&page);
    assert_eq!((second[0].height, second[1].y - first[1].y), (90., 25.));
}

#[test]
fn a_zoomed_window_stands_its_views_on_pixels() {
    use loom_runtime::display::Grid;
    let hex = "4c4f4f4d0400020008696e66696e6974790000000000061100020b0003500d000501001100020b0003500d00050100010002010003000d0005010200011100020a0003280b000328000200020b0003660d0005010103000002010003000d0005010202040500000700";
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host::default();
    let window = |factor, backing| Surface {
        viewport: Size { width: 301., height: 200. },
        grid: Grid { factor, backing },
        ..Surface::default()
    };
    let places = |page: &Page| {
        let shown = page.snapshot().unwrap().layout;
        let [row, share, middle] = [1, 3, 5].map(|at| shown.layout.n(shown.element(at).unwrap()).frame);
        [row.y, share.x, share.width, middle.x, middle.y]
    };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], window(1., 1.), &mut host).unwrap();
    for (factor, backing, expected) in [
        (1., 2., [54., 150., 151., 140., 15.]),
        (1.25, 1., [54.4, 150.4, 150.4, 140., 15.2]),
        (1.5, 1., [54., 150., 226. / 1.5, 140., 23. / 1.5]),
        (1.25, 2., [54.4, 150.4, 150.4, 140.4, 15.2]),
        (1., 1., [54., 150., 151., 140., 15.]),
    ] {
        let next = window(factor, backing);
        page.step(&[], &[], next, &mut host).unwrap();
        let opened = Page::open_bytes(&data, Trust::App, &[], &[], next, &mut host).unwrap();
        assert_eq!([places(&page), places(&opened)], [expected; 2], "{factor} {backing}");
    }
}

#[test]
fn a_legend_is_as_high_as_the_rows_of_its_chips() {
    use loom_runtime::{layout::tree::Kind, model::SlotId, session::Input};

    struct Letters;
    impl AccessHost for Letters {}
    impl TextHost for Letters {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer { size: Size::default(), reusable: true }
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
        fn segment_width(&mut self, title: &str, _: f32) -> Option<f64> {
            let width = |letter| match letter {
                'W' | 'M' => 13.,
                'i' | 'l' | ' ' => 4.,
                _ => 7.,
            };
            Some(title.chars().map(width).sum())
        }
    }
    let hex = include_str!("fixtures/chart-legend.txt").trim();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let surface = Surface { viewport: Size { width: 300., height: 480. }, ..Surface::default() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Letters).unwrap();
    let heights = |page: &Page| {
        let nodes = &page.snapshot().unwrap().layout.layout.tree.nodes;
        let charts = nodes.iter().filter(|n| matches!(n.kind, Kind::Chart | Kind::ChartLegend));
        charts.map(|n| n.frame.height).collect::<Vec<_>>()
    };
    assert_eq!(heights(&page), [68., 30., 338.]);
    for (names, height) in [
        (["iiiiiiiiii", "llllllllll"], 30.),
        (["WWWWWWWWWW", "llllllllll"], 30.),
        (["WWWWWWWWWW   ", "llllllllll"], 30.),
        (["WWWWWWWWWWWWWWWWWWWWWWWWW", "l"], 68.),
        (["😀WWWWWWWWWWWWWWWWWWWWWWWW", "l"], 68.),
    ] {
        let names = names.map(|name| [("name", Input::Text(name))]);
        let series = names.each_ref().map(|name| Input::Record(name));
        let named = Event::Set(SlotId(0), Input::List(&series));
        page.step(&[named], &[], surface, &mut Letters).unwrap();
        assert_eq!(heights(&page), [height, 30., 338.]);
    }
}

#[test]
fn a_dragged_pager_shows_the_neighbor_and_glides_back_when_it_is_let_go() {
    use loom_runtime::layout::tree::Kind;
    let hex = "4c4f4f4d040004000470616765072366663030303008696e66696e697479000101030000000007110003110005020a0003140b000314000200020d0005030f0005030100110003110005020a0003140b000314000200020d0005030f0005030102110003110005020a0003140b000314000200020d0005030f00050301041e0002c00002250200030103050600000700";
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let place = |page: &Page| {
        let s = page.snapshot().unwrap();
        let at = (0..s.session.instances().len()).find(|&at| s.layout.element(at).is_some_and(|e| s.layout.layout.tree.n(e).kind == Kind::HScroll)).unwrap();
        let shown = s.display.layers.iter().filter(|layer| s.layout.layout.tree.n(layer.element).kind == Kind::Rect).count();
        (at as u32, s.layout.layout.tree.offset(s.layout.element(at).unwrap()).x, shown)
    };
    let time = |now| Surface { now, ..surface() };
    let (instance, start, shown) = place(&page);
    assert_eq!((start, shown), (0., 1));
    page.step(&[], &[Scroll { instance, distance: 100. }], time(1.), &mut host).unwrap();
    page.step(&[], &[Scroll { instance, distance: 60. }], time(1.1), &mut host).unwrap();
    assert_eq!(place(&page), (instance, 160., 2));
    page.step(&[], &[], time(3.), &mut host).unwrap();
    assert_eq!(place(&page), (instance, 160., 2));
    page.step(&[], &[Scroll { instance, distance: -160. }], time(4.), &mut host).unwrap();
    assert_eq!(page.slide_targets().iter().map(|slide| slide.1).collect::<Vec<_>>(), [0.]);
    let (current, from, to, curve) = page.slide_motion(instance).unwrap();
    assert_eq!((current, from, to, curve.duration), (160., 160., 0., 0.4));
    let snapshot = page.step(&[], &[], time(4.05), &mut host).unwrap();
    assert!(snapshot.moves_on);
    let x = place(&page).1;
    assert!(x > 0. && x < 160., "{x}");
    assert!(!page.step(&[], &[], time(6.), &mut host).unwrap().moves_on);
    assert!(page.slide_motion(instance).is_none());
    assert_eq!(place(&page).1, 0.);
}

#[test]
fn a_field_is_as_high_as_the_lines_typed_in_it() {
    use loom_runtime::{layout::tree::Kind, model::SlotId, session::{EvaluatedProperty, Input, Session}};

    struct Lines;
    impl AccessHost for Lines {}
    impl TextHost for Lines {
        fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
            let limit = if item.line_limit > 0 { item.line_limit as usize } else { usize::MAX };
            let height = item.text.lines().count().min(limit) as f64 * 16.;
            TextAnswer { size: Size { width, height }, reusable: true }
        }
        fn image(&mut self, _: &str) -> Size {
            Size::default()
        }
        fn field_prompt(&mut self, item: TextItem<'_>, width: f64, _: &Session<'_>, _: &[EvaluatedProperty]) -> Option<TextAnswer> {
            Some(self.text(item, width))
        }
    }
    let hex = "4c4f4f4d04000900056472616674074d65737361676505410a420a4305486f75727302310a020a68084f6e65206c696e65076c656164696e67000101050000000005090003210005022502001b00030a00090004210005032502001b0003049700030000090005210005042502001b00030aa6000505af000506000900022100050725020000000002010003000200050804000102030400000700";
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut surface = surface();
    surface.viewport.height = 600.;
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut Lines).unwrap();
    for (draft, heights) in [
        ("", [28., 60., 60., 28.]),
        ("a\nb\nc", [60., 60., 92., 28.]),
        ("1\n2\n3\n4\n5\n6\n7", [92., 60., 92., 28.]),
        ("a", [28., 60., 60., 28.]),
        ("a\n\n", [60., 60., 92., 28.]),
    ] {
        let event = Event::Set(SlotId(0), Input::Text(draft));
        let view = page.step(&[event], &[], surface, &mut Lines).unwrap();
        let nodes = &view.layout.layout.tree.nodes;
        let shown: Vec<_> = nodes.iter().filter(|n| n.kind == Kind::TextField).map(|n| n.frame.height).collect();
        assert_eq!(shown, heights, "{draft:?}");
    }
}

#[test]
fn scene_only_skips_flat_display_and_materializes_layers_on_demand() {
    let hex = "4c4f4f4d040004000470616765072366663030303008696e66696e697479000101030000000007110003110005020a0003140b000314000200020d0005030f0005030100110003110005020a0003140b000314000200020d0005030f0005030102110003110005020a0003140b000314000200020d0005030f00050301041e0002c00002250200030103050600000700";
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host::default();
    let mut full = Page::open_owned_with_environment(&data, Trust::App, &[], &[], Default::default(), surface(), &mut host).unwrap();
    let mut scene_only = Page::open_scene_only_with_environment(&data, Trust::App, &[], &[], Default::default(), surface(), &mut host).unwrap();
    assert!(scene_only.snapshot().unwrap().display.layers.is_empty());
    assert!(scene_only.snapshot().unwrap().display.drawing().is_some());
    scene_only.ensure_display().unwrap();
    assert!(scene_only.snapshot().unwrap().display.drawing().is_some());
    assert_eq!(
        scene_only.snapshot().unwrap().display.layers,
        full.snapshot().unwrap().display.layers
    );
    assert_eq!(
        scene_only.snapshot().unwrap().display.ops,
        full.snapshot().unwrap().display.ops
    );
    let instance = (0..scene_only.snapshot().unwrap().session.instances().len())
        .find(|&at| {
            let s = scene_only.snapshot().unwrap();
            s.layout.element(at).is_some_and(|e| s.layout.layout.tree.n(e).kind == loom_runtime::layout::tree::Kind::HScroll)
        })
        .unwrap() as u32;
    let time = |now| Surface { now, ..surface() };
    full.step(&[], &[Scroll { instance, distance: 160. }], time(1.), &mut host).unwrap();
    scene_only.step(&[], &[Scroll { instance, distance: 160. }], time(1.), &mut host).unwrap();
    assert!(scene_only.snapshot().unwrap().display.layers.is_empty());
    full.step(&[], &[Scroll { instance, distance: -160. }], time(2.), &mut host).unwrap();
    scene_only.step(&[], &[Scroll { instance, distance: -160. }], time(2.), &mut host).unwrap();
    assert_eq!(scene_only.slide_targets(), full.slide_targets());
    scene_only.ensure_display().unwrap();
    assert_eq!(
        scene_only.snapshot().unwrap().display.layers,
        full.snapshot().unwrap().display.layers
    );
    assert_eq!(
        scene_only.snapshot().unwrap().display.ops,
        full.snapshot().unwrap().display.ops
    );
}

#[test]
fn open_hosted_applies_insets_wallpaper_and_native_loops_in_one_present() {
    let hex = "4c4f4f4d040004000470616765072366663030303008696e66696e697479000101030000000007110003110005020a0003140b000314000200020d0005030f0005030100110003110005020a0003140b000314000200020d0005030f0005030102110003110005020a0003140b000314000200020d0005030f00050301041e0002c00002250200030103050600000700";
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let backdrop = (loom_runtime::display::HostWallpaper::Color([0.1, 0.2, 0.3, 1.0]), 3);
    let mut host = Host::default();
    let mut two_step = Page::open_scene_only_with_environment(&data, Trust::App, &[], &[], Default::default(), surface(), &mut host).unwrap();
    two_step.set_native_loops();
    two_step.set_host_insets(Some([48., 32.])).unwrap();
    two_step.set_wallpaper(backdrop.0.clone(), backdrop.1);
    two_step.step(&[], &[], surface(), &mut host).unwrap();

    let mut one_step = Page::open_hosted_with_environment(
        &data,
        Trust::App,
        &[],
        &[],
        Default::default(),
        surface(),
        Some([48., 32.]),
        backdrop,
        &mut host,
    )
    .unwrap();
    assert_eq!(one_step.snapshot().unwrap().revision, 1);
    one_step.ensure_display().unwrap();
    two_step.ensure_display().unwrap();
    assert_eq!(
        one_step.snapshot().unwrap().display.layers,
        two_step.snapshot().unwrap().display.layers
    );
    assert_eq!(
        one_step.snapshot().unwrap().display.ops,
        two_step.snapshot().unwrap().display.ops
    );
}

#[test]
fn rows_move_when_no_table_shows_the_page() {
    use loom_runtime::{display::Step, model::SlotId, session::Input};

    let hex = include_str!("fixtures/table-rows.txt").trim();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host::default();
    let at = |now| Surface { now, ..surface() };
    let opened =
        Page::open_scene_only_with_environment(&data, Trust::App, &[], &[], Default::default(), at(0.), &mut host);
    let mut page = opened.unwrap();
    let items = [9, 1, 2, 3].map(Input::Int);
    page.step(&[Event::Set(SlotId(0), Input::List(&items))], &[], at(1.), &mut host).unwrap();
    page.step(&[], &[], at(1.5), &mut host).unwrap();
    let scene = page.snapshot().unwrap().display.drawing().unwrap();
    let rows = scene.commands.iter().filter_map(|command| match command.step {
        Step::Fill { shell, .. } => Some(shell.frame.y),
        _ => None,
    });
    let pushed = 20. * loom_motion::Curve::named("easeOut", 1., 0.).progress(0.5);
    assert_eq!(rows.collect::<Vec<_>>(), [0., pushed, 20. + pushed, 40. + pushed]);
}

#[test]
fn host_rows_controls_lazy_realization_and_retirement() {
    use loom_runtime::{model::SlotId, session::Input};
    let hex = "4c4f4f4d0900070004726f7773016b0168072363633333323208696e66696e69747906626f74746f6d0000010106000003010100020200030202020003030004110003110005040b01020d0005050010000327010028010122050201000d00010100030001010c0003550005060d0005050f0005050102030000070000";
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let rows_data: Vec<[(&str, Input<'_>); 2]> = (0..2000)
        .map(|i| [("k", Input::Int(i)), ("h", Input::Double(40.0))])
        .collect();
    let rows_inputs: Vec<Input<'_>> = rows_data.iter().map(|r| Input::Record(r)).collect();
    let initial = [(SlotId(0), Input::List(&rows_inputs))];
    let mut host = Host::default();
    let mut page = Page::open_hosted_with_chunks(
        &data,
        Trust::App,
        &initial,
        None,
        &[],
        Default::default(),
        surface(),
        None,
        vec![HostRows { node: 1, range: 1985..2000, retained: vec![] }],
        (loom_runtime::display::HostWallpaper::Plain, 0),
        &mut host,
    )
    .unwrap();
    let list_id = page.snapshot().unwrap().session.instances().iter().find(|i| i.node.0 == 1).unwrap().identity;
    assert_eq!(page.snapshot().unwrap().session.lazy_rows(list_id), Some((2000, 1985..2000)));
    page.set_host_rows(vec![HostRows { node: 1, range: 1960..1980, retained: vec![1940] }]);
    page.step(&[], &[], surface(), &mut host).unwrap();
    assert_eq!(page.snapshot().unwrap().session.lazy_rows(list_id), Some((2000, 1960..1980)));
    assert_eq!(page.snapshot().unwrap().session.retained_rows(list_id), Some(&[1940][..]));
    page.set_host_rows(vec![HostRows { node: 1, range: 0..0, retained: vec![] }]);
    page.step(&[], &[], surface(), &mut host).unwrap();
    assert_eq!(page.snapshot().unwrap().session.lazy_rows(list_id), Some((2000, 0..0)));
    assert_eq!(page.snapshot().unwrap().session.retained_rows(list_id), Some(&[][..]));
}

#[test]
fn what_stands_with_its_clock_asks_for_no_frames() {
    use loom_runtime::session::Input;
    let hex = include_str!("fixtures/clocks-apart.txt").trim_end();
    let data: Vec<_> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let time = |now| Surface { now, ..surface() };
    for name in ["roll", "travel"] {
        let mut host = Host::default();
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], time(1.), &mut host).unwrap();
        page.step(&[Event::Handler("still", &[])], &[], time(1.1), &mut host).unwrap();
        page.step(&[Event::Handler(name, &[])], &[], time(1.2), &mut host).unwrap();
        assert!(page.step(&[], &[], time(3.), &mut host).unwrap().moves_on, "{name}");
        page.step(&[Event::Handler("run", &[Input::Int(0)])], &[], time(3.1), &mut host).unwrap();
        assert!(!page.step(&[], &[], time(4.), &mut host).unwrap().moves_on, "{name}");
        let runs = page.step(&[Event::Handler("run", &[Input::Int(100)])], &[], time(4.1), &mut host).unwrap();
        assert!(runs.moves_on, "{name}");
        page.step(&[Event::Handler("run", &[Input::Int(0)])], &[], time(4.2), &mut host).unwrap();
        for (at, handler) in ["rest", "clock"].into_iter().enumerate() {
            let rests = page.step(&[Event::Handler(handler, &[])], &[], time(4.3 + at as f64), &mut host).unwrap();
            assert!(!rests.moves_on, "{name} {at}");
        }
    }
}

#[test]
fn a_secure_field_with_the_focus_holds_dots_and_never_the_letters() {
    use loom_runtime::{
        controls::{
            batch::{Input, TimedInput},
            field::TextEdit,
            field_display::FieldUpdate,
            field_label::FieldLabel,
        },
        layout::tree::Kind,
        model::SlotId,
        session::Input as State,
    };
    let hex = include_str!("fixtures/secure-field.txt").trim_end();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut host = Host::default();
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
    let field = |page: &Page<'_>| {
        let view = page.snapshot().unwrap();
        let at = view.session.instances().iter().position(|i| i.kind == Kind::TextField as u8).unwrap();
        (at as u32, view.session.instances()[at].identity)
    };
    let (instance, identity) = field(&page);
    let mut typed = TextEdit::new("q\u{301}👩‍👧Zж", 0, false);
    let length = typed.length();
    let mut composed = typed.clone();
    composed.mark("語", None);
    let mut shown = |edit: Option<&TextEdit>, text: &str| {
        let field = edit.map(|edit| Input::Field(FieldUpdate { identity, edit, key_window: true }));
        let inputs: Vec<_> = [Input::Focus(Some(instance))].into_iter().chain(field).map(|event| TimedInput { time: 0., event }).collect();
        let state = [Event::Set(SlotId(0), State::Text(text))];
        let (view, _) = page.step_inputs(&state, &inputs, surface(), &mut host, |_, _, _| unreachable!()).unwrap();
        let active = &view.layout.active_field(instance).expect("a secure field shows its caret").edit;
        let layer = view.display.layers.iter().find(|layer| layer.instance == instance).unwrap();
        let label = FieldLabel::read(view.layout, view.session, layer).unwrap().unwrap().text;
        let steps: Vec<_> = view.display.drawing().unwrap().commands.iter().map(|command| command.step).collect();
        let told = format!("{:?} {:?} {steps:?} {:?}", view.display.layers, view.display.ops, view.access);
        for letters in [label.as_str(), active.text(), active.committed_text(), &told] {
            assert!(!letters.contains(['q', '👩', '👧', 'Z', 'ж', '語']), "{letters}");
        }
        assert!(view.access.iter().any(|node| node.label == "Password" && node.value.is_none()));
        assert_eq!(label, if text.is_empty() { "Password" } else { active.text() });
        (label, active.anchor(), active.caret(), active.marked())
    };
    let text = typed.text().to_owned();
    assert_eq!(shown(None, &text), ("••••".into(), 4, 4, None));
    let places: Vec<_> = (0..=length).map(|unit| {
        typed.select(length, unit);
        shown(Some(&typed), &text).2
    }).collect();
    assert_eq!(places, [0, 0, 1, 1, 1, 1, 1, 2, 3, 4]);
    typed.select(2, length);
    assert_eq!(shown(Some(&typed), &text), ("••••".into(), 1, 4, None));
    assert_eq!(shown(None, &text), ("••••".into(), 1, 4, None));
    assert_eq!(shown(Some(&composed), &text), ("•••••".into(), 5, 5, Some(4..5)));
    assert_eq!(shown(None, "Zж"), ("••".into(), 2, 2, None));
    assert_eq!(shown(None, "").0, "Password");
    typed.select(2, length);
    shown(Some(&typed), &text);
    let mut switched = |hidden| {
        let state = [Event::Set(SlotId(1), State::Bool(hidden))];
        let view = page.step(&state, &[], surface(), &mut host).unwrap();
        let edit = &view.layout.active_field(instance).unwrap().edit;
        (edit.text().to_owned(), edit.anchor(), edit.caret())
    };
    assert_eq!(switched(false), (text, 2, length));
    assert_eq!(switched(true), ("••••".into(), 1, 4));
}

#[test]
fn only_a_readable_field_with_several_lines_keeps_marks_and_only_for_its_own_text() {
    use loom_runtime::{layout::tree::Kind, model::SlotId, session::Input as State};
    let open = |hex: &str| -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    };
    let lines = open(include_str!("fixtures/field-lines.txt").trim_end());
    let secure = open(include_str!("fixtures/secure-field.txt").trim_end());
    for (data, takes_marks) in [(&lines, true), (&secure, false)] {
        let mut host = Host::default();
        let mut page = Page::open_bytes(data, Trust::App, &[], &[], surface(), &mut host).unwrap();
        let mut shown = |events: &[Event<'_>], marks: Option<&[std::ops::Range<usize>]>| {
            let instances = page.snapshot().unwrap().session.instances();
            let at = instances.iter().position(|i| i.kind == Kind::TextField as u8).unwrap();
            let identity = instances[at].identity;
            if let Some(marks) = marks {
                page.mark_misspelled(identity, "the wrold", marks).unwrap();
            }
            let before = page.snapshot().unwrap().revision;
            let snapshot = page.step(events, &[], surface(), &mut host).unwrap();
            let layout = snapshot.layout;
            let field = layout.misspelled(layout.element(at).unwrap());
            (field.map(|field| (field.edit.text().to_owned(), field.marks.clone())), snapshot.revision != before)
        };
        let text = |text| [Event::Set(SlotId(0), State::Text(text))];
        let kept = takes_marks.then(|| ("the wrold".to_owned(), vec![4..9]));
        assert_eq!(shown(&text("the wrold"), None), (None, true));
        assert_eq!(shown(&[], Some(&[4..9])), (kept.clone(), takes_marks));
        assert_eq!(shown(&[], Some(&[4..9])), (kept.clone(), false));
        assert_eq!(shown(&[], None), (kept.clone(), false));
        assert_eq!(shown(&text("the world"), None), (None, true));
        assert_eq!(shown(&text("the wrold"), None), (None, true));
        assert_eq!(shown(&[], Some(&[4..9])), (kept, takes_marks));
        assert_eq!(shown(&[], Some(&[])), (None, takes_marks));
        assert_eq!(shown(&[], Some(&[])), (None, false));
    }
}

#[test]
fn keys_and_text_reach_the_focused_field() {
    use loom_runtime::controls::{
        batch::{Input, TimedInput},
        input_keys::System,
        typing::{Rows, Segmented, Typed},
    };
    let hex = include_str!("fixtures/field-suffix.txt").trim_end();
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let mut surface = surface();
    surface.now = 1.;
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
    let view = page.snapshot().unwrap();
    let instance = view.session.instances().iter().position(|i| i.kind == 9).unwrap() as u32;
    let started = view.layout.content(view.session, instance).unwrap().0;
    page.step_inputs(
        &[],
        &[TimedInput { time: surface.now, event: Input::Focus(Some(instance)) }],
        surface,
        &mut host,
        |_, _, _| unreachable!(),
    )
    .unwrap();
    let rules = Segmented { words: |_| vec![], clusters: |text| {
        let mut ends: Vec<usize> = text.char_indices().skip(1).map(|c| c.0).collect();
        ends.push(text.len());
        ends
    } };
    let rows = Rows::default();
    let key = |code| Typed::Key { code, letter: None, flags: 0 };
    for (input, text, caret) in [
        (Typed::Text("é"), format!("{started}é"), 1),
        (Typed::Text("Я"), format!("{started}éЯ"), 2),
        (key(123), format!("{started}éЯ"), 1),
        (key(51), format!("{started}Я"), 0),
        (Typed::Marked { text: "ni", start: 2, end: 2 }, format!("{started}niЯ"), 2),
        (Typed::Text("你"), format!("{started}你Я"), 1),
    ] {
        let outcome = page.type_into(input, &rules, &rows, System::Linux, surface, &mut host).unwrap();
        assert!(outcome.handled, "{input:?}");
        let view = page.snapshot().unwrap();
        assert_eq!(view.layout.content(view.session, instance).unwrap().0, text, "{input:?}");
        let edit = &view.layout.active_field(instance).unwrap().edit;
        assert_eq!(edit.caret(), started.encode_utf16().count() + caret, "{input:?}");
    }
    let mut press = |code| {
        let outcome = page.type_into(key(code), &rules, &rows, System::Linux, surface, &mut host).unwrap();
        let caret = page.snapshot().unwrap().layout.active_field(instance).is_some();
        (outcome.handled, outcome.returned, outcome.left, caret)
    };
    assert_eq!(press(36), (true, true, false, true));
    assert_eq!(press(53), (true, false, true, false));
    assert_eq!(press(123), (false, false, false, false));
}

#[test]
fn a_press_starts_the_blinking_again_and_a_window_behind_shows_no_caret() {
    use loom_runtime::{
        controls::{
            characters::AsciiCharacters,
            field_display::Blink,
            field_drag::{FieldHold, FieldRoom},
            field_geometry::Placement,
            input_keys::System,
            keyboard::COMMAND,
            typing::{Rows, Typed},
        },
        model::Frame,
    };
    let hex = include_str!("fixtures/field-suffix.txt").trim_end();
    let data: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let mut host = Host::default();
    let at = |now, inactive| Surface { now, inactive, ..surface() };
    let mut page = Page::open_bytes(&data, Trust::App, &[], &[], at(1., false), &mut host).unwrap();
    let area = Frame { x: 0., y: 0., width: 100., height: 28. };
    let placement = Placement { area, clip: area, left: 0., top: 6., hang: 0., text_width: 300., overflow: 0. };
    let room = Some(FieldRoom { view: [24., 0.], asked: None, placement });
    let mut look = |page: &mut Page<'_>, input, surface| {
        assert!(page.type_into(input, &AsciiCharacters, &Rows::default(), System::Linux, surface, &mut host).unwrap().handled);
        page.step(&[], &[], surface, &mut host).unwrap();
        let view = page.snapshot().unwrap();
        let field = view.layout.focused_field().unwrap().1;
        (field.blink == Blink::new(surface.now), field.key_window, field.hold, field.edit.selection())
    };
    let end = look(&mut page, Typed::Focus(Some(0), None), at(1., false)).3.end;
    let identity = page.focused_identity();
    let click = Typed::Caret { offset: 0, clicks: 1 };
    let held = |now| FieldHold { view: Some([24., 0.]), pressed: Some(now) };
    page.press_field(room, None, true, 2.);
    assert_eq!(look(&mut page, click, at(2., false)), (true, true, FieldHold { view: None, ..held(2.) }, 0..0));
    assert_eq!(look(&mut page, click, at(2.2, false)), (false, true, FieldHold { view: None, ..held(2.) }, 0..0));
    page.press_field(room, identity, true, 3.);
    assert_eq!(look(&mut page, click, at(3., false)), (true, true, held(3.), 0..0));
    assert_eq!(look(&mut page, Typed::Reach(end), at(3.2, false)), (false, true, held(3.), 0..end));
    let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
    assert_eq!(look(&mut page, copy, at(3.3, false)), (false, true, held(3.), 0..end));
    assert_eq!(look(&mut page, Typed::Reach(end), at(4., true)), (true, false, held(3.), 0..end));
    assert_eq!(look(&mut page, Typed::Reach(end), at(5., true)), (false, false, held(3.), 0..end));
    assert_eq!(look(&mut page, Typed::Reach(end), at(6., false)), (true, true, held(3.), 0..end));
    assert_eq!(look(&mut page, Typed::Text("a"), at(7., false)), (true, true, FieldHold::default(), 1..1));
}

#[test]
fn tab_and_backtab_select_the_text_to_replace_even_in_a_single_field() {
    use loom_runtime::controls::{
        batch::{Input, TimedInput},
        characters::AsciiCharacters,
        input_keys::System,
        keyboard::COMMAND,
        typing::{Rows, Typed},
    };
    let pair = concat!(
        "4c4f4f4d0400070005666972737403416461046c617374084c6f76656c616365054669727374044c617374",
        "000201050203050400000003090004210005052502000a000390030b00034800090004210005062502010a",
        "000390030b000348000000000200010200000700",
    );
    let single = include_str!("fixtures/field-lines.txt").trim_end();
    for system in [System::Linux, System::Windows] {
        for (hex, [next, previous]) in [(pair, ["Lovelace", "Ada"]), (single, ["Ada", "By"])] {
            let data: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let mut host = Host::default();
            let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface(), &mut host).unwrap();
            let type_into = |page: &mut Page<'_>, host: &mut Host, input| {
                let out = page.type_into(input, &AsciiCharacters, &Rows::default(), system, surface(), host).unwrap();
                assert!(out.handled, "{input:?}");
                out
            };
            type_into(&mut page, &mut host, Typed::Focus(Some(0), None));
            if hex == single {
                type_into(&mut page, &mut host, Typed::Text("Ada"));
            }
            type_into(&mut page, &mut host, Typed::Caret { offset: 1, clicks: 1 });
            let steps = [(true, next, ["B", "y"], "By"), (false, previous, ["E", "l"], "El")];
            for (forward, expected, letters, result) in steps {
                let tab = TimedInput { time: 0., event: Input::Traverse { forward } };
                let (view, _) = page.step_inputs(&[], &[tab], surface(), &mut host, |_, _, _| unreachable!()).unwrap();
                let (instance, edit) = (0..view.session.instances().len() as u32)
                    .find_map(|id| view.layout.active_field(id).map(|field| (id, &field.edit)))
                    .unwrap();
                assert_eq!(edit.text(), expected);
                assert_eq!(edit.selection(), 0..expected.len(), "{system:?}, {forward}, {expected}");
                let copy = Typed::Key { code: 8, letter: Some("c"), flags: COMMAND };
                assert_eq!(type_into(&mut page, &mut host, copy).copied.as_deref(), Some(expected));
                for letter in letters {
                    type_into(&mut page, &mut host, Typed::Text(letter));
                }
                let view = page.snapshot().unwrap();
                assert_eq!(view.layout.content(view.session, instance).unwrap().0, result);
                assert_eq!(view.layout.active_field(instance).unwrap().edit.selection(), 2..2);
            }
            let undo = Typed::Key { code: 6, letter: Some("z"), flags: COMMAND };
            let restored = type_into(&mut page, &mut host, undo).stored.unwrap();
            assert_eq!(restored.1, previous);
        }
    }
}
