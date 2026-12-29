#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{Display, Effect, Grid, Scene, Shown, Stage, Step};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::style::flag;
use loom_runtime::layout::tree::{Kind, NIL};
use loom_runtime::model::{Frame, SlotId, Trust};
use loom_runtime::session::{Event, Input, Session};
use std::collections::BTreeMap;

const VIEWPORT: Size = Size { width: 300.0, height: 400.0 };

struct Cells;

impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.encode_utf16().count() as f64 * 8.0;
        TextAnswer { size: Size { width, height: 16.0 }, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

fn bytes(hex: &str) -> Vec<u8> {
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

type Values = BTreeMap<char, Vec<f64>>;

fn values(shown: &Shown) -> Values {
    let Frame { x, y, width, height } = shown.frame;
    let turn = shown.turn;
    let mut all = Values::from([
        ('f', vec![x, y, width, height]),
        ('o', vec![shown.opacity]),
        ('t', vec![turn.scale[0], turn.scale[1], turn.angle, turn.offset[0], turn.offset[1]]),
        ('r', vec![shown.radii[0], shown.radii[1], shown.radii[2], shown.radii[3]]),
        ('b', vec![shown.border]),
    ]);
    let single = |value: Option<f64>| value.map(|value| vec![value]);
    all.extend([('i', shown.fill.color), ('e', shown.edge.color)].into_iter().filter_map(|(k, c)| Some((k, c?.to_vec()))));
    let rest = [
        ('l', single(shown.blur)),
        ('s', shown.trim.map(|trim| trim.to_vec())),
        ('w', single(shown.line_width)),
        ('p', single(shown.phase)),
        ('k', single(shown.shadow_opacity)),
        ('h', shown.shadow.map(|s| vec![s.opacity, s.radius, s.offset[0], s.offset[1]])),
    ];
    all.extend(rest.into_iter().filter_map(|(key, value)| Some((key, value?))));
    all
}

fn expected(parts: &[&str]) -> Values {
    let read = |part: &&str| {
        let (key, list) = part.split_once('=').unwrap();
        let numbers = list.split(',').map(|n| f64::from_bits(u64::from_str_radix(n, 16).unwrap()));
        (key.chars().next().unwrap(), numbers.collect())
    };
    parts.iter().map(read).collect()
}

fn agree(ours: &Values, theirs: &Values) -> bool {
    let same = |(x, y): (&Vec<f64>, &Vec<f64>)| {
        x.len() == y.len() && x.iter().zip(y).all(|(x, y)| (x - y).abs() <= 1e-9)
    };
    if theirs.len() == 1 {
        return theirs.iter().all(|(key, y)| ours.get(key).is_some_and(|x| same((x, y))));
    }
    ours.len() == theirs.len() && ours.iter().zip(theirs).all(|((a, x), (b, y))| a == b && same((x, y)))
}

fn replay(text: &str) -> usize {
    let mut lines = text.lines().peekable();
    let data = bytes(lines.next().unwrap().strip_prefix("page ").unwrap());
    let mut seen = 0;
    while let Some(line) = lines.next() {
        let words: Vec<_> = line.split(' ').collect();
        let trust = if words[2] == "true" { Trust::Untrusted } else { Trust::App };
        let mut session = match trust {
            Trust::App => Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), trust).unwrap(),
            _ => Session::open_restricted(&data, trust, &[], &[]).unwrap(),
        };
        let mut page = PageLayout::default();
        page.layout.scale = 2.0;
        page.layout.right_to_left = words[1] == "true";
        page.row_keep = Some(4.0);
        let mut scene = Scene::default();
        page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
        while let Some(step) = lines.next_if(|line| line.starts_with("step ")) {
            let mut words = step.splitn(3, ' ').skip(1);
            let time: f64 = words.next().unwrap().parse().unwrap();
            let calls = words.next().unwrap_or("").split(';').filter(|call| !call.is_empty());
            let calls: Vec<_> = calls.map(|call| call.split(' ').collect::<Vec<_>>()).collect();
            let inputs: Vec<_> = calls.iter().map(|call| [Input::Int(call[2].parse().unwrap())]).collect();
            let events = calls.iter().zip(&inputs).map(|(call, input)| Event::Handler(call[1], input));
            session.step(&events.collect::<Vec<_>>()).unwrap();
            page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
            let stage = Stage::at(time);
            page.scene_at(stage, VIEWPORT, Grid::default(), &mut scene);
            assert!(scene.is_complete());
            assert!(scene.missing.is_empty(), "{:?}", scene.missing);
            let mut elements = BTreeMap::new();
            visit(&page, &session, page.root(), &mut elements);
            loop {
                let line = lines.next().unwrap();
                if let Some(wake) = line.strip_prefix("wake ") {
                    match wake.parse::<f64>() {
                        Ok(wake) => {
                            let ours = scene.wake.unwrap_or(f64::NAN);
                            assert!((ours - wake).abs() < 1e-6, "{step}\nwake {ours} for {wake}");
                        }
                        Err(_) => assert_eq!(scene.wake, None, "{step}"),
                    }
                    break;
                }
                let parts: Vec<_> = line.split(' ').collect();
                let e = elements[parts[0]];
                if is_hidden(&page, e) {
                    assert_eq!(parts.len(), 3, "{step}\n{}", parts[0]);
                    continue;
                }
                let (shown, runs) = page.shown(e, &stage);
                let (ours, theirs) = (values(&shown), expected(&parts[2..]));
                assert!(agree(&ours, &theirs), "{step}\n{}\n{ours:?}\n{theirs:?}", parts[0]);
                assert_eq!(runs, parts[1] == "1", "{step}\n{}", parts[0]);
                seen += 1;
            }
        }
    }
    seen
}

