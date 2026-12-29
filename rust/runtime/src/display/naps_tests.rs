use crate::binary::DecodeProfile;
use crate::display::effects::{Corners, Replicas};
use crate::display::list::EVERYWHERE;
use crate::display::motion::Motions;
use crate::display::paint::Pose;
use crate::display::{Command, Effect, Effects, Grid, Scene, Stage, Step, Theme};
use crate::document::decode;
use crate::layout::box_model::Size;
use crate::layout::engine::TextAnswer;
use crate::layout::page::{PageLayout, TextHost, TextItem};
use crate::layout::tree::{Kind, bit};
use crate::model::{Frame, Trust};
use crate::session::{Event, Input, Session};
use std::collections::BTreeSet;

const PAGE: &str = include_str!("../../tests/fixtures/scene-naps.txt");
const LENT: &str = include_str!("../../tests/fixtures/scene-naps-lent.txt");
const FRAME: f64 = 1.0 / 60.0;

struct Lines;

impl TextHost for Lines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let size = Size { width: item.text.len() as f64 * 7.25, height: 16.0 };
        TextAnswer { size, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Rest,
    Wheel(usize, f64),
    Sideways(f64),
    Do(&'static str),
    Row(&'static str, i64),
    Wear(bool),
    Calm(bool),
    Fit(f64),
}

struct Shown<'a> {
    page: PageLayout,
    session: Session<'a>,
    scene: Scene,
    size: Size,
    calm: bool,
    skips: bool,
}

impl<'a> Shown<'a> {
    fn open(bytes: &'a [u8], skips: bool) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let mut page = PageLayout::default();
        page.row_keep = Some(6.0);
        page.layout.right_to_left = true;
        let session = Session::open(document, Trust::App).unwrap();
        let size = Size { width: 420.0, height: 400.0 };
        Self { page, session, scene: Scene::default(), size, calm: false, skips }
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Sideways(by) => {
                let count = self.session.instances().len();
                let across = |&e: &u32| self.page.layout.n(e).kind == Kind::HScroll;
                let scrolls: Vec<u32> = (0..count).filter_map(|i| self.page.element(i)).filter(across).collect();
                scrolls.into_iter().for_each(|scroll| _ = self.page.scroll_by(scroll, by));
            }
            Act::Rest => {}
            Act::Wheel(at, by) => {
                let count = self.session.instances().len();
                let scrolls = |&e: &u32| matches!(self.page.layout.n(e).kind, Kind::Scroll | Kind::HScroll);
                let found = (0..count).filter_map(|i| self.page.element(i)).filter(scrolls).nth(at);
                if let Some(scroll) = found {
                    self.page.scroll_by(scroll, by);
                }
            }
            Act::Do(name) => self.session.step(&[Event::Handler(name, &[])]).unwrap(),
            Act::Row(name, row) => self.session.step(&[Event::Handler(name, &[Input::Int(row)])]).unwrap(),
            Act::Wear(dark) => self.page.wear(Theme::standard(dark), &self.session).unwrap(),
            Act::Calm(calm) => self.calm = calm,
            Act::Fit(height) => self.size.height = height,
        }
    }

    fn show(&mut self, time: f64) {
        self.session.show(&mut self.page, &mut Lines, self.size).unwrap();
        if !self.skips {
            self.page.movers.naps.key = None;
        }
        let stage = Stage { reduces_motion: self.calm, ..Stage::at(time) };
        self.page.scene_at(stage, self.size, Grid::default(), &mut self.scene);
        assert!(self.scene.is_complete());
    }

    fn drawn(&self) -> Vec<(Command, String)> {
        let resolved = |command: &Command| {
            let mut command = *command;
            let mut table = String::new();
            if let Step::Group { effect, .. } = &mut command.step {
                match effect {
                    Effect::Mask { operand, .. } => {
                        table = format!("{:?}", self.scene.masks[std::mem::take(operand) as usize]);
                    }
                    Effect::Project { matrix, .. } => {
                        table = format!("{:?}", self.scene.matrices[std::mem::take(matrix) as usize]);
                    }
                    _ => {}
                }
            }
            (command, table)
        };
        self.scene.commands.iter().map(resolved).collect()
    }

    fn known(&self) -> Vec<u32> {
        let mut known: Vec<u32> = self.page.movers.motions.keys().copied().collect();
        known.sort_unstable();
        known
    }
}

struct Pair<'a> {
    skips: Shown<'a>,
    never: Shown<'a>,
    time: f64,
    skipped: usize,
}

impl<'a> Pair<'a> {
    fn open(bytes: &'a [u8]) -> Self {
        let mut pair =
            Self { skips: Shown::open(bytes, true), never: Shown::open(bytes, false), time: 0.0, skipped: 0 };
        pair.go(Act::Rest);
        pair
    }

    fn go(&mut self, act: Act) {
        self.go_all(&[act]);
    }

    fn go_all(&mut self, act: &[Act]) {
        self.time += FRAME;
        for shown in [&mut self.skips, &mut self.never] {
            act.iter().for_each(|&act| shown.act(act));
            shown.show(self.time);
        }
        let (skips, never) = (&self.skips, &self.never);
        assert_eq!(skips.drawn(), never.drawn(), "{act:?} at {}", self.time);
        assert_eq!(skips.scene.wake, never.scene.wake, "{act:?} at {}", self.time);
        assert_eq!(skips.known(), never.known(), "{act:?} at {}", self.time);
        assert_eq!(skips.page.movers.lending, never.page.movers.lending, "{act:?} at {}", self.time);
        assert_eq!(never.page.movers.naps.skipped, 0);
        self.skipped += skips.page.movers.naps.skipped;
    }

    fn rest(&mut self, frames: usize) {
        (0..frames).for_each(|_| self.go(Act::Rest));
    }

    fn quiet(&mut self) -> usize {
        self.go(Act::Wheel(0, 0.5));
        self.skips.page.movers.naps.skipped
    }

    fn sticks(&self) -> bool {
        self.skips.scene.commands.iter().any(|command| {
            matches!(command.step, Step::Fill { shell, .. } if shell.frame.y == 30.0 && shell.frame.height == 24.0)
        })
    }

    fn moving(&self) -> usize {
        let commands = &self.skips.scene.commands;
        commands.iter().filter(|command| self.skips.page.moves(command.element)).count()
    }
}

fn page() -> Vec<u8> {
    bytes(PAGE)
}

