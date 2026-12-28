#![forbid(unsafe_code)]
use loom_runtime::{
    binary::DecodeProfile,
    display::{Display, Effect, Grid, Scene, Stage, Step},
    document::decode,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        tree::Kind,
    },
    model::Trust,
    page::hosted::HostedExit,
    session::{Event, Session},
};

struct Host;

impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn conditional_page() -> Vec<u8> {
    let hex = "4c4f4f4d040007000776697369626c6504626c7565037265643b67726f7740302e352f312f6c696e6561722b626c7572382b78347c736872696e6b40302e32352f312f6c696e6561722b62656c6f772b626c7572360473686f770468696465000101010003010100010002010001020100000101000002051100030a0003100b00031011000502001100040a0003400b00032011000503330005040013000001010f000126010001020000000200030402050000060001000700";
    bytes(hex)
}

#[test]
fn inserted_element_moves_in_the_scene_and_the_retained_display() {
    let bytes = conditional_page();
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let viewport = Size {
        width: 100.,
        height: 100.,
    };
    let mut list = Display::default();
    page.show(&mut session, &mut Host, viewport).unwrap();
    page.scene_at(Stage::at(0.), viewport, Grid::default(), &mut scene);
    session.step(&[Event::Handler("show", &[])]).unwrap();
    page.show(&mut session, &mut Host, viewport).unwrap();
    for t in [1., 1.5, 2.] {
        assert!(page.scene_at(Stage::at(t), viewport, Grid::default(), &mut scene));
        page.display(viewport, Grid::default(), &mut list);
        let mut retained = Scene::default();
        assert!(page.display_scene(&list, &mut retained));
        assert_eq!(scene.commands, retained.commands);
        let fills = scene
            .commands
            .iter()
            .filter(|c| matches!(c.step, Step::Fill { .. }))
            .count();
        assert_eq!(fills, if t == 1. { 1 } else { 2 });
        if t == 1.5 {
            for effect in [Effect::Opacity(0.5), Effect::Blur(4.)] {
                assert!(
                    scene
                        .commands
                        .iter()
                        .any(|c| matches!(c.step,Step::Group{effect:e,..} if e==effect)),
                    "{effect:?}"
                );
            }
            assert!(
                scene
                    .commands
                    .iter()
                    .any(|c| matches!(c.step,Step::Group{effect:Effect::Transform(m),..} if m.a==0.75 && m.d==0.75))
            );
        }
    }
    assert!(!page.scene_at(Stage::at(3.), viewport, Grid::default(), &mut scene));
    let painted = scene
        .commands
        .iter()
        .find(|c| matches!(c.step, Step::Fill {shell,..} if shell.frame.width==32.))
        .unwrap();
    let instance = painted.instance as usize;
    assert!(page.departure(usize::MAX, instance, 1.).is_none());
    let part = page.departure(instance, instance, 0.).unwrap();
    let id = part.element.0;
    assert_eq!(part.element, part.owner);
    let mut hosted = loom_runtime::page::hosted::HostedExit::start(
        page.departure(instance, instance, 0.).unwrap(), "resource", 3.,
    ).unwrap();
    assert_eq!(hosted.id(), id);
    let retained = part.retain(painted.step, 3.).unwrap();
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, viewport).unwrap();
    assert!(session.instances().iter().all(|i| i.identity.0 != id));
    page.scene_at(Stage::at(3.5), viewport, Grid::default(), &mut scene);
    let [exit] = scene.exits.samples.as_slice() else { panic!("expected a single departing group") };
    assert_eq!(exit.before, Some(0));
    assert_eq!(exit.id, id);
    assert_eq!((exit.pose.opacity, exit.pose.scale, exit.pose.blur_radius), (1., 1., 0.));
    assert!(scene.wake.is_some());
    page.scene_at(Stage::at(4.), viewport, Grid::default(), &mut scene);
    let [exit] = scene.exits.samples.as_slice() else { panic!("expected the same departing group") };
    assert_eq!((exit.pose.opacity, exit.pose.scale, exit.pose.blur_radius), (0.5, 0.625, 3.));
    page.scene_at(Stage::at(4.5), viewport, Grid::default(), &mut scene);
    assert!(scene.exits.samples.is_empty());
    let mut retiring = loom_motion::retiring::Retiring::default();
    retiring.keep(
        loom_motion::exit_order::Leaving {
            element: id,
            followers: loom_motion::exit_order::Followers::from(Default::default(), 0),
            moved: false,
            lifted: vec![],
        },
        retained,
    );
    assert!(retiring.begin(3.5, &[], false, |_| 0., |_| unreachable!()));
    let mut visited = false;
    retiring.draw(3.5, &[], |draw| {
        if let loom_motion::retiring::Draw::Retired { element, visual, pose } = draw {
            assert_eq!(element, id);
            assert!(matches!(visual,Step::Fill{shell,..} if shell.frame.width==32.));
            assert_eq!((pose.opacity, pose.scale, pose.blur_radius), (0.5, 0.625, 3.));
            visited = true;
        }
    });
    assert!(visited);
    let mut sampled = false;
    assert!(hosted.sample(3.5, |resource, pose| {
        assert_eq!(*resource, "resource");
        assert_eq!((pose.opacity, pose.scale), (0.5, 0.625));
        sampled = true;
    }));
    assert!(sampled);
    assert!(!hosted.sample(4., |_, _| unreachable!()));
    assert!(!retiring.begin(4., &[], false, |_| 0., |_| unreachable!()));
}