fn is_hidden(page: &PageLayout, e: u32) -> bool {
    let mut above = std::iter::successors(Some(e), |&e| Some(page.layout.tree.n(e).parent).filter(|&e| e != NIL));
    above.any(|e| page.layout.tree.style(e).has(flag::HIDDEN))
}

fn visit(page: &PageLayout, session: &Session<'_>, e: u32, into: &mut BTreeMap<String, u32>) {
    if e == NIL {
        return;
    }
    let id = page.id(session, e);
    if !id.is_empty() {
        into.insert(id, e);
    }
    for &child in page.layout.tree.children(e) {
        visit(page, session, child, into);
    }
}

#[test]
fn moving_values_are_the_same_as_in_swift() {
    assert_eq!(replay(include_str!("fixtures/motion.txt")), 4 * 14 * 9);
    assert!(replay(include_str!("fixtures/motion-parts.txt")) > 700);
    assert!(replay(include_str!("fixtures/motion-updates.txt")) > 1200);
    assert_eq!(replay(include_str!("fixtures/view-clock.txt")), 15 * 10);
    assert_eq!(replay(include_str!("fixtures/view-timing.txt")), 20 * 11);
    if let Ok(path) = std::env::var("MOTION") {
        println!("{} values", replay(&std::fs::read_to_string(path).unwrap()));
    }
}

#[test]
fn a_clock_elsewhere_on_the_page_keeps_the_movement_of_a_view_that_can_leave() {
    let data = bytes(include_str!("fixtures/clocks-apart.txt").trim_end());
    let fades = |first: &'static str| {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        let mut draw = |session: &mut Session<'_>, time| {
            page.show(session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
            scene.exits.sources.iter().map(|exit| exit.fades.len()).sum::<usize>()
        };
        draw(&mut session, 1.);
        session.step(&[Event::Handler(first, &[])]).unwrap();
        draw(&mut session, 1.1)
    };
    assert_eq!([fades("rest"), fades("clock")], [1, 1]);
}

#[test]
fn a_clock_elsewhere_on_the_page_asks_for_no_frames_of_a_view_that_waits_or_is_not_seen() {
    let data = bytes(include_str!("fixtures/clocks-apart.txt").trim_end());
    let wake = |calls: &[&'static str]| {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        for (at, call) in ["still"].iter().chain(calls).enumerate() {
            session.step(&[Event::Handler(call, &[])]).unwrap();
            page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(1. + at as f64 * 0.1), VIEWPORT, Grid::default(), &mut scene);
        }
        page.scene_at(Stage::at(2.), VIEWPORT, Grid::default(), &mut scene);
        scene.wake
    };
    assert!(wake(&["wait"]).is_some_and(|wake| wake > 3.));
    assert_eq!(wake(&["clock", "wait"]), wake(&["rest", "wait"]));
    assert_eq!(wake(&["roll", "wait"]), wake(&["rest", "wait"]));
    assert_eq!([wake(&["lurk"]), wake(&["clock", "lurk"]), wake(&["roll", "lurk"])], [None; 3]);
}

#[test]
fn a_repeat_that_was_not_seen_comes_back_where_its_clock_is() {
    let data = bytes(include_str!("fixtures/clocks-away.txt").trim_end());
    let places = |away: Option<(&'static str, [i64; 2])>| {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        let calls = [away.map(|(name, n)| (name, n[0])), away.map(|(name, n)| (name, n[1]))];
        let steps = [(1., Some(("run", 50))), (2.3, Some(("run", 0))), (2.5, calls[0]), (3.1, None), (9.4, calls[1]), (9.7, None)];
        for (time, call) in steps {
            if let Some((name, n)) = call {
                session.step(&[Event::Handler(name, &[Input::Int(n)])]).unwrap();
            }
            page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        }
        let mut elements = BTreeMap::new();
        visit(&page, &session, page.root(), &mut elements);
        ["held", "half", "inside", "low", "lower"].map(|id| page.shown(elements[id], &Stage::at(9.7)).0.turn.offset[0])
    };
    let seen = places(None);
    for (at, place) in [85., 17.5, 32.5, 85., 17.5].into_iter().enumerate() {
        assert!((seen[at] - place).abs() < 1e-9, "{seen:?}");
    }
    assert_eq!([("see", [0, 1]), ("away", [3000, 0])].map(|away| places(Some(away))), [seen; 2]);
}

#[test]
fn mask_content_that_was_not_seen_starts_again_where_a_plain_repeat_goes_on() {
    let data = bytes(include_str!("fixtures/mask-away.txt").trim_end());
    let places = |away: bool| {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        let steps = [(1., None), (2.5, Some(0)), (3.1, None), (9.4, Some(1)), (9.7, None)];
        for (time, call) in steps {
            if let Some(n) = call.filter(|_| away || time > 5.) {
                session.step(&[Event::Handler("see", &[Input::Int(n)])]).unwrap();
            }
            page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        }
        let mut elements = BTreeMap::new();
        visit(&page, &session, page.root(), &mut elements);
        ["plain", "masked"].map(|id| page.shown(elements[id], &Stage::at(9.7)).0.turn.offset[0])
    };
    let seen = places(false);
    assert!((seen[0] - 35.).abs() < 1e-9 && (seen[1] - 35.).abs() < 1e-9, "{seen:?}");
    let back = places(true);
    assert!((back[0] - 35.).abs() < 1e-9, "{back:?}");
    assert!((back[1] - 15.).abs() < 1e-9, "{back:?}");
}