fn bytes(hex: &str) -> Vec<u8> {
    let hex = hex.trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn repeaters(count: usize) -> PageLayout {
    let bytes = bytes(include_str!("../../tests/fixtures/display-effects.txt"));
    let mut shown = Shown::open(&bytes, true);
    let page = &mut shown.page;
    shown.size.height = 10000.;
    shown.session.show(page, &mut Lines, shown.size).unwrap();
    let elements = (0..shown.session.instances().len()).filter_map(|i| page.element(i));
    let pulses = elements.clone().find_map(|e| {
        let effects = page.effects.get(&e)?;
        effects.motions.as_ref()?.keyframes.as_ref()?;
        Some(effects.clone())
    }).unwrap();
    let dots: Vec<_> = elements.filter(|&e| page.layout.n(e).kind == Kind::Circle).take(count).collect();
    assert_eq!(dots.len(), count);
    page.layout.tree.set_children(page.root(), &dots);
    for (i, e) in dots.into_iter().enumerate() {
        page.effects.insert(e, pulses.clone());
        let frame = Frame { x: 10., y: 200. + i as f64 * 20., width: 12., height: 12. };
        page.layout.tree.put(e, frame);
    }
    shown.page
}

fn requested_frames(page: &mut PageLayout, scene: &mut Scene, size: Size, seconds: usize) -> usize {
    for tick in 0..60 * seconds {
        if scene.wake.is_none() {
            return tick;
        }
        page.scene_at(Stage::at((tick + 1) as f64 * FRAME), size, Grid::default(), scene);
    }
    60 * seconds
}

#[test]
fn repeats_below_the_window_request_no_frames_in_ten_seconds() {
    let mut page = repeaters(1);
    let mut scene = Scene::default();
    for height in [100., 180.] {
        let size = Size { width: 420., height };
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        assert_eq!(requested_frames(&mut page, &mut scene, size, 10), 0);
    }
}

#[test]
fn constant_repeating_keyframes_apply_their_value_and_request_no_frames() {
    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    let size = Size { width: 420., height: 300. };
    let repeat = ("repeat", Input::Bool(true));
    let auto = ("autoreverse", Input::Bool(true));
    let half = Input::List(&[Input::Double(0.5), Input::Double(0.5)]);
    animate(&mut page, dot, &[("opacity", half), ("duration", Input::Double(0.7)), repeat, auto]);
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
    assert!(scene.commands.iter().any(|c| matches!(c.step, Step::Group { effect: Effect::Opacity(v), .. } if (v - 0.5).abs() < 1e-6)));
    let zeros = Input::List(&[Input::Int(0), Input::Int(0)]);
    animate(&mut page, dot, &[("x", zeros), ("duration", Input::Double(1.0)), repeat]);
    scene = Scene::default();
    page.scene_at(Stage::at(0.1), size, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
    let pulse = Input::List(&[Input::Double(1.0), Input::Double(0.45)]);
    animate(&mut page, dot, &[("opacity", pulse), ("duration", Input::Double(0.7)), repeat, auto]);
    scene = Scene::default();
    page.scene_at(Stage::at(0.2), size, Grid::default(), &mut scene);
    assert_eq!(scene.wake, Some(FRAME));
    let finite_half = Input::List(&[Input::Double(0.5), Input::Double(0.5)]);
    animate(&mut page, dot, &[("opacity", finite_half), ("duration", Input::Double(1.0))]);
    scene = Scene::default();
    page.scene_at(Stage::at(1.0), size, Grid::default(), &mut scene);
    assert!(scene.wake.is_some_and(|w| w >= 0.99));
    page.scene_at(Stage::at(2.1), size, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
    assert!(!scene.commands.iter().any(|c| matches!(c.step, Step::Group { effect: Effect::Opacity(v), .. } if (v - 0.5).abs() < 1e-6)));
}

#[test]
fn culled_clipped_container_does_not_wake_forever_for_child_repeats() {
    let mut page = repeaters(3);
    let root = page.root();
    let kids: Vec<u32> = page.layout.tree.children(root).to_vec();
    let (clipper, holder, dot) = (kids[0], kids[1], kids[2]);
    page.effects.remove(&clipper);
    page.effects.remove(&holder);
    page.effects.remove(&dot);
    page.paints[clipper as usize].clips = true;
    page.layout.tree.set_children(root, &[clipper]);
    page.layout.tree.set_children(clipper, &[holder]);
    page.layout.tree.set_children(holder, &[dot]);
    page.layout.tree.put(clipper, Frame { x: 0., y: 120., width: 200., height: 40. });
    page.layout.tree.put(holder, Frame { x: 0., y: 0., width: 200., height: 40. });
    page.layout.tree.put(dot, Frame { x: 0., y: 0., width: 12., height: 12. });
    let slide = Input::List(&[Input::Int(0), Input::Int(20)]);
    animate(&mut page, holder, &[("x", slide), ("duration", Input::Double(1.0)), ("repeat", Input::Bool(true))]);
    page.layout.tree.forget_reach(clipper);
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.), Size { width: 420., height: 100. }, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
    scene = Scene::default();
    page.scene_at(Stage::at(0.), Size { width: 0., height: 0. }, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
}

#[test]
fn offscreen_clipped_container_visited_for_spread_does_not_wake_for_child_repeats() {
    use crate::display::{Effects, effects::Shadow, theme::Ink};

    let mut page = repeaters(3);
    let root = page.root();
    let kids: Vec<u32> = page.layout.tree.children(root).to_vec();
    let (clipper, holder, dot) = (kids[0], kids[1], kids[2]);
    page.effects.remove(&clipper);
    page.effects.remove(&holder);
    page.effects.remove(&dot);
    page.paints[clipper as usize].clips = true;
    page.effects.insert(
        clipper,
        Effects {
            shadow: Some(Shadow {
                ink: Ink::NONE,
                radius: 20.,
                opacity: 0.5,
                offset: [0., 0.],
                follows_content: false,
            }),
            ..Default::default()
        }
        .into(),
    );
    page.layout.tree.set_children(root, &[clipper]);
    page.layout.tree.set_children(clipper, &[holder]);
    page.layout.tree.set_children(holder, &[dot]);
    page.layout.tree.put(clipper, Frame { x: 0., y: 120., width: 200., height: 40. });
    page.layout.tree.put(holder, Frame { x: 0., y: 0., width: 200., height: 40. });
    page.layout.tree.put(dot, Frame { x: 0., y: 0., width: 12., height: 12. });
    let slide = Input::List(&[Input::Int(0), Input::Int(20)]);
    animate(&mut page, holder, &[("x", slide), ("duration", Input::Double(1.0)), ("repeat", Input::Bool(true))]);
    page.layout.tree.forget_reach(clipper);
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.), Size { width: 420., height: 100. }, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
}

#[test]
fn culled_non_leaf_container_does_not_wake_for_repeats_outside_the_window() {
    let mut page = repeaters(2);
    let root = page.root();
    let kids: Vec<u32> = page.layout.tree.children(root).to_vec();
    let (holder, dot) = (kids[0], kids[1]);
    page.effects.remove(&holder);
    page.effects.remove(&dot);
    page.layout.tree.set_children(root, &[holder]);
    page.layout.tree.set_children(holder, &[dot]);
    page.layout.tree.put(holder, Frame { x: 0., y: 120., width: 200., height: 40. });
    page.layout.tree.put(dot, Frame { x: 0., y: 0., width: 12., height: 12. });
    let slide = Input::List(&[Input::Int(-168), Input::Int(0)]);
    animate(&mut page, holder, &[("x", slide), ("duration", Input::Double(3.5)), ("repeat", Input::Bool(true))]);
    page.layout.tree.forget_reach(holder);
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.), Size { width: 420., height: 100. }, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
}

#[test]
fn native_pulses_keep_only_the_named_rect_at_zero_opacity() {
    for native in [false, true] {
        let mut page = repeaters(2);
        let [named, other] = page.layout.tree.children(page.root())[..] else { panic!() };
        page.native_loops = native;
        for e in [named, other] {
            page.layout.tree.m(e).kind = Kind::Rect;
            page.effects.remove(&e);
            page.paints[e as usize].opacity = 0.;
        }
        page.layout.tree.m(named).name = crate::layout::page::label("focus").unwrap();
        page.layout.tree.m(other).name = crate::layout::tree::NIL;
        let mut scene = Scene::default();
        page.scene_at(Stage::at(0.), Size { width: 420., height: 300. }, Grid::default(), &mut scene);
        let keeps = |c: &Command| c.element == named && matches!(c.step, Step::Group { effect: Effect::Opacity(0.), .. });
        assert_eq!(scene.commands.iter().any(keeps), native);
        assert!(!scene.commands.iter().any(|c| c.element == other));
        assert!(scene.wake.is_none());
    }
}

#[test]
fn empty_or_invisible_leaf_does_not_wake_forever_for_repeats() {
    let mut page = repeaters(3);
    let root = page.root();
    let kids: Vec<u32> = page.layout.tree.children(root).to_vec();
    let (empty_box, clear_dot, zero_box) = (kids[0], kids[1], kids[2]);
    page.effects.remove(&empty_box);
    page.effects.remove(&clear_dot);
    page.effects.remove(&zero_box);
    page.layout.tree.set_children(root, &[empty_box, clear_dot, zero_box]);
    let pulse = Input::List(&[Input::Double(1.0), Input::Double(0.3)]);
    page.layout.tree.m(empty_box).kind = Kind::ZStack;
    page.paints[empty_box as usize].background = crate::display::theme::Ink::NONE;
    page.paints[empty_box as usize].foreground = crate::display::theme::Ink::NONE;
    page.paints[empty_box as usize].border = 0.0;
    page.layout.tree.put(empty_box, Frame { x: 10., y: 10., width: 14., height: 14. });
    animate(&mut page, empty_box, &[("opacity", pulse), ("duration", Input::Double(1.5)), ("repeat", Input::Bool(true))]);

    let clear = page.theme.ink("#00000000", true);
    page.paints[clear_dot as usize].background = clear;
    page.paints[clear_dot as usize].foreground = clear;
    page.paints[clear_dot as usize].border = 0.0;
    page.layout.tree.put(clear_dot, Frame { x: 30., y: 10., width: 14., height: 14. });
    animate(&mut page, clear_dot, &[("opacity", pulse), ("duration", Input::Double(1.5)), ("repeat", Input::Bool(true))]);

    page.layout.tree.put(zero_box, Frame { x: 50., y: 10., width: 0., height: 0. });
    let slide = Input::List(&[Input::Int(0), Input::Int(20)]);
    animate(&mut page, zero_box, &[("x", slide), ("duration", Input::Double(1.0)), ("repeat", Input::Bool(true))]);

    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.), Size { width: 420., height: 100. }, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
}

#[test]
fn empty_repeating_container_with_offset_offscreen_scene3d_child_does_not_wake() {
    let mut page = repeaters(3);
    let root = page.root();
    let kids: Vec<u32> = page.layout.tree.children(root).to_vec();
    let (holder, scene3d, mesh) = (kids[0], kids[1], kids[2]);
    page.effects.remove(&holder);
    page.effects.remove(&scene3d);
    page.effects.remove(&mesh);
    page.layout.tree.set_children(root, &[holder]);
    page.layout.tree.set_children(holder, &[scene3d]);
    page.layout.tree.set_children(scene3d, &[mesh]);
    page.layout.tree.m(holder).kind = Kind::ZStack;
    page.paints[holder as usize].background = crate::display::theme::Ink::NONE;
    page.paints[holder as usize].foreground = crate::display::theme::Ink::NONE;
    page.paints[holder as usize].border = 0.0;
    page.layout.tree.put(holder, Frame { x: 0., y: 0., width: 0., height: 0. });
    let bob = Input::List(&[Input::Double(0.0), Input::Double(1.5), Input::Double(-1.5), Input::Double(0.0)]);
    animate(&mut page, holder, &[("y", bob), ("duration", Input::Double(3.2)), ("repeat", Input::Bool(true))]);

    page.layout.tree.m(scene3d).kind = Kind::Scene3D;
    page.layout.tree.m(scene3d).bits &= !(crate::layout::tree::bit::RTL | crate::layout::tree::bit::MIRRORED);
    page.layout.right_to_left = false;
    page.layout.tree.put(scene3d, Frame { x: 0., y: 0., width: 64., height: 64. });
    page.poses.insert(
        scene3d,
        crate::display::paint::Pose {
            offset: [76., 3.],
            scale: [1., 1., 1.],
            rotation: 0.,
            flips: false,
        },
    );
    page.layout.tree.put(mesh, Frame { x: 0., y: 0., width: 0., height: 0. });
    animate(&mut page, mesh, &[("rotation", Input::List(&[Input::Int(0), Input::Int(360)])), ("repeat", Input::Bool(true))]);
    page.layout.tree.forget_reach(root);

    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.), Size { width: 60., height: 80. }, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
    page.scene_at(Stage::at(0.1), Size { width: 200., height: 80. }, Grid::default(), &mut scene);
    assert!(scene.wake.is_some());
}

#[test]
fn future_since_keyframes_sleep_until_start_instead_of_waking_at_frame_rate() {
    let mut page = repeaters(1);
    let root = page.root();
    let dot = page.layout.tree.children(root)[0];
    page.layout.tree.put(dot, Frame { x: 10., y: 10., width: 30., height: 30. });
    let y = Input::List(&[Input::Double(0.0), Input::Double(10.0)]);
    let op = Input::List(&[Input::Double(1.0), Input::Double(0.0)]);
    animate(
        &mut page,
        dot,
        &[
            ("y", y),
            ("opacity", op),
            ("duration", Input::Double(0.12)),
            ("since", Input::Double(100.0)),
        ],
    );

    let mut scene = Scene::default();
    let size = Size { width: 420., height: 100. };
    page.scene_at(Stage::at(10.0), size, Grid::default(), &mut scene);
    assert!(
        scene.wake.is_some_and(|w| (w - 90.0).abs() < 1e-6),
        "expected wake near 90.0s, got {:?}",
        scene.wake
    );
    page.scene_at(Stage::at(100.05), size, Grid::default(), &mut scene);
    assert!(scene.wake.is_some_and(|w| w <= FRAME + 1e-6));
    page.scene_at(Stage::at(100.2), size, Grid::default(), &mut scene);
    assert_eq!(scene.wake, None);
}