#[test]
fn swiping_writes_only_changed_properties_and_ignores_a_stale_timer() {
    use loom_motion::{
        Point, Size, SwipeLayout, SwipeMetrics, SwipeMotion,
        swipe_scene::{Change, Scene},
    };
    use loom_runtime::controls::{
        swipe::Run,
        swipe_drawing::{Frame, Render, SwipeDrawing, Wake},
    };
    let layout = SwipeLayout {
        metrics: SwipeMetrics::new(64., false, 1., 14.),
        buttons: vec![],
        direction: 1.,
        size: Size {
            width: 200.,
            height: 64.,
        },
        scale: 1.,
    };
    let scene = Scene {
        layout: &layout,
        row: true,
        surface: true,
        strip_follows: false,
        surface_follows: false,
        origin: Point::default(),
    };
    let mut run = Run::new(1., 0., SwipeMotion::default());
    let mut draw = SwipeDrawing::default();
    let frame = || Frame {
        now: 0.,
        row_translation: 0.,
        icons: &[],
        playing: &[],
    };
    assert_eq!(draw.render(&mut run, 0.), Render::Now);
    let mut writes = 0;
    draw.draw(
        &mut run,
        &scene,
        frame(),
        |cmd| {
            if matches!(cmd, Change::Set(..)) {
                writes += 1
            }
        },
        |_, _, _| {},
    );
    assert_eq!(writes, 5);
    draw.draw(
        &mut run,
        &scene,
        frame(),
        |_| panic!("unchanged swipe was emitted"),
        |_, _, _| {},
    );
    run.begin();
    let Render::Drag { deadline } = draw.render(&mut run, 1.) else {
        panic!("missing idle deadline")
    };
    assert_eq!(draw.wake(&mut run, 1., true), Wake::In(deadline - 1.));
    assert_eq!(draw.wake(&mut run, deadline, true), Wake::Draw(run.time));
    assert_eq!(draw.wake(&mut run, deadline, false), Wake::Ignore);
}

impl loom_runtime::access::AccessHost for Host {}