#[test]
fn a_repeat_under_a_clock_is_not_left_to_the_host() {
    let data = bytes(include_str!("fixtures/clocks-away.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    page.set_native_loops(true);
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    for step in 0..40 {
        page.scene_at(Stage::at(1. + f64::from(step) * 0.1), VIEWPORT, Grid::default(), &mut scene);
    }
    assert!(scene.wake.is_some());
}

#[test]
fn the_scene_shows_the_moving_values_and_rests_after_them() {
    let text = include_str!("fixtures/motion.txt");
    let data = bytes(text.lines().next().unwrap().strip_prefix("page ").unwrap());
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let (mut scene, mut again, mut list) = (Scene::default(), Scene::default(), Display::default());
    let mut draw = |page: &mut PageLayout, session: &mut Session<'_>, time: f64| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        let changed = page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        page.display(VIEWPORT, Grid::default(), &mut list);
        assert!(page.display_scene(&list, &mut again));
        assert_eq!(again.commands, scene.commands);
        let mut elements = BTreeMap::new();
        visit(page, session, page.root(), &mut elements);
        let (shown, _) = page.shown(elements["box"], &Stage::at(time));
        let fill = scene.commands.iter().find_map(|command| match command.step {
            Step::Fill { shell, color } if command.element == elements["box"] => Some((shell, color)),
            _ => None,
        });
        let (shell, color) = fill.unwrap();
        let faded = scene.commands.iter().any(|command| {
            command.element == elements["pose"]
                && matches!(command.step, Step::Group { effect: Effect::Opacity(by), .. } if by > 0.4 && by < 1.0)
        });
        assert_eq!((shell.frame, shell.radii, Some(color)), (shown.frame, shown.radii, shown.fill.color));
        (changed, scene.wake, shell.frame.width, faded)
    };
    assert_eq!(draw(&mut page, &mut session, 1.0), (true, None, 40.0, false));
    assert_eq!(draw(&mut page, &mut session, 1.1), (false, None, 40.0, false));
    session.step(&[Event::Handler("size", &[Input::Int(2)])]).unwrap();
    let (changed, wake, width, _) = draw(&mut page, &mut session, 1.1);
    assert!(changed && wake.is_some() && width == 40.0);
    let (changed, wake, width, faded) = draw(&mut page, &mut session, 1.25);
    assert!(changed && wake.is_some() && width > 40.0 && width < 100.0 && faded);
    assert_eq!(draw(&mut page, &mut session, 1.6), (true, None, 100.0, false));
    assert_eq!(draw(&mut page, &mut session, 1.7), (false, None, 100.0, false));
}

#[test]
fn animated_updates_fade_a_plain_fill_without_a_local_effect() {
    let text = include_str!("fixtures/motion-updates.txt");
    let data = bytes(text.lines().next().unwrap().strip_prefix("page ").unwrap());
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut session = Session::open(document, Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    page.scene_at(Stage::at(1.), VIEWPORT, Grid::default(), &mut scene);
    let mut elements = BTreeMap::new();
    visit(&page, &session, page.root(), &mut elements);
    let target = elements["box"];
    session.step(&[Event::Handler("color", &[Input::Int(1)])]).unwrap();
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    let duration = f64::from(session.animation_ms()) / 1000.;
    assert!(duration > 0.);
    let mut opacity = |time| {
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Opacity(value), .. } if command.element == target => Some(value),
            _ => None,
        }).unwrap_or(1.)
    };
    assert_eq!(opacity(1.1), 1.);
    let midway = opacity(1.1 + duration / 2.);
    assert!(midway > 0.8 && midway < 1.);
    assert_eq!(opacity(1.1 + duration + 0.1), 0.8);
}

#[test]
fn an_animated_update_keeps_the_blur_until_it_reaches_zero() {
    let data = bytes(concat!(
        "4c4f4f4d04000500017306616363656e740a6261636b67726f756e6402676f0001010300000207010000030006050806",
        "000306070700030007020000000605080600030007070200010106ac020100000102110004110005020a0003700b0003",
        "484d0100000200030a0003c8010b00038c011100050301000101040100000700",
    ));
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let mut blur = |session: &mut Session<'_>, time| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Blur(radius), .. } => Some(radius),
            _ => None,
        }).unwrap_or(0.)
    };
    assert_eq!(blur(&mut session, 1.), 3.);
    session.step(&[Event::Handler("go", &[Input::Int(1)])]).unwrap();
    assert_eq!(blur(&mut session, 1.1), 3.);
    let midway = blur(&mut session, 1.25);
    assert!(midway > 0. && midway < 3., "{midway}");
    assert_eq!(blur(&mut session, 1.5), 0.);
}