fn animate(page: &mut PageLayout, e: u32, fields: &[(&str, Input<'_>)]) {
    use crate::display::keyframes::Keyframes;
    use crate::values::{Arena, Values};

    let constants = crate::binary::Constants::default();
    let mut arena = Arena::default();
    let value = Input::Record(fields).value(&constants, &mut arena).unwrap();
    let values = Values { constants: &constants, arena: &arena };
    let keys = Keyframes::read(values, &mut page.theme, value, &page.limits).unwrap();
    let motions = Motions { keyframes: Some(keys.into()), ..Default::default() };
    page.effects.insert(e, Effects { motions: Some(motions), ..Default::default() }.into());
    page.layout.tree.forget_reach(e);
}

fn shaded(stops: &[(f64, &str)], fields: &[(&str, Input<'_>)]) -> (PageLayout, u32) {
    use crate::display::effects::{Shades, Shape};

    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    animate(&mut page, dot, fields);
    let given: Vec<_> = stops.iter().map(|&(at, name)| (at, page.theme.ink(name, true))).collect();
    let mut sorted = given.clone();
    crate::display::effects::in_order(&mut sorted);
    let mut fx = page.effects.remove(&dot).unwrap();
    std::sync::Arc::make_mut(&mut fx).gradient = Some(Shades {
        shape: Shape::Conic { center: [0.5; 2], angle: 0. }, stops: sorted, given: Some(given.into()),
    });
    page.effects.insert(dot, fx);
    (page, dot)
}

fn shown_stops(page: &mut PageLayout, scene: &mut Scene, time: f64) -> Vec<(f64, [f64; 4])> {
    page.scene_at(Stage::at(time), Size { width: 420., height: 300. }, Grid::default(), scene);
    let [gradient] = scene.gradients[..] else { panic!("one gradient") };
    let stops = gradient.stops.slice(&scene.stops).unwrap();
    stops.iter().map(|&(at, color)| (at, color.map(|part| (part * 1000.).round() / 1000.))).collect()
}

const RED: [f64; 4] = [1., 0., 0., 1.];
const BLUE: [f64; 4] = [0., 0., 1., 1.];
const CLEAR_GREEN: [f64; 4] = [0., 1., 0., 0.];

#[test]
fn keyframes_mix_the_straight_colors_of_a_gradient_and_give_them_back() {
    let [first, second] = [["#ff0000", "#0000ff"], ["#00ff0000", "#ff0000"]].map(|row| row.map(Input::Text));
    let frames = [Input::List(&first), Input::List(&second)];
    let (mut page, _) = shaded(&[(0., "#0000ff"), (1., "#0000ff")], &[
        ("gradientColors", Input::List(&frames)), ("duration", Input::Double(1.)), ("curve", Input::Text("linear")),
    ]);
    let mut scene = Scene::default();
    assert_eq!(shown_stops(&mut page, &mut scene, 0.), [(0., RED), (1., BLUE)]);
    assert!(scene.missing.is_empty());
    assert_eq!(shown_stops(&mut page, &mut scene, 0.5), [(0., [0.5, 0.5, 0., 0.5]), (1., [0.5, 0., 0.5, 1.])]);
    assert!(scene.wake.is_some_and(|wake| wake <= FRAME));
    assert_eq!(shown_stops(&mut page, &mut scene, 1.), [(0., BLUE), (1., BLUE)]);
    assert_eq!(scene.wake, None);
}

#[test]
fn moving_gradient_stops_keep_their_own_colors_when_they_pass_each_other() {
    let rows = [[0., 1.], [1., 0.]].map(|row| row.map(Input::Double));
    let frames = [Input::List(&rows[0]), Input::List(&rows[1])];
    let (mut page, _) = shaded(&[(0.8, "#ff0000"), (0.2, "#0000ff")], &[
        ("gradientStops", Input::List(&frames)), ("duration", Input::Double(1.)), ("curve", Input::Text("linear")),
    ]);
    let mut scene = Scene::default();
    assert_eq!(shown_stops(&mut page, &mut scene, 0.), [(0., RED), (1., BLUE)]);
    assert_eq!(shown_stops(&mut page, &mut scene, 0.75), [(0.25, BLUE), (0.75, RED)]);
    assert_eq!(shown_stops(&mut page, &mut scene, 2.), [(0.2, BLUE), (0.8, RED)]);
}

#[test]
fn gradient_frames_that_do_not_fit_the_gradient_change_nothing() {
    let colors = ["#ff0000", "#0000ff", "#ff0000"].map(Input::Text);
    let uneven = [Input::List(&colors[..2]), Input::List(&colors)];
    let longer = [Input::List(&colors), Input::List(&colors)];
    for frames in [&uneven, &longer] {
        let (mut page, _) = shaded(&[(0., "#ff0000"), (1., "#0000ff")], &[
            ("gradientColors", Input::List(frames)), ("duration", Input::Double(1.)),
        ]);
        assert_eq!(shown_stops(&mut page, &mut Scene::default(), 0.5), [(0., RED), (1., BLUE)]);
    }
}

#[test]
fn a_still_repeating_gradient_requests_no_frames_and_the_mac_plays_its_own() {
    let colors = ["#00ff0000", "#ff0000"].map(Input::Text);
    let other = ["#ff0000", "#ff0000"].map(Input::Text);
    let still = [Input::List(&colors), Input::List(&colors)];
    let moving = [Input::List(&colors), Input::List(&other)];
    let page = |frames: &[Input<'_>]| shaded(&[(0., "#ff0000"), (1., "#0000ff")], &[
        ("gradientColors", Input::List(frames)), ("duration", Input::Double(1.)), ("repeat", Input::Bool(true)),
    ]);
    let mut scene = Scene::default();
    let (mut quiet, _) = page(&still);
    assert_eq!(shown_stops(&mut quiet, &mut scene, 0.5), [(0., CLEAR_GREEN), (1., RED)]);
    assert_eq!(scene.wake, None);
    let (mut native, dot) = page(&moving);
    native.set_native_loops(true);
    let mut scene = Scene::default();
    assert_eq!(shown_stops(&mut native, &mut scene, 0.5), [(0., RED), (1., BLUE)]);
    assert_eq!((scene.wake, &scene.missing[..]), (None, &[(dot, crate::display::effects::key::KEYFRAMES)][..]));
}

#[test]
fn keyframes_drive_the_stroke_of_a_mask_without_drawing_a_border() {
    use crate::display::{Cap, Join, MaskOperand};

    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    let end = Input::List(&[Input::Int(0), Input::Int(1)]);
    let width = Input::List(&[Input::Int(2), Input::Int(6)]);
    animate(&mut page, dot, &[
        ("strokeEnd", end), ("lineWidth", width), ("duration", Input::Double(1.0)), ("curve", Input::Text("linear")),
    ]);
    let mut fx = page.effects.remove(&dot).unwrap();
    std::sync::Arc::make_mut(&mut fx).extra_mut().mask = Some(Box::new(MaskOperand::Path {
        trim: None, data: "M0 0 L12 12".into(), outline: vec![], stroke: 8., cap: Cap::Round, join: Join::Round, even_odd: false,
    }));
    page.effects.insert(dot, fx);
    let size = Size { width: 420., height: 300. };
    let mut scene = Scene::default();
    for (time, width) in [(0., 2.), (0.5, 4.), (1., 8.)] {
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        let MaskOperand::Path { stroke, trim, .. } = scene.masks[0] else { panic!() };
        if time < 1. {
            let [start, end] = trim.unwrap();
            assert_eq!(start, 0.);
            assert!((end - time).abs() < 1e-5);
        } else {
            assert_eq!(trim, None);
        }
        assert!((stroke - width).abs() < 1e-5, "stroke {stroke} at {time}");
        assert!(!scene.commands.iter().any(|c| c.element == dot && matches!(c.step, Step::Border { .. })));
    }
}

#[test]
fn a_new_path_mask_starts_its_existing_stroke_keyframes() {
    use crate::display::{Cap, Join, MaskOperand};

    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    let end = Input::List(&[Input::Int(0), Input::Int(1)]);
    animate(&mut page, dot, &[
        ("strokeEnd", end), ("duration", Input::Double(1.0)), ("curve", Input::Text("linear")),
    ]);
    let size = Size { width: 420., height: 300. };
    let mut scene = Scene::default();
    page.scene_at(Stage::at(2.), size, Grid::default(), &mut scene);
    assert!(scene.masks.is_empty());

    let mut fx = page.effects.remove(&dot).unwrap();
    std::sync::Arc::make_mut(&mut fx).extra_mut().mask = Some(Box::new(MaskOperand::Path {
        trim: None, data: "M0 0 L12 12".into(), outline: vec![], stroke: 4., cap: Cap::Round, join: Join::Round, even_odd: false,
    }));
    page.effects.insert(dot, fx);
    page.repaint(dot);
    for (time, end) in [(5., 0.), (5.5, 0.5)] {
        scene = Scene::default();
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        let MaskOperand::Path { trim: Some([start, actual]), .. } = scene.masks[0] else { panic!("missing animated mask at {time}") };
        assert_eq!(start, 0.);
        assert!((actual - end).abs() < 1e-5);
    }
}

#[test]
fn returning_path_mask_keeps_the_phase_of_its_repeating_stroke() {
    use crate::display::{Cap, Join, MaskOperand};

    let mut page = repeaters(1);
    let root = page.root();
    let dot = page.layout.tree.children(root)[0];
    let end = Input::List(&[Input::Int(0), Input::Int(1)]);
    animate(&mut page, dot, &[
        ("strokeEnd", end), ("duration", Input::Double(1.0)), ("repeat", Input::Bool(true)), ("curve", Input::Text("linear")),
    ]);
    let mut fx = page.effects.remove(&dot).unwrap();
    std::sync::Arc::make_mut(&mut fx).extra_mut().mask = Some(Box::new(MaskOperand::Path {
        trim: None, data: "M0 0 L12 12".into(), outline: vec![], stroke: 4., cap: Cap::Round, join: Join::Round, even_odd: false,
    }));
    page.effects.insert(dot, fx);
    let size = Size { width: 420., height: 300. };
    page.scene_at(Stage::at(0.0), size, Grid::default(), &mut Scene::default());
    page.layout.tree.set_children(root, &[]);
    page.scene_at(Stage::at(0.5), size, Grid::default(), &mut Scene::default());
    page.layout.tree.set_children(root, &[dot]);
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.75), size, Grid::default(), &mut scene);
    let MaskOperand::Path { trim: Some([_, end]), .. } = scene.masks[0] else { panic!("missing animated mask") };
    assert!((end - 0.75).abs() < 1e-5, "phase {end}");
}

#[test]
fn either_the_parent_or_the_dot_can_move_into_view() {
    for parent in [false, true] {
        let mut page = repeaters(1);
        let root = page.root();
        let dot = page.layout.tree.children(root)[0];
        let mover = if parent { root } else { dot };
        let y = Input::List(&[Input::Int(0), Input::Int(-180), Input::Int(0)]);
        animate(&mut page, mover, &[("y", y), ("repeat", Input::Bool(true))]);
        let mut scene = Scene::default();
        let size = Size { width: 420., height: 100. };
        for time in [0., 0.001, 0.002, 0.5] {
            page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
            assert_eq!(scene.wake, Some(FRAME));
            assert_eq!(scene.commands.iter().any(|c| c.element == dot), time == 0.5);
            if parent && time == 0.002 {
                assert_eq!(page.movers.naps.skipped, 1);
            }
        }
    }
}

#[test]
fn distant_keyframes_keep_waking_for_visible_extremes_and_page_work() {
    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    let size = Size { width: 420., height: 100. };
    let repeat = ("repeat", Input::Bool(true));
    let fade = ("opacity", Input::List(&[Input::Int(0), Input::Int(1)]));
    let curve = Input::List(&[Input::Int(0), Input::Int(6), Input::Int(1), Input::Int(6)]);
    for fields in [
        &[fade][..],
        &[fade, repeat, ("events", Input::List(&[]))],
        &[("scale", Input::List(&[Input::Int(1), Input::Int(40)])), repeat],
        &[("y", Input::List(&[Input::Int(0), Input::Int(-30)])), ("yCurve", curve), repeat],
        &[("blur", Input::List(&[Input::Int(0), Input::Int(50)])), repeat],
    ] {
        animate(&mut page, dot, fields);
        let mut scene = Scene::default();
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        assert_eq!(scene.wake, Some(FRAME), "{fields:?}");
    }
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.8), size, Grid::default(), &mut scene);
    assert!(scene.commands.iter().any(|c| matches!(c.step, Step::Group { effect: Effect::Blur(40.), .. })));
    let frame = page.layout.n(dot).frame;
    page.layout.tree.put(dot, Frame { width: 260., ..frame });
    animate(&mut page, dot, &[("rotation", Input::List(&[Input::Int(0), Input::Int(90)])), repeat]);
    page.scene_at(Stage::at(1.), size, Grid::default(), &mut scene);
    assert_eq!(scene.wake, Some(FRAME));
}

#[test]
fn repeats_cannot_hide_a_transition_on_the_same_dot() {
    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    let mut fx = page.effects.remove(&dot).unwrap();
    std::sync::Arc::make_mut(&mut fx).motions.as_mut().unwrap().duration = 0.5;
    page.effects.insert(dot, fx);
    let size = Size { width: 420., height: 100. };
    for (time, opacity, wake) in [(0., 1., None), (0.1, 0.5, Some(FRAME)), (1., 0.5, None)] {
        page.paints[dot as usize].opacity = opacity;
        let mut scene = Scene::default();
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        assert_eq!(scene.wake, wake);
    }
}