#[test]
fn live_page_ticks_drive_both_presenters_and_stop_at_rest() {
    use loom_runtime::page::{Page, Surface};
    let bytes = conditional_page();
    let mut surface = Surface { viewport: Size { width: 100., height: 100. }, ..Surface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let start = page.step(&[Event::Handler("show", &[])], &[], surface, &mut Host).unwrap();
    assert!(start.moves_on);
    assert_eq!(start.display.flight_groups()[0].opacity, 0.);
    surface.now = 0.5;
    let middle = page.step(&[], &[], surface, &mut Host).unwrap();
    let groups = middle.display.flight_groups();
    assert_eq!(groups.len(), 1);
    assert_eq!((groups[0].count, groups[0].opacity, groups[0].blur), (1, 0.5, 4.));
    let mut mac = Scene::default();
    assert!(middle.layout.display_scene(middle.display, &mut mac));
    assert!(mac.commands.iter().any(|c| matches!(c.step, Step::Group { effect: Effect::Opacity(a), .. } if a == groups[0].opacity)));
    surface.now = 2.;
    let end = page.step(&[], &[], surface, &mut Host).unwrap();
    assert!(!end.moves_on);
    assert!(end.display.flight_groups().is_empty());
    let revision = end.revision;
    surface.now = 3.;
    assert_eq!(page.step(&[], &[], surface, &mut Host).unwrap().revision, revision);
}

#[test]
fn row_wheel_moves_the_live_surface_and_draws_its_reveal_strip() {
    use loom_runtime::{page::{Page,Surface}, controls::{Point,batch::{Input,TimedInput},wheel::Phase}};
    let bytes = [76,79,79,77,6,0,10,0,6,99,104,111,115,101,110,7,35,102,102,48,48,48,48,3,114,111,119,7,108,101,97,100,105,110,103,5,99,111,108,111,114,2,105,100,5,116,105,116,108,101,7,35,48,48,102,102,48,48,4,114,101,97,100,2,1,4,3,5,6,7,0,1,1,5,0,0,1,1,2,0,1,1,0,0,0,1,17,0,6,17,0,5,2,10,0,3,200,1,11,0,3,80,48,0,5,3,138,3,0,137,0,8,0,6,1,8,1,5,8,5,9,5,0,0,0,0,0,7,0,0];
    let surface = Surface {viewport: Size {width:100.,height:40.}, ..Surface::default()};
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
    let wheel = |time, phase, dx| TimedInput { time, event:Input::Wheel {point:Point{x:8.,y:12.}, dx,dy:0.,phase,
        momentum:Phase::None, modifiers:0,precise:true,inverted:true} };
    let inputs = [wheel(0.,Phase::Began,0.),wheel(0.01,Phase::Changed,62.),wheel(0.02,Phase::Changed,8.)];
    page.step_inputs(&[], &inputs,Surface{now:0.02,..surface},&mut Host,|_,_,_|unreachable!()).unwrap();
    let shot=page.step(&[],&[],Surface{now:0.12,..surface},&mut Host).unwrap();
    assert!(shot.display.flight_groups().iter().any(|group|group.transform.tx>0.));
    let green = |c:[f64;4]| c[1]>0.9 && c[0]<0.1 && c[3]>0.;
    assert!(shot.display.ops.iter().any(|op| matches!(op,loom_runtime::display::Op::Fill{color,..} if green(*color))), "{:?}",shot.display.ops);
    let mut mac=Scene::default();assert!(shot.layout.display_scene(shot.display,&mut mac));
    assert!(mac.commands.iter().any(|c|matches!(c.step,Step::Fill{color,..} if green(color))));
}

#[test]
fn bound_slider_draws_track_fill_shadow_and_knob() {
    let bytes = include_bytes!("../../../Tests/Fixtures/format/format.v8.loomb");
    let mut session = Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let viewport = Size { width: 400., height: 700. };
    page.show(&mut session, &mut Host, viewport).unwrap();
    for backing in [1., 2.] {
        let mut display = Display::default();
        page.display_at(Stage::at(0.), viewport, Grid { backing, factor: 1. }, &mut display);
        let commands = &display.drawing().unwrap().commands;
        let group = commands.windows(4).find(|c| matches!(c[2].step, Step::Shadow { .. })).unwrap();
        let Step::Fill { shell: track, .. } = group[0].step else { panic!() };
        let Step::Fill { shell: filled, .. } = group[1].step else { panic!() };
        let Step::Shadow { shell: shadow, offset, radius, color } = group[2].step else { panic!() };
        let Step::Fill { shell: knob, color: disc } = group[3].step else { panic!() };
        assert_eq!(track.frame.height, 4.);
        assert_eq!(filled.frame.width, track.frame.width * 0.3);
        assert_eq!(filled.frame.x, track.frame.x);
        assert_eq!(knob.frame.x + knob.frame.width / 2., filled.frame.x + filled.frame.width);
        assert_eq!(shadow, knob);
        assert_eq!((offset, radius, color), ([0., 1.], 2., [0., 0., 0., 0.25]));
        assert_eq!(disc, [1.; 4]);
    }
}

#[test]
fn an_exit_stays_with_its_surviving_clip() {
    use loom_runtime::model::{Property, PropertyValue, TableRange, Value};
    let bytes = conditional_page();
    let mut doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let root = &mut doc.tree.nodes[doc.root.0 as usize];
    let mut props = root.properties.slice(&doc.tree.properties).unwrap().to_vec();
    props.push(Property { key: 42, value: PropertyValue::Constant(Value::Bool(true)) });
    root.properties = TableRange { start: doc.tree.properties.len() as u32, count: props.len() as u32 };
    doc.tree.properties.extend(props);
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let size = Size { width: 100., height: 100. };
    session.step(&[Event::Handler("show", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    let parent = page.root();
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    assert!(scene.exits.sources.iter().any(|source| source.scope != 0));
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
    assert_eq!(scene.exits.samples.len(), 1);
    assert_eq!(scene.exits.samples[0].host, Some(parent));
    page.scene_at(Stage::at(2.), size, Grid::default(), &mut scene);
    assert!(scene.exits.samples.is_empty());
}

#[test]
fn an_emptied_clip_stays_until_its_last_exit_ends() {
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::model::{Property, PropertyValue, TableRange, Value};
    let bytes = conditional_page();
    let mut doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let children = doc.tree.nodes[doc.root.0 as usize].children.slice(&doc.tree.children).unwrap();
    let shown = children.iter().position(|id| doc.tree.nodes[id.0 as usize].kind == Kind::Conditional as u8).unwrap();
    let root = &mut doc.tree.nodes[doc.root.0 as usize];
    root.children = TableRange { start: root.children.start + shown as u32, count: 1 };
    let mut props = root.properties.slice(&doc.tree.properties).unwrap().to_vec();
    props.push(Property { key: 42, value: PropertyValue::Constant(Value::Bool(true)) });
    root.properties = TableRange { start: doc.tree.properties.len() as u32, count: props.len() as u32 };
    doc.tree.properties.extend(props);
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let size = Size { width: 100., height: 100. };
    session.step(&[Event::Handler("show", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    let parent = page.root();
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
    assert_eq!(scene.exits.samples.len(), 1);
    for time in [1.1, 1.2] {
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        assert_eq!(scene.exits.samples[0].host, Some(parent));
        let [clip] = scene.commands.as_slice() else { panic!("expected the emptied clip") };
        assert!(matches!(clip.step, Step::Group { effect: Effect::Clip(_), end: 1 }));
    }
    page.scene_at(Stage::at(2.), size, Grid::default(), &mut scene);
    assert!(scene.exits.samples.is_empty());
    session.step(&[Event::Handler("show", &[])]).unwrap();
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(3.), size, Grid::default(), &mut scene);
    assert!(scene.commands.is_empty());
}

#[test]
fn a_removed_container_does_not_leave_its_badge_in_a_surviving_ancestor() {
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::model::{Node, NodeId, TableRange};
    let bytes = conditional_page();
    let mut doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let tree = &mut doc.tree;
    let badge = tree.nodes.iter().position(|n| {
        n.properties.slice(&tree.properties).unwrap().iter().any(|p| p.key == 51)
    }).unwrap();
    let child = NodeId(tree.nodes.len() as u32);
    tree.nodes.push(tree.nodes[badge]);
    tree.nodes[badge] = Node {
        kind: Kind::ZStack as u8,
        locals: 0,
        properties: TableRange { start: 0, count: 0 },
        children: TableRange { start: tree.children.len() as u32, count: 1 },
    };
    tree.children.push(child);
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let size = Size { width: 100., height: 100. };
    session.step(&[Event::Handler("show", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    assert_eq!(scene.exits.sources.len(), 1);
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
    assert!(scene.exits.samples.is_empty());
}

#[test]
fn a_leaving_child_moves_with_its_recentered_container() {
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::model::{Node, NodeId, TableRange};
    let bytes = conditional_page();
    let mut doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
    let inner = doc.root;
    let outer = NodeId(doc.tree.nodes.len() as u32);
    doc.tree.nodes.push(Node {
        kind: Kind::ZStack as u8,
        locals: 0,
        properties: TableRange { start: 0, count: 0 },
        children: TableRange { start: doc.tree.children.len() as u32, count: 1 },
    });
    doc.tree.children.push(inner);
    doc.root = outer;
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let size = Size { width: 100., height: 100. };
    session.step(&[Event::Handler("show", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    let container = page.layout.tree.children(page.root())[0];
    let before = page.layout.tree.n(container).frame;
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    let after = page.layout.tree.n(container).frame;
    assert_ne!((before.x, before.y), (after.x, after.y));
    page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
    let [sample] = scene.exits.samples.as_slice() else {
        panic!("expected one leaving sample");
    };
    assert_eq!(sample.pose.offset.x, after.x - before.x);
    assert_eq!(sample.pose.offset.y, after.y - before.y);
}

#[test]
fn the_map_of_a_bending_backdrop_is_not_drawn() {
    let page_bytes = bytes("4c4f4f4d06000500072338303830666607233030666630300c646973706c6163656d656e74086d6174657269616c010203040000000000021100030a0003780b00037811000501000200041100050257000800032805030a0003a0010b0003a0010100010000070000");
    let mut session = Session::open(decode(&page_bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let viewport = Size { width: 100., height: 100. };
    page.show(&mut session, &mut Host, viewport).unwrap();
    page.scene_at(Stage::at(0.), viewport, Grid::default(), &mut scene);
    let fills: Vec<_> = scene
        .commands
        .iter()
        .filter_map(|c| match c.step {
            Step::Fill { shell, .. } => Some(shell.frame.width),
            _ => None,
        })
        .collect();
    assert_eq!(fills, [100.]);
}

#[test]
fn resetting_a_strip_does_not_move_its_leaving_child() {
    let source = bytes("4c4f4f4d060008000776697369626c65072366663030303003656e642667726f7740302e352f312f6c696e6561727c736872696e6b40302e32352f312f6c696e6561720663656e7465720468696465137374727563747572616c416e696d6174696f6e0101070001010200020101000100010101000001070500020a0003280b000320000200040a0003180b000320110005023000050300010002010003003300050402000113000001020f000126010001030100010100030001041e0004000005033c0005050a0003300b00032001050601060000000800049a9999999999c93f00");
    let doc = decode(&source, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(doc, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let size = Size { width: 24., height: 16. };
    page.show(&mut session, &mut Host, size).unwrap();
    let strip = page.root();
    assert_eq!(page.layout.own_scroll(strip).offset.x, 8.);
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    assert_eq!(page.layout.own_scroll(strip).offset.x, 0.);
    for time in [0., 0.1] {
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        let [sample] = scene.exits.samples.as_slice() else {
            panic!("expected one leaving sample");
        };
        assert_eq!(sample.pose.offset.x, 0.);
    }
}

#[test]
fn an_ordinary_scroll_moves_a_leaving_row_but_a_carried_scroll_does_not() {
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::model::{Node, NodeId, TableRange};
    let bytes = conditional_page();
    for (duration, expected) in [(0., 8.), (0.2, 0.)] {
        let mut doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
        doc.tree.nodes[doc.root.0 as usize].kind = Kind::List as u8;
        let root = NodeId(doc.tree.nodes.len() as u32);
        doc.tree.nodes.push(Node {
            kind: Kind::Scroll as u8,
            locals: 0,
            properties: TableRange { start: 0, count: 0 },
            children: TableRange { start: doc.tree.children.len() as u32, count: 1 },
        });
        doc.tree.children.push(doc.root);
        doc.root = root;
        let mut session = Session::open(doc, Trust::App).unwrap();
        let mut page = PageLayout::default();
        let mut scene = Scene::default();
        let size = Size { width: 40., height: 16. };
        session.step(&[Event::Handler("show", &[])]).unwrap();
        page.show(&mut session, &mut Host, size).unwrap();
        page.structural_animation = duration;
        let list = page.root();
        page.layout.own_scroll(list).offset.y = 8.;
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        session.step(&[Event::Handler("hide", &[])]).unwrap();
        page.show(&mut session, &mut Host, size).unwrap();
        assert_eq!(page.layout.own_scroll(list).offset.y, 0.);
        page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
        let [sample] = scene.exits.samples.as_slice() else {
            panic!("expected one leaving row");
        };
        assert_eq!(sample.pose.offset.y, expected);
    }
}

#[test]
fn without_an_animation_only_a_list_held_in_place_carries_its_leaving_row() {
    let bytes = bytes(include_str!("fixtures/carried-exits.txt").trim_end());
    let size = Size { width: 40., height: 120. };
    for (low, start, change, end, shift) in [
        (false, 200., "before", 240., 0.),
        (true, 240., "before", 280., -40.),
        (true, 240., "after", 280., -40.),
    ] {
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let mut scene = Scene::default();
        if low {
            session.step(&[Event::Handler("lower", &[])]).unwrap();
        }
        page.show(&mut session, &mut Host, size).unwrap();
        let list = page.root();
        if !low {
            page.layout.own_scroll(list).offset.y = 200.;
            page.show(&mut session, &mut Host, size).unwrap();
        }
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        session.step(&[Event::Handler("leave", &[])]).unwrap();
        page.show(&mut session, &mut Host, size).unwrap();
        page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
        let before = scene.exits.samples[0].pose.offset.y;
        assert_eq!(page.layout.own_scroll(list).offset.y, start);
        session.step(&[Event::Handler(change, &[])]).unwrap();
        page.show(&mut session, &mut Host, size).unwrap();
        page.scene_at(Stage::at(1.1), size, Grid::default(), &mut scene);
        assert_eq!(page.layout.own_scroll(list).offset.y, end);
        let [sample] = scene.exits.samples.as_slice() else {
            panic!("expected one leaving row");
        };
        assert_eq!(sample.pose.offset.y - before, shift, "{change}");
    }
}

#[test]
fn a_reveal_carries_an_exit_through_a_plain_stack_but_not_its_own_layer() {
    use loom_runtime::layout::tree::Kind;
    use loom_runtime::model::{Property, PropertyValue, TableRange, Value};
    let source = bytes("4c4f4f4d06000a00066265666f7265036f6c6403656e640723666630303030072330306666303032736f667447726f7740302e342f302e342f737072696e677c736f6674536872696e6b40302e342f302e31382f65617365496e0663656e746572077265706c616365137374727563747572616c416e696d6174696f6e010109000101020003050100080400050207050005030101000100010101000002080200040a0003280b00032011000504300005020013000001000500020a0003b4060b000320000200050a0003300b000320110005053000050333000506001300000202030f00012601010201040100010100030001051e00040001003c0005070a0003300b00032001060701080000000800049a9999999999c93f00");
    for (painted, shift) in [(false, 410.), (true, 0.)] {
        let mut doc = decode(&source, DecodeProfile::Bundled).unwrap();
        if painted {
            let stack = doc.tree.nodes.iter_mut().find(|n| n.kind == Kind::HStack as u8).unwrap();
            let mut props = stack.properties.slice(&doc.tree.properties).unwrap().to_vec();
            props.push(Property { key: 42, value: PropertyValue::Constant(Value::Bool(true)) });
            stack.properties = TableRange { start: doc.tree.properties.len() as u32, count: props.len() as u32 };
            doc.tree.properties.extend(props);
        }
        let mut session = Session::open(doc, Trust::App).unwrap();
        let mut page = PageLayout::default();
        let mut scene = Scene::default();
        let size = Size { width: 24., height: 16. };
        page.show(&mut session, &mut Host, size).unwrap();
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        session.step(&[Event::Handler("replace", &[])]).unwrap();
        page.show(&mut session, &mut Host, size).unwrap();
        let strip = page.root();
        assert_eq!(page.layout.own_scroll(strip).offset.x, 410.);
        page.layout.own_scroll(strip).offset.x = 0.;
        page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
        let [sample] = scene.exits.samples.as_slice() else {
            panic!("expected one leaving child");
        };
        assert_eq!(sample.pose.offset.x, shift);
    }
}

#[test]
fn a_leaving_element_fades_in_the_time_of_its_update_and_else_in_that_of_the_structure() {
    let bytes = bytes("4c4f4f4d060007000573686f776e072366663838303004736c6f7705717569636b05706c61696e137374727563747572616c416e696d6174696f6e010106000101020002010100010001030106a00601000001010664010000010100000104110003110005020a0003280b0003140013000001000f0001260100010102000001020303030000040001050002000800049a9999999999c93f00");
    let size = Size { width: 40., height: 40. };
    for (handler, duration) in [("slow", 0.8), ("quick", 0.1), ("plain", 0.2)] {
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        let mut scene = Scene::default();
        page.show(&mut session, &mut Host, size).unwrap();
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        session.step(&[Event::Handler(handler, &[])]).unwrap();
        page.show(&mut session, &mut Host, size).unwrap();
        let opacities = [0., 0.5, 0.99, 1.01].map(|part| {
            page.scene_at(Stage::at(1. + part * duration), size, Grid::default(), &mut scene);
            scene.exits.samples.first().map(|exit| (exit.pose.opacity * 100.).round())
        });
        assert_eq!(opacities, [Some(100.), Some(50.), Some(1.), None], "{handler}");
    }
}

#[test]
fn a_view_and_a_picture_fade_in_the_time_of_the_structure_on_a_page_without_animations() {
    let bytes = bytes("4c4f4f4d060007000573686f776e0723666638383030046661646501610468696465137374727563747572616c416e696d6174696f6e010106000101020002010100010001010100000105110004110005020a0003500b00032833000503001700031d0005040a0003500b000328001300000200010f000126010001020000010100030001030401050000000800049a9999999999c93f00");
    let size = Size { width: 40., height: 40. };
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    let picture = scene.commands.iter().find(|c| matches!(c.step, Step::Control { kind: Kind::Media, .. })).unwrap();
    let picture = page.media_departure(picture.instance as usize);
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    page.show(&mut session, &mut Host, size).unwrap();
    page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
    let mut picture = picture.and_then(|(departure, _)| HostedExit::start(departure.during(&page), (), 1.));
    let opacities = [0., 0.5, 0.99, 1.01].map(|part| {
        let now = 1. + part * 0.2;
        page.scene_at(Stage::at(now), size, Grid::default(), &mut scene);
        let view = scene.exits.samples.first().map(|exit| exit.pose.opacity);
        let mut shown = None;
        if let Some(picture) = &mut picture {
            picture.sample(now, |_, pose| shown = Some(pose.opacity));
        }
        [view, shown].map(|opacity| opacity.map(|opacity| (opacity * 100.).round()))
    });
    assert_eq!(opacities, [[Some(100.); 2], [Some(50.); 2], [Some(1.); 2], [None; 2]]);
}

#[test]
fn a_leaving_row_keeps_its_place_while_its_list_gets_shorter() {
    let bytes = bytes("4c4f4f4d04000a00046f70656e04726f7773072363633333333307233333373763630723333363633737072366663838303004666f6c64056669727374067365636f6e6400020102020604030203040306030800070101000101010102000f020000030606050806000503070f020000030406040003000605080e000504070f000505010001040003020003040003080b03020003020b01030106e807020000040001050106e807010001050106e8070100010609110003110005060a0003280b0003140013000001000f000126010001011100031101030a0003280b000314001000022701012801020103000001010003000104000001010003000202050c00020a0003280b00032801060000010100030001070803070000080001090002000700");
    let size = Size { width: 20., height: 20. };
    let places = |handlers: &[&str]| -> Vec<f64> {
        let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        page.show(&mut session, &mut Host, size).unwrap();
        let list = (0..).find(|&e| page.layout.tree.n(e).kind == Kind::Scroll).unwrap();
        page.layout.own_scroll(list).offset.y = 30.;
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        let mut row = None;
        let place = |(handler, time): (&&str, f64)| {
            session.step(&[Event::Handler(handler, &[])]).unwrap();
            page.show(&mut session, &mut Host, size).unwrap();
            page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
            let samples = &scene.exits.samples;
            let id = *row.get_or_insert(samples[0].id);
            let sample = samples.iter().find(|sample| sample.id == id).unwrap();
            sample.frame.y + sample.pose.offset.y
        };
        handlers.iter().zip([0., 0.5]).map(place).collect()
    };
    assert_eq!(places(&["first", "second"]), [0., 0.]);
    assert_eq!(places(&["fold"]), [-10.]);
}

#[test]
fn two_rows_keep_fading_through_two_scroll_clamps() {
    let bytes = bytes("4c4f4f4d0400070004726f7773072366663030303007233030666630300723303030303030056669727374067365636f6e6400010106060302030403060308030a030c00050101000102000d020000030a06050806000502070d020000030c0605080c000503070d000504050003020003040003060003080b04030003060003080b02020106e807010000030106e80701000004051100031101020a0003280b0003140010000227010028010101000000010100030001010c00030a0003280b0003281100050401020000010100030001030402050000060001000700");
    let size = Size { width: 20., height: 20. };
    let mut session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    page.show(&mut session, &mut Host, size).unwrap();
    let scroll = (0..).find(|&e| page.layout.tree.n(e).kind == Kind::Scroll).unwrap();
    page.layout.own_scroll(scroll).offset.y = 40.;
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);

    let mut rows = Vec::new();
    for (time, handler, offset, opacity) in [
        (0., Some("first"), 20., 1.),
        (0.125, None, 20., 0.875),
        (0.125, Some("second"), 0., 0.875),
        (0.25, None, 0., 0.75),
        (0.5, None, 0., 0.5),
        (0.75, None, 0., 0.25),
    ] {
        if let Some(handler) = handler {
            session.step(&[Event::Handler(handler, &[])]).unwrap();
            page.show(&mut session, &mut Host, size).unwrap();
        }
        assert_eq!(page.layout.own_scroll(scroll).offset.y, offset);
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        let samples = &scene.exits.samples;
        if rows.is_empty() {
            rows = samples.iter().map(|sample| (sample.frame.y, sample.id)).collect();
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(rows.iter().map(|row| row.0).collect::<Vec<_>>(), [0., 10.]);
        }
        for &(y, id) in &rows {
            let sample = samples.iter().find(|sample| sample.id == id).unwrap();
            assert_eq!(sample.frame.y + sample.pose.offset.y, y, "position at {time}");
            assert_eq!(sample.pose.opacity, opacity, "opacity at {time}");
        }
    }
    page.scene_at(Stage::at(1.05), size, Grid::default(), &mut scene);
    assert!(scene.exits.samples.is_empty());
}