#[test]
fn an_image_outside_a_clip_keeps_its_blur_until_the_halo_leaves() {
    use loom_runtime::display::Op;

    let data = bytes(concat!(
        "4c4f4f4d0400070001730770686f746f3a310466696c6c0a746f704c656164696e67072330303030303002676f000101",
        "0300000207010000030006050806000308070700030007020000000605080600030007070200010106ac020100000103",
        "0400071d0005027e0005030a0003200b0003204d010069000390016700031000020006020005040a0003500b0003502a00",
        "0269000330670003180100020004020005040a0003c8010b00038c011100050501010201060100000700",
    ));
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let mut scene = Scene::default();
    let mut picture = |session: &mut Session<'_>, time| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        scene.commands.iter().any(|command| matches!(command.step, Step::Content(Op::Picture { .. })))
    };
    assert!(picture(&mut session, 1.));
    session.step(&[Event::Handler("go", &[Input::Int(1)])]).unwrap();
    assert!(picture(&mut session, 1.1));
    assert!(picture(&mut session, 1.2));
    assert!(!picture(&mut session, 1.5));
    session.step(&[Event::Handler("go", &[Input::Int(0)])]).unwrap();
    picture(&mut session, 1.6);
    assert!(picture(&mut session, 1.8));
}

#[test]
fn what_lies_outside_the_window_moves_too() {
    let text = include_str!("fixtures/motion-parts.txt");
    let data = bytes(text.lines().next().unwrap().strip_prefix("page ").unwrap());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    let window = Size { width: 300.0, height: 20.0 };
    let draw = |page: &mut PageLayout, session: &mut Session<'_>| {
        page.show(session, &mut Cells, window).unwrap();
        page.scene_at(Stage::at(1.0), window, Grid::default(), &mut Scene::default());
    };
    draw(&mut page, &mut session);
    session.step(&[Event::Handler("size", &[Input::Int(2)])]).unwrap();
    draw(&mut page, &mut session);
    let mut elements = BTreeMap::new();
    visit(&page, &session, page.root(), &mut elements);
    let below = elements["anchored"];
    assert!(page.layout.tree.n(below).frame.y > window.height);
    let (shown, _) = page.shown(below, &Stage::at(1.05));
    assert!(shown.frame.width > 30.0 && shown.frame.width < 70.0);
}

#[test]
fn a_matched_element_travels_from_a_place_outside_the_window() {
    let data = bytes(include_str!("fixtures/matched-places.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut list) = (PageLayout::default(), Display::default());
    let window = Size { width: 300.0, height: 200.0 };
    let mut draw = |page: &mut PageLayout, session: &mut Session<'_>, time: f64| {
        page.show(session, &mut Cells, window).unwrap();
        page.display_at(Stage::at(time), window, Grid::default(), &mut list);
        page.has_entrances()
    };
    assert!(!draw(&mut page, &mut session, 1.0));
    session.step(&[Event::Set(SlotId(0), Input::Bool(false))]).unwrap();
    assert!(draw(&mut page, &mut session, 1.1));
}

fn new_layers<'a>(data: &'a [u8]) -> (Session<'a>, PageLayout, Scene) {
    let mut session = Session::open(decode(data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    page.scene_at(Stage::at(1.0), VIEWPORT, Grid::default(), &mut scene);
    (session, page, scene)
}

#[test]
fn a_new_layer_fades_in_with_its_update() {
    let data = bytes(include_str!("fixtures/new-layers.txt"));
    let (mut session, mut page, mut scene) = new_layers(&data);
    session.step(&[Event::Handler("show", &[])]).unwrap();
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    let mut elements = BTreeMap::new();
    visit(&page, &session, page.root(), &mut elements);
    page.scene_at(Stage::at(1.1), VIEWPORT, Grid::default(), &mut scene);
    assert!(scene.commands.iter().all(|command| command.element != elements["plain"]));
    let mut opacity = |time, name| {
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Opacity(value), .. } if command.element == elements[name] => Some(value),
            _ => None,
        })
    };
    let midway = opacity(1.3, "plain").unwrap();
    assert!(midway > 0.5 && midway < 0.9, "{midway}");
    for name in ["still", "bare", "card"] {
        assert_eq!(opacity(1.3, name), None, "{name}");
    }
    assert_eq!(opacity(1.6, "plain"), None);
}

#[test]
fn a_one_sided_element_is_drawn_only_from_its_front() {
    let data = bytes(include_str!("fixtures/new-layers.txt"));
    let (mut session, mut page, mut scene) = new_layers(&data);
    let mut elements = BTreeMap::new();
    visit(&page, &session, page.root(), &mut elements);
    let draws = |scene: &Scene, name| scene.commands.iter().any(|command| command.element == elements[name]);
    assert!(!draws(&scene, "card") && !draws(&scene, "back"));
    assert!(draws(&scene, "sheet") && draws(&scene, "both"));
    session.step(&[Event::Handler("flip", &[])]).unwrap();
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    page.scene_at(Stage::at(1.1), VIEWPORT, Grid::default(), &mut scene);
    assert!(draws(&scene, "card") && draws(&scene, "back"));
}