#[test]
fn random_windows_match_a_scene_that_always_wakes() {
    let (mut page, mut reference) = (repeaters(20), repeaters(20));
    let (mut scene, mut always) = (Scene::default(), Scene::default());
    let mut seed = 7_u64;
    let mut next = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 32) % 700
    };
    for e in page.layout.tree.children(page.root()).to_vec() {
        let frame = Frame { x: 10., y: 210. + next() as f64, width: 12., height: 12. };
        page.layout.tree.put(e, frame);
        reference.layout.tree.put(e, frame);
    }
    let mut rested = 0;
    for tick in 0..200 {
        let stage = Stage::at(tick as f64 * FRAME);
        let size = Size { width: 420., height: next() as f64 + 1. };
        page.scene_at(stage, size, Grid::default(), &mut scene);
        reference.scene_at(stage, size, Grid::default(), &mut always);
        for reach in &mut reference.reaches {
            reach.still = EVERYWHERE;
        }
        assert_eq!(scene.commands, always.commands, "tick {tick}");
        rested += usize::from(scene.wake.is_none() && always.wake.is_some());
    }
    assert!(rested > 0);
}

#[test]
fn invisible_repeats_rejoin_the_continuously_drawn_scene() {
    let (mut page, mut reference) = (repeaters(20), repeaters(20));
    let (mut scene, mut always) = (Scene::default(), Scene::default());
    let root = page.root();
    let full = Size { width: 420., height: 800. };
    let mut skips = 0;
    for (i, time) in [0., 0.1, 0.2, 0.3, 10.1, 11., 11.1, 11.2, 12.8].into_iter().enumerate() {
        let clipped = (1..=3).contains(&i);
        let hidden = (5..=7).contains(&i);
        page.paints[root as usize].clips = clipped;
        page.paints[root as usize].opacity = if hidden { 0. } else { 1. };
        let height = if clipped { 100. } else { full.height };
        page.layout.tree.put(root, Frame { x: 0., y: 0., width: full.width, height });
        let stage = Stage::at(time);
        page.scene_at(stage, Size { width: full.width + i as f64, ..full }, Grid::default(), &mut scene);
        reference.scene_at(stage, full, Grid::default(), &mut always);
        skips += page.movers.naps.skipped;
        if clipped || hidden {
            assert_eq!(scene.wake, None);
        } else {
            assert_eq!(scene.wake, Some(FRAME));
            assert_eq!(scene.commands, always.commands);
        }
    }
    assert!(skips >= 20);
    let dot = page.layout.tree.children(root)[0];
    page.effects.remove(&dot);
    for time in [13., 14.] {
        page.scene_at(Stage::at(time), full, Grid::default(), &mut Scene::default());
    }
    assert!(!page.movers.motions.contains_key(&dot));
}

#[test]
fn a_change_made_while_the_parent_was_hidden_is_over_when_it_returns() {
    let mut page = repeaters(1);
    let root = page.root();
    let dot = page.layout.tree.children(root)[0];
    let mut fx = page.effects.remove(&dot).unwrap();
    std::sync::Arc::make_mut(&mut fx).motions.as_mut().unwrap().duration = 0.5;
    page.effects.insert(dot, fx);
    let size = Size { width: 420., height: 800. };
    let shows = |page: &mut PageLayout, time| {
        page.scene_at(Stage::at(time), size, Grid::default(), &mut Scene::default());
        page.movers.shown(dot).map(|shown| shown.border)
    };
    page.paints[dot as usize].border = 1.;
    assert_eq!(shows(&mut page, 0.), Some(1.));
    page.paints[root as usize].opacity = 0.;
    shows(&mut page, 0.1);
    page.paints[dot as usize].border = 5.;
    shows(&mut page, 0.2);
    page.paints[root as usize].opacity = 1.;
    assert_eq!(shows(&mut page, 3.), Some(5.));
    page.paints[dot as usize].border = 1.;
    shows(&mut page, 3.1);
    assert!((1.01..4.99).contains(&shows(&mut page, 3.3).unwrap()));
}

#[test]
fn a_change_inside_a_strip_just_outside_the_window_keeps_its_time() {
    for (y, follows) in [(210., true), (-50., true), (270., false), (-90., false)] {
        let mut page = repeaters(2);
        let root = page.root();
        let [strip, dot] = page.layout.tree.children(root)[..] else { panic!() };
        let mut fx = page.effects.remove(&dot).unwrap();
        let motions = std::sync::Arc::make_mut(&mut fx).motions.as_mut().unwrap();
        motions.duration = 0.5;
        page.effects.insert(dot, fx);
        page.effects.remove(&strip);
        page.paints[strip as usize].clips = true;
        page.layout.tree.set_children(root, &[strip]);
        page.layout.tree.set_children(strip, &[dot]);
        page.layout.tree.put(strip, Frame { x: 10., y, width: 40., height: 20. });
        page.layout.tree.put(dot, Frame { x: 4., y: 4., width: 12., height: 12. });
        page.paints[dot as usize].border = 1.;
        let show = |page: &mut PageLayout, time| {
            let size = Size { width: 420., height: 200. };
            page.scene_at(Stage::at(time), size, Grid::default(), &mut Scene::default());
            page.movers.shown(dot).map(|shown| shown.border)
        };
        show(&mut page, 0.);
        page.paints[dot as usize].border = 5.;
        page.movers.naps = Default::default();
        show(&mut page, 0.1);
        let middle = show(&mut page, 0.3);
        assert_eq!(middle.is_some_and(|border| (1.01..4.99).contains(&border)), follows, "{y} {middle:?}");
    }
}

#[test]
fn a_moving_path_of_its_own_size_stays_awake() {
    let mut page = repeaters(1);
    let dot = page.layout.tree.children(page.root())[0];
    let size = Size { width: 420., height: 100. };
    let paths = Input::List(&[Input::Text("M0 0 L10 0 L10 10 Z"), Input::Text("M0 -190 L10 -190 L10 -100 Z")]);
    animate(&mut page, dot, &[("path", paths), ("repeat", Input::Bool(true))]);
    for own in [false, true] {
        let mut fx = page.effects.remove(&dot).unwrap();
        std::sync::Arc::make_mut(&mut fx).original_size = own;
        page.effects.insert(dot, fx);
        page.layout.tree.forget_reach(dot);
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut Scene::default());
        assert_eq!(page.reaches[dot as usize].still == EVERYWHERE, own);
    }
}

struct Rows {
    pages: [PageLayout; 2],
    scenes: [Scene; 2],
    root: u32,
    dots: Vec<u32>,
    time: f64,
}

impl Rows {
    fn new(count: usize) -> Self {
        let mut pages = [repeaters(count), repeaters(count)];
        let root = pages[0].root();
        let dots = pages[0].layout.tree.children(root).to_vec();
        for page in &mut pages {
            page.layout.right_to_left = false;
            for &dot in &dots {
                page.layout.tree.m(dot).bits &= !(bit::MIRRORED | bit::RTL);
                page.effects.insert(dot, eased(0.4).into());
            }
        }
        Self { pages, scenes: Default::default(), root, dots, time: 0. }
    }

    fn edit(&mut self, e: u32, change: impl Fn(&mut PageLayout)) {
        for page in &mut self.pages {
            change(page);
            page.layout.tree.forget_reach(e);
            page.repaint(e);
        }
    }

    fn pose(&mut self, e: u32, pose: Pose) {
        self.edit(e, |page| _ = page.poses.insert(e, pose));
    }

    fn scroll(&mut self, [x, y]: [f64; 2]) {
        for page in &mut self.pages {
            let frame = page.layout.n(self.root).frame;
            page.layout.tree.put(self.root, Frame { x, y, ..frame });
        }
    }

    fn draws(&self, e: u32) -> bool {
        self.scenes[0].commands.iter().any(|command| command.element == e)
    }

    fn show(&mut self, story: &str) -> usize {
        self.time += FRAME;
        let size = Size { width: 420., height: 300. };
        self.pages[1].movers.naps.key = None;
        for (page, scene) in self.pages.iter_mut().zip(&mut self.scenes) {
            page.layout.tree.own_scroll(self.root).lead = self.time;
            page.scene_at(Stage::at(self.time), size, Grid::default(), scene);
        }
        let [skips, never] = &self.scenes;
        assert_eq!(skips.commands, never.commands, "at {} after {story}", self.time);
        assert_eq!(skips.wake, never.wake, "at {} after {story}", self.time);
        let [skips, never] = self.pages.each_ref().map(|page| page.movers.motions.keys().collect::<BTreeSet<_>>());
        assert_eq!(skips, never, "at {} after {story}", self.time);
        self.pages[0].movers.naps.skipped
    }
}

fn eased(duration: f64) -> Effects {
    Effects { motions: Some(Motions { duration, ..Default::default() }), ..Default::default() }
}

#[test]
fn rounded_clips_use_circular_corners_while_the_radii_interpolate() {
    let mut page = repeaters(2);
    let root = page.root();
    let [panel, dot] = page.layout.tree.children(root)[..] else { panic!() };
    page.layout.tree.m(panel).kind = Kind::ZStack;
    page.layout.tree.set_children(root, &[panel]);
    page.layout.tree.set_children(panel, &[dot]);
    page.layout.tree.put(panel, Frame { x: 10., y: 10., width: 48., height: 48. });
    page.layout.tree.put(dot, Frame { x: 4., y: 4., width: 12., height: 12. });
    page.paints[panel as usize].clips = true;
    let set_radius = |page: &mut PageLayout, radius| {
        let corners = Corners { radii: [radius; 4], smooth: true, proportional: false, is_stroked: false };
        page.effects.insert(panel, Effects { corners: Some(corners), ..eased(0.5) }.into());
        page.repaint(panel);
    };
    let show_clip = |page: &mut PageLayout, time| {
        let mut scene = Scene::default();
        let size = Size { width: 420., height: 300. };
        page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
        scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Clip(shell), .. } if command.element == panel => Some(shell),
            _ => None,
        }).unwrap()
    };
    set_radius(&mut page, 12.);
    let rest = show_clip(&mut page, 0.);
    assert_eq!((rest.radii, rest.smooth), ([12.; 4], true));

    set_radius(&mut page, 4.);
    let first = show_clip(&mut page, 0.1);
    assert_eq!((first.radii, first.smooth), ([12.; 4], false));
    let middle = show_clip(&mut page, 0.3);
    assert!((4.0..12.0).contains(&middle.radii[0]));
    assert!(!middle.smooth);
    let end = show_clip(&mut page, 0.7);
    assert_eq!((end.radii, end.smooth), ([4.; 4], true));
}

fn aside(offset: [f64; 2]) -> Pose {
    Pose { offset, ..Default::default() }
}

#[test]
fn an_offset_row_sleeps_on_both_sides_of_the_window_and_is_seen_between_them() {
    for (x, y, away) in [(200., 380., [0., 200.]), (200., -90., [0., -200.]), (500., 150., [200., 0.]), (-90., 150., [-200., 0.])] {
        for nested in [false, true] {
            let place = format!("{away:?} nested {nested}");
            let mut rows = Rows::new(2);
            let (root, dots) = (rows.root, rows.dots.clone());
            let [outer, dot] = dots[..] else { panic!() };
            for page in &mut rows.pages {
                page.layout.tree.set_children(root, &[if nested { outer } else { dot }]);
                if nested {
                    page.layout.tree.set_children(outer, &[dot]);
                    page.layout.tree.put(outer, Frame { x, y, width: 12., height: 12. });
                }
                let [x, y] = if nested { [0.; 2] } else { [x, y] };
                page.layout.tree.put(dot, Frame { x, y, width: 12., height: 12. });
            }
            rows.pose(dot, aside(away));
            (0..2).for_each(|_| _ = rows.show(&place));
            assert_eq!(rows.show(&place), 1, "{place}");

            for (from, to) in [(0, 40), (40, 0)] {
                let mut seen = 0;
                for step in 0..=40 {
                    let share = (from + (to - from) * step / 40) as f64 / 40.;
                    rows.scroll(away.map(|v| -v * 6. * share));
                    rows.show(&place);
                    seen += usize::from(rows.draws(dot));
                }
                assert!(seen > 8, "{place} from {from}: {seen}");
                assert!(!rows.draws(dot));
                assert_eq!(rows.show(&place), 1, "{place} at {to}");
            }

            rows.pose(dot, aside(away.map(|v| -v * 0.75)));
            let seen = (0..40).filter(|_| {
                rows.show(&place);
                rows.scenes[0].wake.is_some() && rows.draws(dot)
            });
            assert!(seen.count() > 5, "{place} moved in");
        }
    }
}

#[test]
fn a_dot_that_sleeps_outside_moves_again_when_its_clock_goes_back() {
    let mut rows = Rows::new(2);
    let (root, dots) = (rows.root, rows.dots.clone());
    let [outer, dot] = dots[..] else { panic!() };
    let way = [Input::Double(-600.), Input::Double(0.)];
    for page in &mut rows.pages {
        page.layout.tree.set_children(root, &[outer]);
        page.layout.tree.set_children(outer, &[dot]);
        page.layout.tree.put(outer, Frame { x: 200., y: 150., width: 12., height: 12. });
        page.layout.tree.put(dot, Frame { x: 0., y: 600., width: 12., height: 12. });
        animate(page, dot, &[("y", Input::List(&way)), ("duration", Input::Double(0.2))]);
    }
    rows.show("the start");
    assert!(rows.draws(dot));
    (0..30).for_each(|_| _ = rows.show("the end"));
    assert!(!rows.draws(dot) && rows.scenes[0].wake.is_none());
    assert!(rows.show("the end") > 0);
    for page in &mut rows.pages {
        page.follow_clock(outer, -0.5);
        page.effects.insert(outer, Effects { time_offset: -0.5, ..Default::default() }.into());
    }
    rows.show("its clock went back");
    assert!(rows.draws(dot) && rows.scenes[0].wake.is_some());
}

#[test]
fn a_dot_that_wakes_its_row_lets_the_others_sleep_on() {
    let mut rows = Rows::new(8);
    let (root, dots) = (rows.root, rows.dots.clone());
    let [before, row, a, b, group, c, d, e] = dots[..] else { panic!() };
    for page in &mut rows.pages {
        let tree = &mut page.layout.tree;
        tree.set_children(root, &[before, row]);
        tree.set_children(row, &[a, b, group, e]);
        tree.set_children(group, &[c, d]);
        for e in [before, row] {
            tree.put(e, Frame { x: 200., y: 900., width: 12., height: 12. });
        }
    }
    (0..3).for_each(|_| _ = rows.show("the start"));
    for (step, (dot, others)) in [(a, 3), (b, 3), (c, 4), (d, 4), (e, 3), (group, 5)].into_iter().enumerate() {
        let story = format!("{dot} moves");
        assert_eq!(rows.show(&story), 2);
        rows.pose(before, aside([0., 50. * (step % 2) as f64 + 50.]));
        (0..3).for_each(|_| assert_eq!(rows.show(&story), 1, "{story}"));
        rows.pose(dot, aside([0., 40.]));
        (0..5).for_each(|_| assert_eq!(rows.show(&story), others, "{story}"));
        (0..30).for_each(|_| _ = rows.show(&story));
    }
}

#[test]
fn what_has_no_sure_bounds_counts_as_near() {
    let still = |change: &dyn Fn(&mut PageLayout, u32)| {
        let mut rows = Rows::new(1);
        let dot = rows.dots[0];
        rows.pose(dot, aside([0., 200.]));
        rows.edit(dot, |page| change(page, dot));
        rows.show("");
        rows.pages[0].reaches[dot as usize].still
    };
    let sure = still(&|_, _| {});
    for (side, expected) in sure.into_iter().zip([10. - 61., 200. - 61., 22. + 61., 412. + 61.]) {
        assert!((side - expected).abs() < 0.1, "{sure:?}");
    }
    let posed = |pose: Pose| still(&|page, dot| _ = page.poses.insert(dot, pose));
    assert_eq!(posed(Pose { rotation: 35., ..Default::default() }), EVERYWHERE);
    assert_eq!(posed(aside([0., 1e300])), EVERYWHERE);
    let copied = still(&|page, dot| {
        let copies = Replicas { count: 3, offset: [0.; 2], rotation: 12., scale: 1., delay: 0., opacity_step: 0. };
        let mut fx = eased(0.4);
        fx.extra_mut().replicas = Some(Box::new(copies));
        page.effects.insert(dot, fx.into());
    });
    assert_eq!(copied, EVERYWHERE);
    for (offset, near) in [([0., 200.], false), ([200., 0.], true)] {
        let mirrored = still(&|page, dot| {
            page.layout.right_to_left = true;
            page.poses.insert(dot, aside(offset));
        });
        assert_eq!(mirrored == EVERYWHERE, near);
    }
}

#[test]
fn random_offsets_never_hide_what_can_be_seen() {
    let mut seed = 5_u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % n
    };
    let mut asleep_beside_drawn = 0;
    for round in 0..150 {
        let mut rows = Rows::new(6);
        let (root, dots) = (rows.root, rows.dots.clone());
        let mut story = format!("round {round}\n");
        let mut inside = vec![Vec::new(); dots.len() + 1];
        for (index, &dot) in dots.iter().enumerate() {
            let parent = next(index as u64 + 1) as usize;
            inside[parent].push(dot);
            let span = if parent == 0 { 1200 } else { 60 };
            let [x, y] = [0, 1].map(|_| next(span) as f64 - span as f64 / 3.);
            let frame = Frame { x, y, width: 4. + next(60) as f64, height: 4. + next(60) as f64 };
            story += &format!("{dot} in {parent} at {frame:?}\n");
            rows.pages.iter_mut().for_each(|page| page.layout.tree.put(dot, frame));
        }
        for (parent, children) in std::iter::once(&root).chain(&dots).zip(&inside) {
            rows.pages.iter_mut().for_each(|page| page.layout.tree.set_children(*parent, children));
        }
        let mut at = [0.; 2];
        for _ in 0..40 {
            let e = dots[next(6) as usize];
            match next(9) {
                0..=2 => {
                    let pose = Pose {
                        offset: [next(900) as f64 - 450., next(900) as f64 - 450.].map(|v| if v.abs() < 100. { 0. } else { v }),
                        scale: if next(3) == 0 { [next(30) as f64 / 10., 0.5 + next(20) as f64 / 10., next(40) as f64 / 10. - 2.] } else { [1.; 3] },
                        rotation: [0., 0., 0., 180., 35.][next(5) as usize],
                        flips: false,
                    };
                    story += &format!("{e} {pose:?}\n");
                    rows.pose(e, pose);
                }
                3 => {
                    let mut fx = eased([0., 0.1, 0.6][next(3) as usize]);
                    fx.blur = [0., 0., 12.][next(3) as usize];
                    if next(2) == 0 {
                        let offset = [next(60) as f64 - 30., next(60) as f64 - 30.];
                        fx.shadow = Some(crate::display::effects::Shadow { ink: crate::display::theme::Ink::UNKNOWN, radius: next(9) as f64, opacity: 0.8, offset, follows_content: false });
                    }
                    story += &format!("{e} blur {} shadow {:?}\n", fx.blur, fx.shadow);
                    rows.edit(e, |page| _ = page.effects.insert(e, fx.clone().into()));
                }
                4 => {
                    let far = Input::List(&[Input::Int(0), Input::Int(next(600) as i64 - 300), Input::Int(0)]);
                    let name = ["x", "y"][next(2) as usize];
                    story += &format!("{e} {name} {far:?}\n");
                    rows.edit(e, |page| animate(page, e, &[(name, far)]));
                }
                _ => {
                    at = [at[0] + next(600) as f64 - 300., at[1] + next(600) as f64 - 300.];
                    if next(4) == 0 {
                        at = [0.; 2];
                    }
                    story += &format!("scroll to {at:?}\n");
                    rows.scroll(at);
                }
            }
            for _ in 0..1 + next(3) * next(30) {
                if next(3) == 0 {
                    at[next(2) as usize] += [7.5, -7.5][next(2) as usize];
                    rows.scroll(at);
                }
                let slept = rows.show(&story);
                asleep_beside_drawn += usize::from(slept > 0 && !rows.scenes[0].commands.is_empty());
            }
        }
    }
    assert!(asleep_beside_drawn > 10_000, "{asleep_beside_drawn}");
}