#[test]
fn matrix_keyframes_move_a_layer_through_its_own_matrix_and_hide_its_back() {
    fn list(numbers: &[f64]) -> Vec<Input<'_>> {
        numbers.iter().copied().map(Input::Double).collect()
    }
    let data = bytes(include_str!("fixtures/matrix-keyframes.txt").trim_end());
    let shown = |frames: &[&[f64]], own: &[f64], across: &[f64], time: f64| {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let frames: Vec<_> = frames.iter().map(|frame| list(frame)).collect();
        let frames: Vec<_> = frames.iter().map(|frame| Input::List(frame)).collect();
        let (own, across) = (list(own), list(across));
        session.step(&[
            Event::Set(SlotId(0), Input::List(&frames)),
            Event::Set(SlotId(1), Input::List(&own)),
            Event::Set(SlotId(2), Input::List(&across)),
        ]).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(1.0), VIEWPORT, Grid::default(), &mut scene);
        page.scene_at(Stage::at(1.0 + time), VIEWPORT, Grid::default(), &mut scene);
        assert!(scene.is_complete());
        let moved = scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Transform(pose), .. } => Some(pose.tx),
            _ => None,
        });
        let fills = scene.commands.iter().any(|command| matches!(command.step, Step::Fill { .. }));
        let matrices: Vec<_> = scene.matrices.iter().map(|matrix| matrix.0).collect();
        (matrices, moved, fills)
    };
    let still = [1., 0., 0., 1., 0., 0.];
    let grown = [2., 0., 0., 2., 30., 40.];
    let half = [1.5, 0., 0., 0., 0., 1.5, 0., 0., 0., 0., 1., 0., 15., 20., 0., 1.];
    assert_eq!(shown(&[&still, &grown], &[], &[], 1.0), (vec![half], None, true));
    assert_eq!(shown(&[&still, &grown], &[], &[], 2.5), (vec![], None, true));
    assert_eq!(shown(&[&still, &grown], &[], &[0., 10.], 1.0), (vec![half], Some(5.), true));

    let shifted = [1., 0., 0., 1., 7., 0.];
    let mut turned = half;
    turned[12] = 22.;
    assert_eq!(shown(&[&still, &grown], &shifted, &[], 1.0).0, [turned]);
    let base = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 7., 0., 0., 1.];
    assert_eq!(shown(&[&still, &grown], &shifted, &[], 2.5).0, [base]);

    let flat = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
    let mut deep = half;
    (deep[7], deep[11]) = (-0.002, -0.004);
    let mut middle = deep;
    (middle[0], middle[5], middle[12], middle[13]) = (1.25, 1.25, 7.5, 10.);
    (middle[7], middle[11]) = (-0.001, -0.002);
    assert_eq!(shown(&[&flat, &deep], &[], &[], 1.0).0, [middle]);

    let away = [-1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -1., 0., 0., 0., 0., 1.];
    assert!(shown(&[&flat, &away], &[], &[], 0.5).2);
    assert!(!shown(&[&flat, &away], &[], &[], 1.5).2);
    assert!(shown(&[&flat, &away], &[], &[], 2.5).2);
    assert!(!shown(&[&flat, &flat], &away, &[], 1.0).2);
    assert!(shown(&[&away, &away], &away, &[], 1.0).2);
}

#[test]
fn a_turn_in_depth_and_a_matrix_move_with_the_animation_of_their_element() {
    let data = bytes(include_str!("fixtures/leaning.txt").trim_end());
    let scene = |calls: &[(f64, &str, f64)], time: f64| {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(0.), VIEWPORT, Grid::default(), &mut scene);
        for &(at, handler, to) in calls {
            session.step(&[Event::Handler(handler, &[Input::Double(to)])]).unwrap();
            page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(at), VIEWPORT, Grid::default(), &mut scene);
        }
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        scene
    };
    let matrices = |calls: &[(f64, &str, f64)], time: f64| {
        let scene = scene(calls, time);
        let numbers = scene.matrices.iter().flat_map(|matrix| matrix.0);
        numbers.map(|number| (number * 1e6).round()).collect::<Vec<_>>()
    };
    let turned = |angle| matrices(&[(1., "turn", angle)], 2.);
    assert_eq!(matrices(&[(1., "turn", 60.)], 1.), []);
    assert_eq!(matrices(&[(1., "turn", 60.)], 1.2), turned(30.));
    assert_eq!(matrices(&[(1., "turn", 60.), (1.2, "turn", 0.)], 1.4), turned(15.));
    assert_eq!(matrices(&[(1., "turn", 60.), (2., "turn", 0.)], 2.1), turned(45.));
    assert_eq!(matrices(&[(1., "turn", 60.), (2., "turn", 0.)], 2.5), []);
    assert_eq!(matrices(&[(1., "turn", 60.), (1.2, "grow", 2.)], 1.4), turned(45.));
    assert_eq!(matrices(&[(1., "turn", 60.), (1.2, "pin", 1.)], 1.4), turned(45.));
    let widened = |to| matrices(&[(1., "widen", to)], 2.);
    assert_eq!(matrices(&[(1., "widen", 3.)], 1.2), widened(2.));
    assert_eq!(matrices(&[(1., "widen", 3.), (2., "widen", 1.)], 2.1), widened(2.5));
    let draws = |calls: &[(f64, &str, f64)], times: [f64; 3]| times.map(|time| !scene(calls, time).commands.is_empty());
    assert_eq!(draws(&[(1., "widen", -1.)], [1.1, 1.2, 1.3]), [true, false, true]);
    assert_eq!(draws(&[(0.5, "hide", 1.), (1., "turn", 180.)], [1.1, 1.3, 1.5]), [true, false, false]);
}