#[test]
fn random_cycles_never_hide_what_can_be_seen() {
    let mut seed = 11_u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % n
    };
    let mut asleep = 0;
    for round in 0..100 {
        let many = 1 + next(3) as usize;
        let (mut page, mut reference) = (repeaters(many), repeaters(many));
        let root = page.root();
        let dots = page.layout.tree.children(root).to_vec();
        let mut story = String::new();
        for &e in dots.iter().chain(next(4).eq(&0).then_some(&root)) {
            let v = |next: &mut dyn FnMut(u64) -> u64, span: f64, low: f64| Input::Double(low + next(1000) as f64 / 1000. * span);
            let names: [(&str, f64, f64); 9] = [("scale", 6., -1.), ("scaleX", 5., 0.), ("scaleY", 5., 0.), ("x", 400., -200.), ("y", 500., -250.), ("rotation", 720., -360.), ("blur", 20., 0.), ("width", 120., 0.), ("height", 160., 0.)];
            let mut lists = Vec::new();
            for (name, span, low) in names {
                if next(4) == 0 {
                    let count = 2 + next(3) as usize;
                    lists.push((name, (0..count).map(|_| v(&mut next, span, low)).collect::<Vec<_>>()));
                }
            }
            if lists.is_empty() { lists.push(("opacity", vec![Input::Int(0), Input::Int(1)])); }
            let mut fields: Vec<(&str, Input<'_>)> = lists.iter().map(|(name, list)| (*name, Input::List(list))).collect();
            fields.push(("duration", Input::Double(0.2 + next(20) as f64 / 10.)));
            fields.push(("repeat", Input::Bool(true)));
            if next(3) == 0 { fields.push(("autoreverses", Input::Bool(true))); }
            if next(3) == 0 { fields.push(("delay", Input::Double(next(30) as f64 / 10.))); }
            let curve: Vec<Input<'_>> = (0..4).map(|i| Input::Double(if i % 2 == 0 { next(100) as f64 / 100. } else { next(400) as f64 / 100. - 1.5 })).collect();
            if next(3) == 0 { fields.push(("curve", Input::List(&curve))); }
            let own: Vec<Input<'_>> = (0..4).map(|i| Input::Double(if i % 2 == 0 { next(100) as f64 / 100. } else { next(500) as f64 / 100. - 2. })).collect();
            if next(3) == 0 { fields.push(("yCurve", Input::List(&own))); }
            let pose = (next(3) == 0).then(|| Pose {
                offset: [next(200) as f64 - 100., next(300) as f64 - 150.],
                scale: [next(30) as f64 / 10., 0.5 + next(20) as f64 / 10., 0.5 + next(20) as f64 / 10.],
                rotation: if next(2) == 0 { next(360) as f64 } else { 0. },
                flips: next(4) == 0,
            });
            let shadow = (next(4) == 0).then(|| (next(20) as f64, [next(60) as f64 - 30., next(60) as f64 - 30.]));
            let frame = Frame { x: next(300) as f64, y: next(if round % 2 == 0 { 600 } else { 1800 }) as f64, width: 4. + next(60) as f64, height: 4. + next(60) as f64 };
            story += &format!("{e} {fields:?} {pose:?} {shadow:?} {frame:?}\n");
            for page in [&mut page, &mut reference] {
                animate(page, e, &fields);
                if let Some((radius, offset)) = shadow {
                    let mut fx = page.effects.remove(&e).unwrap();
                    std::sync::Arc::make_mut(&mut fx).shadow = Some(crate::display::effects::Shadow { ink: crate::display::theme::Ink::UNKNOWN, radius, opacity: 0.8, offset, follows_content: radius > 10. });
                    page.effects.insert(e, fx);
                }
                match pose { Some(pose) => _ = page.poses.insert(e, pose), None => _ = page.poses.remove(&e) }
                if e != root { page.layout.tree.put(e, frame); }
                page.layout.tree.forget_reach(e);
            }
        }
        let (mut scene, mut always) = (Scene::default(), Scene::default());
        let mut size = Size { width: 420., height: 60. + next(300) as f64 };
        let mut due = 0.;
        let mut fresh = true;
        for tick in 0..260 {
            let time = tick as f64 * FRAME;
            if next(40) == 0 { size.height = 60. + next(400) as f64; fresh = true; }
            for reach in &mut reference.reaches { reach.still = EVERYWHERE; }
            reference.scene_at(Stage::at(time), size, Grid::default(), &mut always);
            if fresh || due <= time + 1e-9 {
                page.scene_at(Stage::at(time), size, Grid::default(), &mut scene);
                due = scene.wake.map_or(f64::INFINITY, |wake| time + wake);
                fresh = false;
            } else {
                asleep += 1;
            }
            if due.is_infinite() || due <= time + FRAME + 1e-9 {
                let (mine, all) = (parts(&scene, size), parts(&always, size));
                for e in &dots {
                    let (mine, all) = (mine.get(e), all.get(e));
                    let differs = match (mine, all) {
                        (Some(a), Some(b)) => (a.1 || b.1) && a.0 != b.0,
                        (None, Some(b)) => b.1,
                        (Some(a), None) => a.1,
                        (None, None) => false,
                    };
                    assert!(!differs, "round {round} tick {tick} time {time} size {size:?} wake {:?} element {e}\n{mine:?}\n{all:?}\n{story}", scene.wake);
                }
            }
        }
    }
    assert!(asleep > 1000);
}

fn parts(scene: &Scene, size: Size) -> std::collections::HashMap<u32, (Vec<Step>, bool)> {
    use crate::display::Affine;
    let mut found = std::collections::HashMap::<u32, (Vec<Step>, bool)>::new();
    let mut open: Vec<(u32, Affine)> = Vec::new();
    for (i, command) in scene.commands.iter().enumerate() {
        while open.last().is_some_and(|(end, _)| *end as usize <= i) { open.pop(); }
        let mut step = command.step;
        let at = open.last().map_or(Affine::moved(0., 0.), |o| o.1);
        let mut area = None;
        match &mut step {
            Step::Group { effect, end } => {
                let own = if let Effect::Transform(t) = effect { t.then(at) } else { at };
                open.push((*end, own));
                *end = 0;
            }
            Step::Shadow { shell, offset, .. } => area = Some(Frame { x: shell.frame.x + offset[0], y: shell.frame.y + offset[1], ..shell.frame }),
            Step::Fill { shell, .. } | Step::Border { shell, .. } => area = Some(shell.frame),
            _ => {}
        }
        let part = found.entry(command.element).or_default();
        if let Some(area) = area {
            let b = at.bounds(area);
            part.1 |= b.x + b.width > 0.01 && b.y + b.height > 0.01 && b.x < size.width - 0.01 && b.y < size.height - 0.01 && b.width > 0.01 && b.height > 0.01;
        }
        part.0.push(step);
    }
    found
}

#[test]
#[ignore]
fn time_repeating_frames() {
    for count in [1, 20, 200] {
        for height in [100., 5000.] {
            let mut page = repeaters(count);
            let mut scene = Scene::default();
            let size = Size { width: 420., height };
            page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
            let batches = 1000 / count;
            println!("ready {count} {height} {batches}");
            if std::env::var_os("LOOM_MEASURE_CPU").is_some() {
                std::io::stdin().read_line(&mut String::new()).unwrap();
            }
            let start = std::time::Instant::now();
            let frames = requested_frames(&mut page, &mut scene, size, 10 * batches);
            println!("frames {} {:?}", frames / batches, start.elapsed() / batches as u32);
        }
    }
}

#[test]
fn an_animation_that_starts_outside_is_seen_in_its_middle() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.rest(90);
    assert!(pair.quiet() > 0);
    pair.go(Act::Do("all"));
    pair.rest(12);
    let before = pair.skips.known();
    pair.go(Act::Wheel(0, 230.0));
    assert!(pair.skips.known().iter().any(|e| before.contains(e)));
    assert!(pair.moving() > 3, "{}", pair.moving());
    pair.rest(90);
    assert_eq!(pair.moving(), 0);
}

#[test]
fn an_animation_that_ends_outside_has_ended_when_its_row_comes_back() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.go(Act::Wheel(0, 300.0));
    pair.rest(60);
    pair.go(Act::Do("all"));
    pair.rest(6);
    assert!(pair.moving() > 3);
    pair.go(Act::Wheel(0, 230.0));
    pair.rest(120);
    assert!(pair.quiet() > 0);
    pair.go(Act::Wheel(0, -230.0));
    assert_eq!(pair.moving(), 0);
    pair.go(Act::Do("all"));
    pair.rest(6);
    assert!(pair.moving() > 3);
}

#[test]
fn a_page_that_skips_draws_what_a_page_that_never_skips_draws() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    let (mut seed, mut stuck) = (7_u64, 0);
    let mut next = |count: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % count
    };
    for _ in 0..400 {
        let row = next(40) as i64;
        let act = match next(22) {
            0 | 1 => Act::Do("all"),
            2 => Act::Row("pick", row),
            3 => Act::Row("grow", row),
            4 => Act::Row("jump", row),
            5 => Act::Do("drop"),
            6 => Act::Row("hide", row),
            7 => Act::Do("paint"),
            8 => Act::Do("turn"),
            9 => Act::Do("beat"),
            10 => Act::Wear(next(2) == 0),
            11 => Act::Do("all"),
            12 => Act::Calm(next(2) == 0),
            13 => Act::Fit(300.0 + next(3) as f64 * 100.0),
            14 => Act::Sideways(next(3) as f64 * 9.0 - 9.0),
            15..=17 => Act::Wheel(0, next(500) as f64 - 250.0),
            _ => Act::Rest,
        };
        pair.go(act);
        for _ in 0..next(3) * next(40) {
            let by = [0.0, 6.5, -6.5, 0.0][next(4) as usize];
            pair.go(Act::Wheel(0, by));
            stuck += usize::from(pair.sticks());
        }
    }
    assert!(stuck > 200, "{stuck}");
    assert!(pair.skipped > 10_000, "{}", pair.skipped);
}

#[test]
fn keyframes_that_start_again_outside_are_seen_in_their_middle() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.go(Act::Wheel(0, 250.0));
    pair.rest(90);
    pair.go(Act::Wheel(0, 700.0));
    pair.rest(60);
    assert!(pair.quiet() > 0);
    pair.go(Act::Calm(true));
    pair.rest(3);
    pair.go(Act::Calm(false));
    pair.rest(12);
    pair.go(Act::Wheel(0, -700.0));
    assert!(pair.moving() > 0);
    pair.rest(60);
    assert_eq!(pair.moving(), 0);
}

#[test]
fn bodies_fall_on_outside_the_window() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.go(Act::Wheel(0, 620.0));
    pair.rest(10);
    pair.go(Act::Wheel(0, 700.0));
    pair.rest(30);
    assert!(pair.quiet() > 0);
    pair.go(Act::Wheel(0, -700.0));
    pair.rest(30);
}

#[test]
fn a_change_of_direction_or_an_animated_update_reaches_rows_that_just_left() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    for act in [Act::Do("turn"), Act::Row("jump", 1), Act::Do("turn"), Act::Row("jump", 3)] {
        for by in [330.0, 420.0] {
            pair.rest(60);
            pair.go(Act::Wheel(0, by));
            pair.go(act);
            pair.rest(60);
            assert!(pair.quiet() > 0);
            pair.go(Act::Wheel(0, -by));
        }
    }
}

#[test]
fn a_row_that_falls_asleep_as_a_borrowed_curve_ends_draws_like_one_that_never_sleeps() {
    let bytes = bytes(LENT);
    let mut pair = Pair::open(&bytes);
    let lent = |shown: &Shown<'_>| shown.page.movers.motions.values().filter(|motion| motion.lent).count();
    for turn in 0..6 {
        pair.go(Act::Do("paint"));
        for _ in 0..30 {
            pair.go(Act::Wheel(0, 1.0));
        }
        assert!(lent(&pair.skips) > 0 && lent(&pair.never) == 0, "{turn}");
        assert!(pair.skips.page.movers.naps.skipped > 0, "{turn}");
        pair.go(Act::Wheel(0, if turn % 2 == 0 { 120.0 } else { -200.0 }));
        pair.rest(3);
    }
}

#[test]
fn a_moving_effect_is_written_over_the_last_one_and_never_keeps_an_old_value() {
    let (mut page, mut fresh) = (repeaters(1), repeaters(1));
    let dot = page.layout.tree.children(page.root())[0];
    let size = Size { width: 420., height: 100. };
    let shadow = crate::display::effects::Shadow {
        ink: crate::display::theme::Ink::UNKNOWN,
        radius: 3.,
        opacity: 1.,
        offset: [0., 1.],
        follows_content: false,
    };
    let own = |page: &PageLayout| page.movers.motions[&dot].followed.as_deref().map(|(_, own)| std::sync::Arc::as_ptr(own));
    let mut kept = None;
    for at in 0..24 {
        for page in [&mut page, &mut fresh] {
            if at == 0 {
                page.layout.tree.put(dot, Frame { x: 40., y: 40., width: 12., height: 12. });
                animate(page, dot, &[("blur", Input::List(&[Input::Int(0), Input::Int(50)])), ("repeat", Input::Bool(true))]);
            }
            if at == 8 || at == 16 {
                let mut fx = page.effects.remove(&dot).unwrap();
                std::sync::Arc::make_mut(&mut fx).shadow = (at == 8).then_some(shadow);
                page.effects.insert(dot, fx);
            }
        }
        if let Some(motion) = fresh.movers.motions.get_mut(&dot) {
            motion.followed = None;
        }
        let mut drawn = [Scene::default(), Scene::default()];
        for (page, scene) in [&mut page, &mut fresh].into_iter().zip(&mut drawn) {
            page.scene_at(Stage::at(f64::from(at) * 0.11), size, Grid::default(), scene);
        }
        assert!(!drawn[0].commands.is_empty());
        assert_eq!(format!("{:?}", drawn[0].commands), format!("{:?}", drawn[1].commands), "{at}");
        let now = own(&page);
        assert!(now.is_some(), "{at}");
        let (base, _) = page.movers.motions[&dot].followed.as_deref().unwrap();
        assert!(std::sync::Arc::ptr_eq(base, page.effects.get(&dot).unwrap()), "{at}");
        if at % 8 != 0 {
            assert_eq!(now, kept, "{at}");
        }
        kept = now;
    }
}

#[test]
fn fading_in_starts_child_keyframes_when_the_document_matches_views() {
    for matches_views in [false, true] {
        let mut page = repeaters(2);
        let root = page.root();
        let [panel, dot] = page.layout.tree.children(root)[..] else { panic!() };
        page.layout.tree.m(panel).kind = Kind::ZStack;
        page.layout.tree.set_children(root, &[]);
        page.layout.tree.set_children(panel, &[dot]);
        page.layout.tree.put(panel, Frame { x: 10., y: 10., width: 48., height: 48. });
        page.layout.tree.put(dot, Frame { x: 4., y: 4., width: 12., height: 12. });
        page.effects.insert(panel, eased(0.2).into());
        let opacity = Input::List(&[Input::Int(0), Input::Int(1)]);
        animate(&mut page, dot, &[("opacity", opacity), ("duration", Input::Double(1.0))]);
        page.matching.matches_views = matches_views;
        let size = Size { width: 420., height: 300. };
        let mut scene = Scene::default();
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut scene);
        page.layout.tree.set_children(root, &[panel]);
        scene = Scene::default();
        page.entrances.inserted(panel, "fade", false);
        page.scene_at(Stage::at(0.1), size, Grid::default(), &mut scene);
        assert!(page.entrances.pose(panel).is_some());
        assert!(!scene.commands.iter().any(|c| c.element == dot));
        page.scene_at(Stage::at(0.6), size, Grid::default(), &mut scene);
        let shown = page.movers.shown(dot).unwrap();
        assert_eq!(shown.opacity > 0.0, matches_views);
    }
}

#[test]
fn fading_in_visits_the_chosen_and_visible_branch() {
    for (y, opacity, clips, overscan, visible) in [
        (0., 1., true, false, true),
        (400., 1., true, false, false),
        (0., 0., true, false, false),
        (120., 1., true, true, false),
        (400., 1., false, false, true),
    ] {
        let mut page = repeaters(5);
        let root = page.root();
        let [panel, group, other, clipper, dot] = page.layout.tree.children(root)[..] else { panic!() };
        page.layout.tree.m(panel).kind = Kind::Fits;
        page.layout.tree.m(group).kind = Kind::Group;
        page.layout.tree.m(clipper).kind = if overscan { Kind::Scroll } else { Kind::ZStack };
        page.layout.tree.set_children(root, &[]);
        page.layout.tree.set_children(panel, &[group]);
        page.layout.tree.set_children(group, &[other, clipper]);
        page.layout.tree.set_children(clipper, &[dot]);
        page.layout.tree.choose(panel, 1);
        page.layout.tree.put(panel, Frame { x: 10., y: 10., width: 48., height: 48. });
        page.layout.tree.put(clipper, Frame { x: 0., y, width: 48., height: 160. });
        page.layout.tree.put(other, Frame { x: 4., y: 4., width: 12., height: 12. });
        let dot_y = if overscan { 4. } else { 4. - y };
        page.layout.tree.put(dot, Frame { x: 4., y: dot_y, width: 12., height: 12. });
        page.paints[panel as usize].clips = true;
        page.paints[clipper as usize].clips = clips;
        if overscan {
            page.look_ahead(clipper, 1., 0.);
        }
        page.paints[clipper as usize].opacity = opacity;
        page.effects.insert(panel, eased(0.2).into());
        for child in [other, dot] {
            let opacity = Input::List(&[Input::Int(0), Input::Int(1)]);
            animate(&mut page, child, &[("opacity", opacity), ("duration", Input::Double(1.0))]);
        }
        let x = Input::List(&[Input::Int(0), Input::Int(1)]);
        animate(&mut page, clipper, &[("x", x), ("duration", Input::Double(1.0))]);
        page.matching.matches_views = true;
        let size = Size { width: 420., height: 300. };
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut Scene::default());
        page.layout.tree.set_children(root, &[panel]);
        page.entrances.inserted(panel, "fade", false);
        page.scene_at(Stage::at(0.1), size, Grid::default(), &mut Scene::default());
        assert_eq!(page.entrances.pose(panel).unwrap().opacity, 0.);
        assert!(page.movers.shown(other).is_none());
        assert!(page.movers.shown(clipper).is_some());
        assert_eq!(page.movers.shown(dot).is_some(), visible, "y={y} clips={clips} overscan={overscan}");
    }
}

#[test]
fn fading_in_advances_scene_panels_when_the_update_lends_motion() {
    for (nested, lending, is_native) in [
        (false, true, true), (true, true, true),
        (false, true, false), (true, true, false),
        (false, false, false), (true, false, false),
    ] {
        let mut page = repeaters(3);
        let root = page.root();
        let [panel, scene3d, mesh] = page.layout.tree.children(root)[..] else { panic!() };
        page.layout.tree.m(panel).kind = if nested { Kind::ZStack } else { Kind::Scene3D };
        page.layout.tree.m(scene3d).kind = Kind::Scene3D;
        page.layout.tree.set_children(root, &[]);
        page.layout.tree.set_children(panel, &[if nested { scene3d } else { mesh }]);
        if nested {
            page.layout.tree.set_children(scene3d, &[mesh]);
        }
        let frame = Frame { x: 10., y: 10., width: 48., height: 48. };
        for element in [panel, scene3d, mesh] {
            page.layout.tree.put(element, frame);
        }
        page.effects.insert(panel, eased(0.2).into());
        page.effects.remove(&scene3d);
        let x = Input::List(&[Input::Int(0), Input::Int(1)]);
        animate(&mut page, mesh, &[("x", x), ("duration", Input::Double(1.0))]);
        page.matching.matches_views = !lending;
        page.native_loops = is_native;
        let size = Size { width: 420., height: 300. };
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut Scene::default());
        page.layout.tree.set_children(root, &[panel]);
        page.entrances.inserted(panel, "fade", false);
        if lending {
            page.movers.updates.left.insert(mesh, frame);
            page.movers.lending = true;
        }
        page.scene_at(Stage::at(0.1), size, Grid::default(), &mut Scene::default());
        assert_eq!(page.entrances.pose(panel).unwrap().opacity, 0.);
        assert_eq!(page.movers.shown(mesh).is_some(), lending && is_native, "nested={nested} native={is_native}");
    }
}

fn view_with_a_turning_dot() -> (PageLayout, [u32; 3]) {
    let mut page = repeaters(3);
    let root = page.root();
    let [outer, panel, dot] = page.layout.tree.children(root)[..] else { panic!() };
    for e in [outer, panel] {
        page.layout.tree.m(e).kind = Kind::ZStack;
        page.layout.tree.put(e, Frame { x: 0., y: 0., width: 48., height: 48. });
        page.effects.remove(&e);
    }
    page.layout.tree.put(dot, Frame { x: 4., y: 4., width: 12., height: 12. });
    page.layout.tree.set_children(root, &[outer]);
    page.layout.tree.set_children(outer, &[]);
    page.layout.tree.set_children(panel, &[dot]);
    let turn = Input::List(&[Input::Int(0), Input::Int(360)]);
    animate(&mut page, dot, &[
        ("rotation", turn), ("duration", Input::Double(1.0)), ("repeat", Input::Bool(true)), ("curve", Input::Text("linear")),
    ]);
    (page, [outer, panel, dot])
}

#[test]
fn a_loop_in_an_entering_view_starts_when_the_view_is_first_seen() {
    for (leaves, leaves_with_outer, lends, is_native, matches_views, starts_unseen) in [
        (true, false, false, false, false, false),
        (false, true, false, false, false, false),
        (false, false, true, false, false, false),
        (true, true, true, false, false, false),
        (false, true, false, true, false, true),
        (false, false, true, true, false, true),
        (false, true, false, false, true, true),
    ] {
        let (mut page, [outer, panel, dot]) = view_with_a_turning_dot();
        page.native_loops = is_native;
        page.matching.matches_views = matches_views;
        for (e, _) in [(panel, leaves), (outer, leaves_with_outer)].iter().filter(|(_, leaves)| *leaves) {
            page.entrances.style(*e, "|fade/0.2");
        }
        let size = Size { width: 420., height: 300. };
        page.scene_at(Stage::at(0.), size, Grid::default(), &mut Scene::default());
        page.layout.tree.set_children(outer, &[panel]);
        page.entrances.inserted(panel, "fade/0.2", false);
        if lends {
            page.movers.updates.left.insert(outer, page.layout.n(outer).frame);
            page.movers.lending = true;
        }
        let mut scene = Scene::default();
        page.scene_at(Stage::at(0.1), size, Grid::default(), &mut scene);
        assert_eq!(page.entrances.pose(panel).unwrap().opacity, 0.);
        page.scene_at(Stage::at(0.2), size, Grid::default(), &mut scene);
        let angle = page.movers.shown(dot).unwrap().turn.angle;
        let expected = if starts_unseen { 36. } else { 0. };
        let case = format!("itself={leaves} outer={leaves_with_outer} lends={lends} native={is_native} matches={matches_views}");
        assert!((angle - expected).abs() < 1e-6, "{case}: {angle}");
        page.scene_at(Stage::at(0.3), size, Grid::default(), &mut scene);
        let angle = page.movers.shown(dot).unwrap().turn.angle;
        assert!((angle - expected - 36.).abs() < 1e-6, "{case}: {angle}");
    }
}

#[test]
fn a_loop_in_a_view_hidden_by_its_keyframes_starts_when_the_view_is_first_seen() {
    for (leaves, is_native, expected) in [(false, false, 0.), (true, false, 0.), (true, true, 216.)] {
        let (mut page, [outer, panel, dot]) = view_with_a_turning_dot();
        page.native_loops = is_native;
        page.layout.tree.set_children(outer, &[panel]);
        let opacity = Input::List(&[Input::Int(0), Input::Int(0), Input::Int(1)]);
        animate(&mut page, panel, &[("opacity", opacity), ("duration", Input::Double(1.0)), ("curve", Input::Text("linear"))]);
        if leaves {
            page.entrances.style(panel, "|fade/0.2");
        }
        let size = Size { width: 420., height: 300. };
        let mut scene = Scene::default();
        for tick in 0..=5 {
            page.scene_at(Stage::at(f64::from(tick) * 0.1), size, Grid::default(), &mut scene);
        }
        page.scene_at(Stage::at(0.6), size, Grid::default(), &mut scene);
        let angle = page.movers.shown(dot).unwrap().turn.angle;
        assert!((angle - expected).abs() < 1e-6, "leaves={leaves} native={is_native}: {angle}");
    }
}