#[test]
fn an_animated_insertion_moves_its_neighbours() {
    let data = bytes(include_str!("fixtures/animated-insert.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut list) = (PageLayout::default(), Display::default());
    let mut draw = |session: &mut Session<'_>, time: f64| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        page.display_at(Stage::at(time), VIEWPORT, Grid::default(), &mut list);
        let scene = list.drawing().unwrap();
        let last = scene.commands.iter().rev().find_map(|command| match command.step {
            Step::Fill { shell, .. } => Some(shell.frame.y),
            _ => None,
        });
        let fade = scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Opacity(value), .. } => Some(value),
            _ => None,
        });
        (last, fade)
    };
    assert_eq!(draw(&mut session, 1.0), (Some(70.0), None));
    session.step(&[Event::Handler("show", &[])]).unwrap();
    assert_eq!(draw(&mut session, 1.1), (Some(70.0), None));
    let (y, fade) = draw(&mut session, 1.2);
    assert!(y.is_some_and(|y| y > 80.0 && y < 110.0));
    assert!(fade.is_some_and(|fade| fade > 0.2 && fade < 0.8));
    assert_eq!(draw(&mut session, 1.5), (Some(120.0), None));
}

#[test]
fn a_leaving_child_stays_below_its_neighbour_in_an_element_that_is_offset() {
    let data = bytes(include_str!("fixtures/animated-slide.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    let mut draw = |session: &mut Session<'_>, scene: &mut Scene, time: f64| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), scene);
    };
    session.step(&[Event::Handler("show", &[])]).unwrap();
    draw(&mut session, &mut scene, 1.0);
    draw(&mut session, &mut scene, 2.0);
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    draw(&mut session, &mut scene, 2.1);
    draw(&mut session, &mut scene, 2.39);
    let [leaving] = scene.exits.samples.as_slice() else { panic!("one element leaves") };
    assert!(leaving.pose.offset.x > 80.0 && leaving.pose.offset.y > 30.0);
    let (at, scope) = leaving.before.zip(leaving.scope).unwrap();
    assert!(matches!(scene.commands[scope - 1].step, Step::Group { effect: Effect::Transform(_), end } if at < end as usize));
    assert!(matches!(scene.commands[at].step, Step::Fill { shell, .. } if shell.frame.width == 50.0));
}

#[test]
fn an_animated_removal_fades_below_the_neighbour_that_follows_it() {
    let data = bytes(include_str!("fixtures/animated-insert.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    let mut draw = |session: &mut Session<'_>, scene: &mut Scene, time: f64| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), scene);
    };
    session.step(&[Event::Handler("show", &[])]).unwrap();
    draw(&mut session, &mut scene, 1.0);
    draw(&mut session, &mut scene, 2.0);
    assert!(scene.exits.samples.is_empty() && !scene.exits.sources.is_empty());
    session.step(&[Event::Handler("hide", &[])]).unwrap();
    draw(&mut session, &mut scene, 2.1);
    draw(&mut session, &mut scene, 2.25);
    let [leaving] = scene.exits.samples.as_slice() else { panic!("one element leaves") };
    assert!((leaving.pose.opacity - 0.5).abs() < 1e-6);
    assert_eq!(leaving.before, Some(scene.commands.len() - 1));
    draw(&mut session, &mut scene, 2.5);
    assert!(scene.exits.samples.is_empty());
}

#[test]
fn an_element_removed_while_it_moves_finishes_its_way() {
    let data = bytes(include_str!("fixtures/leaving-strip.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    let size = Size { width: 1800.0, height: 1360.0 };
    let mut draw = |session: &mut Session<'_>, frame: u32| {
        page.show(session, &mut Cells, size).unwrap();
        page.scene_at(Stage::at(1.0 + f64::from(frame) / 60.0), size, Grid::default(), &mut scene);
        let left = |exit: &loom_runtime::display::ExitSample| {
            let frame = exit.geometry.map_or(exit.frame, |geometry| geometry.frame);
            (frame.x + exit.pose.offset.x).round()
        };
        scene.exits.samples.iter().map(left).collect::<Vec<_>>()
    };
    let turn = |session: &mut Session<'_>, name: &str, to: i64| {
        session.step(&[Event::Handler(name, &[Input::Int(to)])]).unwrap();
    };
    draw(&mut session, 0);
    turn(&mut session, "show", 6);
    for frame in 0..=26 {
        assert!(draw(&mut session, frame).is_empty());
    }
    turn(&mut session, "turn", 11);
    for frame in 26..=32 {
        assert!(draw(&mut session, frame).is_empty());
    }
    turn(&mut session, "turn", 12);
    assert_eq!(draw(&mut session, 32), [746.0]);
    assert_eq!(draw(&mut session, 33), [729.0]);
    assert_eq!(draw(&mut session, 38), [683.0]);
    assert_eq!(draw(&mut session, 43), [683.0]);
    assert!(draw(&mut session, 45).is_empty());
}

#[test]
fn a_removed_row_fades_out_and_a_row_out_of_sight_does_not() {
    let data = bytes(include_str!("fixtures/leaving-rows.txt").trim_end());
    for (handler, leaving) in [("clear", 1), ("grow", 0)] {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        let mut draw = |session: &mut Session<'_>, scene: &mut Scene, time: f64| {
            page.show(session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), scene);
        };
        draw(&mut session, &mut scene, 1.0);
        assert!(!scene.exits.sources.is_empty());
        session.step(&[Event::Handler(handler, &[])]).unwrap();
        draw(&mut session, &mut scene, 2.0);
        assert_eq!(scene.exits.samples.len(), leaving, "{handler}");
        draw(&mut session, &mut scene, 2.1);
        assert!(scene.exits.samples.iter().all(|row| (row.pose.opacity - 0.5).abs() < 1e-6));
        draw(&mut session, &mut scene, 2.3);
        assert!(scene.exits.samples.is_empty());
    }
}