fn view_with_a_ring(is_native: bool) -> (PageLayout, u32) {
    let (mut page, [outer, panel, ring]) = view_with_a_turning_dot();
    page.native_loops = is_native;
    page.layout.tree.set_children(outer, &[panel]);
    page.layout.tree.m(ring).kind = Kind::InfiniteProgress;
    let mut effects = Effects::default();
    effects.extra_mut().ring = Some(Default::default());
    page.effects.insert(ring, effects.into());
    (page, panel)
}

fn arc_at(tick: u32, page: &mut PageLayout, scene: &mut Scene) -> Option<String> {
    let time = f64::from(tick) * 0.1;
    page.scene_at(Stage::at(time), Size { width: 420., height: 300. + time }, Grid::default(), scene);
    scene.commands.iter().find_map(|command| match command.step {
        Step::Path { path, .. } => Some(format!("{:?}", scene.outline(path))),
        _ => None,
    })
}

#[test]
fn a_ring_uses_its_target_size_inside_the_animating_clip() {
    for is_native in [false, true] {
        let (mut page, panel) = view_with_a_ring(is_native);
        let ring = page.layout.tree.children(panel)[0];
        page.layout.tree.put(ring, Frame { x: 4., y: 4., width: 30., height: 24. });
        let width = Input::List(&[Input::Int(12), Input::Int(30)]);
        let height = Input::List(&[Input::Int(12), Input::Int(24)]);
        animate(&mut page, ring, &[
            ("width", width), ("height", height), ("duration", Input::Double(0.5)), ("curve", Input::Text("linear")),
        ]);
        let mut effects = page.effects.remove(&ring).unwrap();
        std::sync::Arc::make_mut(&mut effects).extra_mut().ring = Some(Default::default());
        page.effects.insert(ring, effects);
        let mut scene = Scene::default();
        arc_at(0, &mut page, &mut scene);
        arc_at(2, &mut page, &mut scene);
        let clip = scene.commands.iter().find_map(|command| match command.step {
            Step::Group { effect: Effect::Clip(shell), .. } if command.element == ring => Some(shell.frame),
            _ => None,
        }).unwrap();
        assert!(clip.width > 12. && clip.width < 30. && clip.height > 12. && clip.height < 24., "{clip:?}");
        let path = scene.commands.iter().find_map(|command| match command.step {
            Step::Path { frame, .. } if command.element == ring => Some(frame),
            _ => None,
        }).unwrap();
        assert_eq!((path.width, path.height), (30., 24.));
    }
}

#[test]
fn a_ring_keeps_time_while_its_frame_is_empty() {
    for is_native in [false, true] {
        let [(mut page, panel), (mut reference, _)] = [is_native; 2].map(view_with_a_ring);
        let ring = page.layout.tree.children(panel)[0];
        let frame = page.layout.n(ring).frame;
        let [mut scene, mut always] = std::array::from_fn(|_| Scene::default());
        page.layout.tree.put(ring, Frame { width: 0., ..frame });
        for tick in 0..3 {
            arc_at(tick, &mut reference, &mut always);
            assert!(arc_at(tick, &mut page, &mut scene).is_none());
            assert_eq!(scene.wake, None);
        }
        page.layout.tree.put(ring, frame);
        let expected = arc_at(3, &mut reference, &mut always);
        assert!(expected.is_some());
        assert_eq!(arc_at(3, &mut page, &mut scene), expected);
    }
}

#[test]
fn a_ring_keeps_time_while_the_clip_around_it_is_empty() {
    for is_native in [false, true] {
        let [(mut page, panel), (mut reference, reference_panel)] = [is_native; 2].map(view_with_a_ring);
        for (page, panel) in [(&mut page, panel), (&mut reference, reference_panel)] {
            page.paints[panel as usize].clips = true;
        }
        let frame = page.layout.n(panel).frame;
        let [mut scene, mut always] = std::array::from_fn(|_| Scene::default());
        page.layout.tree.put(panel, Frame { width: 0., ..frame });
        for tick in 0..3 {
            arc_at(tick, &mut reference, &mut always);
            assert!(arc_at(tick, &mut page, &mut scene).is_none());
        }
        page.layout.tree.put(panel, frame);
        let expected = arc_at(3, &mut reference, &mut always);
        assert!(expected.is_some());
        assert_eq!(arc_at(3, &mut page, &mut scene), expected, "native={is_native}");
    }
}

#[test]
fn a_ring_uses_the_zero_frame_only_if_it_was_already_on_the_page() {
    let mut page = PageLayout::default();
    let ring = page.layout.tree.create_default(Kind::InfiniteProgress);
    page.paints.push(Default::default());
    page.record(ring, false);
    assert!(!page.movers.motions.contains_key(&ring));
    let mut effects = Effects::default();
    effects.extra_mut().ring = Some(Default::default());
    page.effects.insert(ring, effects.into());
    page.record(ring, false);
    assert!(page.movers.motions.contains_key(&ring));
}

#[test]
fn a_ring_under_an_empty_content_mask_starts_when_it_can_be_drawn() {
    use crate::display::{MaskKind, MaskOperand};

    let (mut page, panel) = view_with_a_ring(false);
    let ring = page.layout.tree.children(panel)[0];
    let mut effects = Effects::default();
    effects.extra_mut().mask = Some(Box::new(MaskOperand::Shape(MaskKind::Content)));
    page.effects.insert(panel, effects.into());
    let mut scene = Scene::default();
    let frame = page.layout.n(ring).frame;
    page.layout.tree.put(panel, Frame::default());
    page.layout.tree.put(ring, Frame::default());
    assert!(arc_at(0, &mut page, &mut scene).is_none());
    page.record(ring, false);
    assert!(!page.movers.motions.contains_key(&ring));
    page.layout.tree.put(panel, frame);
    page.layout.tree.put(ring, frame);
    assert!(arc_at(1, &mut page, &mut scene).is_none());
    assert!(arc_at(2, &mut page, &mut scene).is_some());
}

#[test]
fn a_ring_goes_on_while_its_view_is_hidden() {
    for is_native in [false, true] {
        let [(mut page, panel), (mut reference, _)] = [is_native; 2].map(view_with_a_ring);
        let [mut scene, mut always] = std::array::from_fn(|_| Scene::default());
        for tick in 0..=8 {
            let is_away = (2..=5).contains(&tick);
            page.paints[panel as usize].opacity = f64::from(u8::from(!is_away));
            let expected = arc_at(tick, &mut reference, &mut always);
            assert_eq!(expected.is_some(), tick > 0);
            assert_eq!(arc_at(tick, &mut page, &mut scene), expected.filter(|_| !is_away), "native={is_native} at {tick}");
        }
    }
}

#[test]
fn a_ring_in_a_view_hidden_by_its_keyframes_starts_when_the_view_is_first_seen() {
    for is_native in [false, true] {
        let [alone, leaving] = [false, true].map(|leaves| {
            let (mut page, panel) = view_with_a_ring(is_native);
            let opacity = Input::List(&[Input::Int(0), Input::Int(0), Input::Int(1)]);
            animate(&mut page, panel, &[("opacity", opacity), ("duration", Input::Double(0.8)), ("curve", Input::Text("linear"))]);
            if leaves {
                page.entrances.style(panel, "|fade/0.2");
            }
            let mut scene = Scene::default();
            (0..=8).map(|tick| arc_at(tick, &mut page, &mut scene)).last().flatten()
        });
        assert!(alone.is_some());
        assert_eq!(alone, leaving, "native={is_native}");
    }
}

#[test]
fn a_loop_outside_the_window_is_drawn_but_requests_no_frames_until_it_comes_into_view() {
    let bytes = bytes(include_str!("../../tests/fixtures/drawn-outlines.txt"));
    let draw = |heights: &[f64], y: f64, time: f64| {
        let mut shown = Shown::open(&bytes, true);
        shown.size.height = 10000.;
        shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
        let count = shown.session.instances().len();
        let ring = (0..count).filter_map(|i| shown.page.element(i))
            .find(|&e| shown.page.layout.n(e).kind == Kind::InfiniteProgress).unwrap();
        let mut page = shown.page;
        page.layout.tree.set_children(page.root(), &[ring]);
        page.layout.tree.put(ring, Frame { x: 10., y, width: 30., height: 30. });
        let mut scene = Scene::default();
        for (at, &height) in heights.iter().enumerate() {
            let now = time * (at + 1) as f64 / heights.len() as f64;
            page.scene_at(Stage::at(now), Size { width: 420., height }, Grid::default(), &mut scene);
        }
        (scene.commands.len(), scene.next_wake(), format!("{:?}", scene.commands))
    };
    for below in [405., 455.] {
        let (commands, wake, _) = draw(&[400.], below, 0.);
        assert!(commands > 0);
        assert_eq!(wake, None, "at {below}");
    }
    assert_eq!(draw(&[400.], 385., 0.).1, Some(FRAME));
    let back = draw(&[400., 600.], 455., 7.3);
    assert_eq!(back.1, Some(FRAME));
    assert_eq!(back.2, draw(&[600., 600.], 455., 7.3).2);
}

#[test]
fn a_step_slider_drawn_by_the_mac_host_is_not_turned_a_second_time() {
    for (kind, is_native, turned) in [(Kind::StepSlider, false, true), (Kind::StepSlider, true, false), (Kind::Toggle, true, true)] {
        let mut page = repeaters(1);
        let control = page.layout.tree.children(page.root())[0];
        page.layout.tree.m(control).kind = kind;
        page.layout.tree.m(control).bits |= bit::RTL;
        page.effects.remove(&control);
        page.poses.insert(control, Pose { flips: true, ..Pose::default() });
        page.native_loops = is_native;
        let mut scene = Scene::default();
        page.scene_at(Stage::at(0.), Size { width: 420., height: 300. }, Grid::default(), &mut scene);
        let mirrored = scene.commands.iter().any(|command| matches!(command.step, Step::Group { effect: Effect::Transform(turn), .. } if turn.a < 0.));
        assert_eq!(mirrored, turned, "{kind:?} native={is_native}");
    }
}

#[test]
fn a_kept_child_restores_its_motion_when_its_parent_first_appears() {
    let (mut page, [outer, panel, dot]) = view_with_a_turning_dot();
    let root = page.root();
    page.layout.tree.set_children(root, &[]);
    page.layout.tree.set_children(outer, &[panel]);
    page.effects.insert(dot, eased(0.4).into());
    page.entrances.style(outer, "|fade/0.2");
    let size = Size { width: 420., height: 300. };
    page.scene_at(Stage::at(0.), size, Grid::default(), &mut Scene::default());
    page.layout.tree.set_children(root, &[outer]);
    page.entrances.inserted(outer, "fade/0.2", false);
    let mut scene = Scene::default();
    page.scene_at(Stage::at(0.1), size, Grid::default(), &mut scene);
    assert_eq!(page.entrances.pose(outer).unwrap().opacity, 0.);
    page.scene_at(Stage::at(0.2), size, Grid::default(), &mut scene);
    assert!(page.movers.motions.contains_key(&dot));
    assert!(scene.commands.iter().any(|command| command.element == dot));
}