#[test]
fn a_child_inside_an_offscreen_scroll_within_the_cull_margin_keeps_its_opacity_animation() {
    let data = bytes(include_str!("fixtures/culled-clipped-fade.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    let mut draw = |session: &mut Session<'_>, scene: &mut Scene, time: f64| {
        page.show(session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), scene);
    };
    draw(&mut session, &mut scene, 0.0);
    session.step(&[Event::Handler("show", &[])]).unwrap();
    draw(&mut session, &mut scene, 0.0);
    session.step(&[Event::Handler("deselect", &[])]).unwrap();
    draw(&mut session, &mut scene, 0.0);
    draw(&mut session, &mut scene, 0.02);
    let fade = scene.commands.iter().find_map(|command| match command.step {
        Step::Group { effect: Effect::Opacity(value), .. } => Some(value),
        _ => None,
    });
    assert!(fade.is_some_and(|value| value > 0.5 && value < 0.99), "unexpected fade {:?}, commands {:?}", fade, scene.commands);
    assert!(scene.commands.iter().any(|command| matches!(command.step, Step::Fill { .. })));
    draw(&mut session, &mut scene, 0.25);
    assert!(!scene.commands.iter().any(|command| matches!(command.step, Step::Fill { .. })));
}

#[test]
fn a_motion_that_begins_just_outside_the_window_is_in_its_middle_when_it_comes_into_sight() {
    let data = bytes(include_str!("fixtures/strip-motion.txt").trim_end());
    for (first, second) in [("add", "fade"), ("blush", "")] {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        let mut draw = |session: &mut Session<'_>, by: f64, time: f64| {
            page.show(session, &mut Cells, VIEWPORT).unwrap();
            let count = session.instances().len();
            let scroll = (0..count).filter_map(|i| page.element(i)).find(|&e| page.layout.n(e).kind == Kind::Scroll);
            page.scroll_by(scroll.unwrap(), by);
            page.show(session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
            let mut fades = Vec::new();
            let mut tones = Vec::new();
            for command in &scene.commands {
                match command.step {
                    Step::Group { effect: Effect::Opacity(value), .. } => fades.push(value),
                    Step::Fill { shell, color } if shell.frame.height == 8.0 && shell.frame.y + 40.0 > VIEWPORT.height => {
                        tones.push(color[0]);
                    }
                    _ => {}
                }
            }
            (fades, tones)
        };
        for at in 0..4 {
            draw(&mut session, if at == 0 { 30.0 } else { 0.0 }, f64::from(at) * 0.02);
        }
        for (name, time) in [(first, 0.1), (second, 0.2)] {
            if !name.is_empty() {
                session.step(&[Event::Handler(name, &[])]).unwrap();
            }
            draw(&mut session, 0.0, time);
        }
        for at in 0..10 {
            draw(&mut session, 0.0, 0.22 + f64::from(at) * 0.02);
        }
        let (fades, tones) = draw(&mut session, 40.0, 0.42);
        if first == "add" {
            assert!(fades.len() == 11 && fades.iter().all(|&fade| (0.4..0.7).contains(&fade)), "{fades:?}");
        } else {
            assert!(tones.len() == 2 && tones.iter().all(|&tone| (0.1..0.95).contains(&tone)), "{tones:?}");
        }
    }
}

#[test]
fn a_checkbox_ticked_up_to_sixty_points_outside_the_window_grows_its_tick_in_sight() {
    let data = bytes(include_str!("fixtures/edge-marks.txt").trim_end());
    let window = Size { width: 100.0, height: 100.0 };
    for (gap, grows) in [(59.0, true), (60.0, true), (60.01, false)] {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let (mut page, mut scene) = (PageLayout::default(), Scene::default());
        for (time, slot, input) in [(1.0, 0, Input::Double(gap)), (1.1, 1, Input::Bool(true)), (1.2, 2, Input::Bool(true))] {
            session.step(&[Event::Set(SlotId(slot), input)]).unwrap();
            page.show(&mut session, &mut Cells, window).unwrap();
            page.scene_at(Stage::at(time), window, Grid::default(), &mut scene);
        }
        let views = (0..session.instances().len()).filter_map(|index| page.element(index));
        let marks = views.filter_map(|e| scene.checkmark_pose(page.identity(e)));
        let growing: Vec<_> = marks.map(|[opacity, _]| opacity < 1.0).collect();
        assert_eq!(growing, [grows; 4], "{gap}");
    }
}

#[test]
fn the_sides_of_a_border_move_with_their_view() {
    let text = include_str!("fixtures/moving-sides.txt");
    let data = bytes(text.lines().next().unwrap().strip_prefix("page ").unwrap());
    for (right_to_left, edge) in [(false, 0.0), (true, 136.0)] {
        let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.layout.right_to_left = right_to_left;
        let mut scene = Scene::default();
        let mut draw = |page: &mut PageLayout, session: &mut Session<'_>, time: f64| {
            page.show(session, &mut Cells, VIEWPORT).unwrap();
            page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
            let mut elements = BTreeMap::new();
            visit(page, session, page.root(), &mut elements);
            let line = scene.commands.iter().filter(|command| command.element == elements["line"]);
            let line: Vec<_> = line.filter_map(|command| match command.step {
                Step::Fill { shell, .. } => Some(shell.frame),
                _ => None,
            }).collect();
            let sides = scene.commands.iter().find_map(|command| match command.step {
                Step::Path { path, .. } if command.element == elements["box"] => scene.outline(path),
                _ => None,
            });
            let sides = sides.map(|sides| sides.prefix().unwrap().0.points.clone());
            (line.last().unwrap().height, sides)
        };
        assert_eq!(draw(&mut page, &mut session, 1.0), (2.0, None));
        session.step(&[Event::Handler("turn", &[Input::Int(1)])]).unwrap();
        draw(&mut page, &mut session, 1.0);
        let (top, sides) = draw(&mut page, &mut session, 1.5);
        assert!((top - 4.0).abs() < 1e-9);
        let corners = [[0.0, 59.0], [140.0, 59.0], [140.0, 65.0], [0.0, 65.0], [edge, 0.0], [edge + 4.0, 0.0], [edge + 4.0, 59.0], [edge, 59.0]];
        let sides = sides.unwrap();
        assert!(sides.len() == 8 && sides.iter().flatten().zip(corners.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-6), "{sides:?}");
        assert_eq!(draw(&mut page, &mut session, 2.1), (6.0, None));
    }
}

#[test]
fn a_moving_outline_keeps_the_place_of_its_resting_shape() {
    let data = bytes(include_str!("fixtures/moving-outline.txt").trim_end());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene) = (PageLayout::default(), Scene::default());
    let mut outlines = |time: f64, turns: bool| {
        if turns {
            session.step(&[Event::Handler("turn", &[])]).unwrap();
        }
        page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        let mut elements = BTreeMap::new();
        visit(&page, &session, page.root(), &mut elements);
        ["moved", "keyed"].map(|id| {
            let own = scene.commands.iter().filter(|command| command.element == elements[id]);
            let found = own.filter_map(|command| match command.step {
                Step::Path { frame, fits: true, .. } => Some([frame.x, frame.y, frame.width, frame.height]),
                _ => None,
            });
            found.last().unwrap()
        })
    };
    let [[x, y, ..], [_, below, ..]] = outlines(1.0, false);
    outlines(1.0, true);
    assert_eq!(outlines(1.5, false), [[x + 12.5, y + 12.5, 75.0, 75.0], [x + 25.0, below, 75.0, 75.0]]);
    assert_eq!(outlines(2.1, false)[0], [x, y, 100.0, 100.0]);
}

#[test]
fn key_frames_move_the_stroke_of_a_dashed_or_uneven_border() {
    let text = include_str!("fixtures/stroked-borders.txt");
    let data = bytes(text.trim_end().strip_prefix("page ").unwrap());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut scene, mut elements) = (PageLayout::default(), Scene::default(), BTreeMap::new());
    for time in [1.0, 1.5] {
        page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
        page.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut scene);
        session.step(&[Event::Handler("turn", &[Input::Int(1)])]).unwrap();
    }
    visit(&page, &session, page.root(), &mut elements);
    let border = |id: &str| {
        let mut own = scene.commands.iter().filter(|command| command.element == elements[id]).map(|command| command.step);
        let is_clipped = own.clone().any(|step| matches!(step, Step::Group { effect: Effect::Clip(_), .. }));
        own.find_map(|step| match step {
            Step::Border { stroke, .. } => Some((stroke.width, stroke.trim, is_clipped, Vec::new())),
            Step::Path { path, stroke: Some(stroke), .. } => {
                let corners = scene.outline(path)?.prefix()?.0.points[..2].to_vec();
                Some((stroke.width, stroke.trim, is_clipped, corners))
            }
            _ => None,
        }).unwrap()
    };
    let uneven = vec![[12.0, 1.0], [79.0, 1.0]];
    assert_eq!(border("uneven"), (4.0, Some([0.0, 0.5]), false, uneven.clone()));
    assert_eq!(border("clipped"), (4.0, None, true, uneven));
    assert_eq!(border("dashed"), (2.0, Some([0.5, 1.0]), false, vec![[8.0, 1.0], [72.0, 1.0]]));
    for id in ["even", "later"] {
        assert_eq!(border(id), (2.0, None, false, Vec::new()), "{id}");
    }
}

#[test]
fn a_view_at_rest_is_drawn_as_the_model_and_not_as_a_frame_of_its_keyframes() {
    let data = bytes(include_str!("fixtures/view-clock.txt").lines().next().unwrap().strip_prefix("page ").unwrap());
    let mut session = Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let mut page = PageLayout::default();
    page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
    let mut model = Scene::default();
    page.scene(VIEWPORT, Grid::default(), &mut model);
    for (rests, time) in [(false, 1.), (false, 1.5), (true, 1.), (true, 1.5)] {
        let mut scene = Scene::default();
        page.scene_at(Stage { rests, ..Stage::at(time) }, VIEWPORT, Grid::default(), &mut scene);
        assert_eq!(format!("{:?}", scene.commands) == format!("{:?}", model.commands), rests, "{time}");
        assert_eq!(scene.wake.is_none(), rests, "{time}");
    }
}
