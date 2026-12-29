use super::super::super::{ExitStyle, Grid, Stage};
use super::super::exit_picture;
use super::{Departure, NIL, PageLayout, Source};
use crate::binary::DecodeProfile;
use crate::display::timing::MotionLimits;
use crate::display::{Affine, Command, Effect, Effects, ExitSlides, Op, Scene, Step, Theme, motion::Motions};
use crate::document::decode;
use crate::identity::InstanceId;
use crate::layout::box_model::Size;
use crate::layout::engine::TextAnswer;
use crate::layout::page::{TextHost, TextItem};
use crate::layout::tree::Kind;
use crate::model::{Frame, Trust};
use crate::session::{Event, Input, Session};

const PAGE: &str = include_str!("../../../../tests/fixtures/scene-exits.txt");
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
    Wheel(f64),
    Do(&'static str),
    Row(&'static str, i64),
    Wear(bool),
    Calm(bool),
    Fit(f64, f64),
}

struct Shown<'a> {
    page: PageLayout,
    session: Session<'a>,
    scene: Scene,
    size: Size,
    calm: bool,
}

fn departure(d: &Departure, time: f64) -> String {
    let style = match &d.style {
        ExitStyle::Side(text, c) => format!(
            "{text} {:?} {:?} {} {:?} {} {} {}",
            c.frame, c.container_width, c.mirrored, c.own, c.animation, c.update_duration, c.blur_limit
        ),
        ExitStyle::OnlyMoved => "only moved".into(),
        ExitStyle::Fade(curve) => format!("{curve:?}"),
    };
    let poses = [0.0, 0.05, 0.4].map(|later| (d.motion.pose(time + later), d.motion.moves(time + later)));
    format!("{:?} {:?} {} {} {style} {poses:?}", d.element, d.owner, d.lifts, d.settled)
}

fn source(s: &Source, slides: &ExitSlides, time: f64) -> String {
    let later = [0.0, 0.1, 0.45].map(|later| time + later);
    let fades: Vec<_> = s.fades.iter().map(|(range, fade)| (range, later.map(|at| fade.factor(at)))).collect();
    let scale = s.scale.as_ref().map(|scale| later.map(|at| scale.sample(at)));
    let place = (s.scope, s.start, s.end, s.element, s.id, s.host, s.parent, s.frame);
    let slides: Vec<_> = slides.places(s.slides.clone()).map(|(part, at)| (at, later.map(|now| slides.at(part, time, now)))).collect();
    format!("{place:?} {fades:?} {:?} {scale:?} {slides:?} {}", s.matched, departure(&s.departure, time))
}

impl<'a> Shown<'a> {
    fn open(bytes: &'a [u8], forgets: bool) -> Self {
        let mut page = PageLayout::default();
        page.row_keep = Some(6.0);
        page.layout.right_to_left = true;
        let session = Session::open(decode(bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut scene = Scene::default();
        scene.exits.memory.forgets = forgets;
        Self { page, session, scene, size: Size { width: 420.0, height: 400.0 }, calm: false }
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Rest => {}
            Act::Wheel(by) => {
                let elements = (0..self.session.instances().len()).filter_map(|i| self.page.element(i));
                let scroll = elements.into_iter().find(|&e| self.page.layout.n(e).kind == Kind::Scroll);
                self.page.scroll_by(scroll.unwrap(), by);
            }
            Act::Do(name) => self.session.step(&[Event::Handler(name, &[])]).unwrap(),
            Act::Row(name, row) => self.session.step(&[Event::Handler(name, &[Input::Int(row)])]).unwrap(),
            Act::Wear(dark) => self.page.wear(Theme::standard(dark), &self.session).unwrap(),
            Act::Calm(calm) => self.calm = calm,
            Act::Fit(width, height) => self.size = Size { width, height },
        }
    }

    fn draw(&mut self, time: f64) {
        let stage = Stage { reduces_motion: self.calm, ..Stage::at(time) };
        self.page.scene_at(stage, self.size, Grid::default(), &mut self.scene);
        assert!(self.scene.is_complete());
    }

    fn exits(&self, time: f64) -> (Vec<String>, String) {
        let exits = &self.scene.exits;
        let samples = exits.samples.iter().map(|s| (s.zoom, s.host, s.time, s.id, s.frame, s.pose, s.before));
        let samples: Vec<_> = samples.collect();
        let sources = exits.sources.iter().map(|s| source(s, &exits.slides, time)).collect();
        (sources, format!("{samples:?} {} {:?}", exits.active.len(), self.scene.wake))
    }
}

struct Pair<'a> {
    remembers: Shown<'a>,
    fresh: Shown<'a>,
    time: f64,
    left: usize,
}

impl<'a> Pair<'a> {
    fn open(bytes: &'a [u8]) -> Self {
        let [remembers, fresh] = [false, true].map(|forgets| Shown::open(bytes, forgets));
        let mut pair = Self { remembers, fresh, time: 0.0, left: 0 };
        pair.go(&[Act::Rest]);
        pair
    }

    fn structural(&mut self, duration: f64) {
        [&mut self.remembers, &mut self.fresh].map(|shown| shown.page.structural_animation = duration);
    }

    fn go(&mut self, acts: &[Act]) {
        self.time += FRAME;
        for shown in [&mut self.remembers, &mut self.fresh] {
            acts.iter().for_each(|&act| shown.act(act));
            shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
        }
        self.compare(acts);
    }

    fn compare(&mut self, acts: &[Act]) {
        [&mut self.remembers, &mut self.fresh].map(|shown| shown.draw(self.time));
        let (one, two) = (&self.remembers, &self.fresh);
        let (kept, built) = (one.exits(self.time), two.exits(self.time));
        assert_eq!(kept, built, "{acts:?} at {}", self.time);
        assert_eq!(one.scene.commands, two.scene.commands, "{acts:?} at {}", self.time);
        assert_eq!(two.scene.exits.memory.reused, 0);
        self.left += one.scene.exits.samples.len();
    }

    fn rest(&mut self, frames: usize) {
        (0..frames).for_each(|_| self.go(&[Act::Rest]));
    }

    fn reused(&self) -> usize {
        self.remembers.scene.exits.memory.reused
    }
}

fn page() -> Vec<u8> {
    let hex = PAGE.trim();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn a_departing_picture_can_recreate_its_shadow_only_in_the_owners_transform() {
    let owner = 1;
    let image = 2;
    let frame = Frame { x: 16., y: 12., width: 20., height: 20. };
    let picture = Command { element: image, instance: image, step: Step::Content(Op::Picture { frame, radius: 0. }) };
    let transform = |element, x, end| Command {
        element,
        instance: element,
        step: Step::Group { effect: Effect::Transform(Affine::moved(x, 0.)), end },
    };
    assert_eq!(exit_picture(owner, &[picture]), Some((image, frame)));
    assert_eq!(exit_picture(owner, &[transform(owner, 5., 2), picture]), Some((image, frame)));
    assert_eq!(exit_picture(owner, &[transform(image, 8., 2), picture]), None);
    assert_eq!(exit_picture(owner, &[transform(owner, 5., 3), transform(image, 8., 3), picture]), None);
}

#[test]
fn a_departing_group_keeps_moving_to_its_last_layout_frame() {
    let bytes = page();
    let mut shown = Shown::open(&bytes, false);
    shown.act(Act::Do("flip"));
    shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
    shown.draw(0.0);
    let entry = shown.scene.exits.sources.iter().find(|source| {
        source.scope == 0 && shown.page.layout.n(source.element).kind == Kind::HStack
    }).unwrap();
    let (element, id) = (entry.element, entry.id);
    let model = shown.page.layout.n(element).frame;
    let motions = Motions { duration: 0.5, ..Default::default() };
    shown.page.effects.insert(element, Effects { motions: Some(motions), ..Default::default() }.into());
    shown.page.repaint(element);
    shown.draw(1.0);

    shown.page.layout.tree.put(element, Frame { x: model.x + 40., ..model });
    shown.page.repaint(element);
    shown.draw(1.1);
    shown.act(Act::Do("flip"));
    shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
    shown.draw(1.1);
    let captured = shown.scene.exits.samples.iter().find(|sample| sample.id == id).unwrap().frame;
    shown.draw(1.2);
    let sample = shown.scene.exits.samples.iter().find(|sample| sample.id == id).unwrap();
    let geometry = sample.geometry.unwrap();
    assert_eq!(sample.pose.offset.x, 0.);
    assert!(geometry.frame.x > captured.x && geometry.frame.x < captured.x + 40.);
    assert!((geometry.delta.tx - (geometry.frame.x - captured.x)).abs() < 1e-9);
}

#[test]
fn a_motion_that_turns_without_a_new_layout_is_remembered_as_it_goes_now() {
    let bytes = page();
    let [remembered, fresh] = [false, true].map(|forgets| {
        let mut shown = Shown::open(&bytes, forgets);
        shown.act(Act::Do("flip"));
        shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
        shown.draw(0.0);
        let element = shown.scene.exits.sources.iter().map(|source| source.element)
            .find(|&element| shown.page.layout.n(element).kind == Kind::HStack).unwrap();
        let model = shown.page.layout.n(element).frame;
        let motions = Motions { duration: 0.5, ..Default::default() };
        shown.page.effects.insert(element, Effects { motions: Some(motions), ..Default::default() }.into());
        for (x, time) in [(0., 1.0), (40., 1.1), (90., 1.2), (20., 1.3)] {
            shown.page.layout.tree.put(element, Frame { x: model.x + x, ..model });
            shown.page.repaint(element);
            shown.draw(time);
        }
        let exits = &shown.scene.exits;
        assert!(!exits.slides.is_empty());
        exits.sources.iter().map(|s| source(s, &exits.slides, 1.3)).collect::<Vec<_>>()
    });
    assert_eq!(remembered, fresh);
}

#[test]
fn remembered_sources_are_the_sources_built_afresh() {
    let bytes = page();
    [0.0, 0.25].map(|structural| compare_rounds(&bytes, structural));
}

#[test]
fn a_structural_animation_that_is_switched_on_gives_new_owners() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.rest(30);
    let before = pair.remembers.scene.exits.sources.len();
    pair.structural(0.25);
    pair.rest(1);
    assert!(pair.remembers.scene.exits.sources.len() > before);
}

fn compare_rounds(bytes: &[u8], structural: f64) {
    let mut pair = Pair::open(bytes);
    pair.structural(structural);
    let mut seed = 11_u64;
    let mut next = |count: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % count
    };
    for _ in 0..600 {
        let row = next(12) as i64;
        let act = match next(20) {
            0..=2 => Act::Row("hide", row),
            3 => Act::Row("drop", row),
            4 | 5 => Act::Do("fill"),
            6 | 7 => Act::Do("flip"),
            8 => Act::Row("style", next(4) as i64),
            9 => Act::Do("widen"),
            10 => Act::Do("turn"),
            11 => Act::Do("pace"),
            12 => Act::Do("all"),
            13 => Act::Do("count"),
            14 => Act::Wear(next(2) == 0),
            15 => Act::Calm(next(8) == 0),
            16 => Act::Fit(360.0 + next(3) as f64 * 30.0, 300.0 + next(3) as f64 * 60.0),
            17 => Act::Wheel(next(300) as f64 - 150.0),
            18 => Act::Wheel(-5_000.0),
            _ => Act::Rest,
        };
        if next(4) == 0 {
            pair.go(&[act, Act::Row("hide", next(14) as i64)]);
        } else {
            pair.go(&[act]);
        }
        for _ in 0..next(3) * next(20) {
            pair.go(&[Act::Wheel([0.0, 5.5, -5.5, 0.0][next(4) as usize])]);
        }
    }
    assert!(pair.left > 1_000, "{}", pair.left);
    assert!(pair.reused() > 20_000, "{}", pair.reused());
}

#[test]
fn an_element_that_comes_back_and_two_that_leave_in_a_row_are_drawn_as_before() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.rest(3);
    for (first, second) in [(1, 2), (2, 4), (4, 7), (5, 8), (7, 5)] {
        pair.go(&[Act::Row("hide", first)]);
        pair.rest(4);
        assert!(!pair.remembers.scene.exits.samples.is_empty());
        pair.go(&[Act::Row("hide", second)]);
        pair.go(&[Act::Row("drop", second)]);
        pair.rest(3);
        pair.go(&[Act::Row("hide", -1), Act::Do("fill")]);
        pair.rest(2);
        pair.go(&[Act::Row("hide", first)]);
        pair.rest(60);
        assert!(pair.remembers.scene.exits.samples.is_empty());
        pair.go(&[Act::Row("hide", -1)]);
        pair.rest(60);
    }
}

#[test]
fn only_a_new_root_stops_the_transitions_that_play() {
    let bytes = page();
    for has_new_root in [false, true] {
        let mut shown = Shown::open(&bytes, false);
        for (time, acts) in [(0., &[Act::Rest][..]), (1., &[Act::Row("hide", 0)]), (3., &[]), (4., &[Act::Row("hide", 7)]), (4.05, &[])] {
            acts.iter().for_each(|&act| shown.act(act));
            shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
            shown.draw(time);
        }
        let running = |shown: &Shown| (shown.page.entrances.active.len(), shown.scene.exits.active.len());
        let before = running(&shown);
        assert!(before.0 > 0 && before.1 > 0, "{before:?}");
        shown.act(Act::Fit(380., 360.));
        if has_new_root {
            let former = InstanceId(u64::MAX);
            for (root, ..) in shown.page.entrances.screen.iter_mut().chain(&mut shown.scene.exits.screen) {
                *root = former;
            }
        }
        shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
        shown.draw(4.1);
        assert_eq!(running(&shown), if has_new_root { (0, 0) } else { before });
    }
}

#[test]
fn another_page_in_the_same_scene_has_its_own_sources() {
    let bytes = page();
    for (limits, style) in [(MotionLimits::TRUSTED, 2), (MotionLimits::UNTRUSTED, 0)] {
        let mut pair = Pair::open(&bytes);
        pair.go(&[Act::Row("style", 0)]);
        pair.rest(30);
        let mut other = Pair::open(&bytes);
        other.go(&[Act::Row("style", style)]);
        for (shown, next) in [(&mut pair.remembers, other.remembers), (&mut pair.fresh, other.fresh)] {
            assert_eq!(shown.session.revision(), next.session.revision());
            (shown.page, shown.session) = (next.page, next.session);
            shown.page.limits = limits;
        }
        pair.compare(&[]);
        pair.rest(3);
    }
}

#[test]
fn the_owner_under_every_host_is_the_one_found_by_climbing() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.rest(2);
    let page = &pair.remembers.page;
    let elements: Vec<u32> = (0..pair.remembers.session.instances().len()).filter_map(|i| page.element(i)).collect();
    let memory = &mut pair.remembers.scene.exits.memory;
    let mut found = 0;
    for &e in &elements {
        let mut hosts = vec![None];
        let mut at = page.layout.tree.n(e).parent;
        while at != NIL {
            hosts.push(Some((at, page.identity(at).0)));
            at = page.layout.tree.n(at).parent;
        }
        for host in hosts {
            let owner = memory.owner(page, e, host);
            assert_eq!(owner, page.exit_owner(e, host));
            found += usize::from(owner.is_some());
        }
    }
    assert!(found > 100, "{found}");
}

#[test]
fn a_style_refreshed_by_a_new_theme_is_noticed() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.rest(60);
    for shown in [&mut pair.remembers, &mut pair.fresh] {
        shown.act(Act::Row("style", 2));
        shown.act(Act::Wear(true));
    }
    let before = pair.remembers.scene.exits.sources.len();
    pair.compare(&[]);
    assert!(pair.remembers.scene.exits.sources.len() < before);
}

#[test]
fn non_lazy_for_each_children_leave_with_structural_animation() {
    let mut page = PageLayout::default();
    let host = page.layout.tree.create_default(Kind::HStack);
    let each = page.layout.tree.create_default(Kind::ForEach);
    let item = page.layout.tree.create_default(Kind::Rect);
    page.layout.tree.set_children(each, &[item]);
    page.layout.tree.set_children(host, &[each]);
    assert!(!page.leaves_alone(item));
    page.structural_animation = 0.2;
    assert!(page.leaves_alone(item));
}

#[test]
fn matched_owner_finds_named_descendants_inside_an_exiting_group() {
    let mut page = PageLayout::default();
    let group = page.layout.tree.create_default(Kind::HStack);
    let matched = page.layout.tree.create_default(Kind::ZStack);
    let leaf = page.layout.tree.create_default(Kind::Rect);
    page.layout.tree.set_children(matched, &[leaf]);
    page.layout.tree.set_children(group, &[matched]);
    page.matching.begin(Stage::at(1.0), Size { width: 100.0, height: 40.0 }, Grid::default());
    page.matching.name(matched, "tabsel");
    assert_eq!(page.matched_owner(leaf, group), Some(matched));
    assert_eq!(page.matched_owner(matched, group), Some(matched));
    assert_eq!(page.matched_owner(group, group), None);
    let mut spans = Vec::new();
    super::super::record_matched(&mut spans, 2..3, matched);
    super::super::record_matched(&mut spans, 3..5, matched);
    assert_eq!(spans, vec![(2..5, matched)]);
}

#[test]
fn fade_departures_are_reused_when_unchanged_and_rebuilt_on_change() {
    let bytes = page();
    let mut pair = Pair::open(&bytes);
    pair.structural(0.25);
    pair.rest(2);
    let fade_count = pair
        .remembers
        .scene
        .exits
        .sources
        .iter()
        .filter(|source| matches!(source.departure.style, ExitStyle::Fade(_)))
        .count();
    assert!(fade_count > 0);
    let before = pair.reused();
    pair.go(&[Act::Wheel(24.0)]);
    let after = pair.reused();
    assert!(after - before >= fade_count, "expected fade departures reused: delta={} fade_count={fade_count}", after - before);
    pair.structural(0.0);
    pair.rest(1);
    pair.structural(0.25);
    pair.go(&[Act::Row("style", 1)]);
    pair.rest(2);
}

#[test]
fn leaves_from_index_tracks_sources_active_samples_and_clear() {
    let bytes = page();
    let mut shown = Shown::open(&bytes, false);
    shown.page.structural_animation = 0.25;
    shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
    shown.draw(FRAME);
    let source_hosts: Vec<u32> = shown
        .scene
        .exits
        .sources
        .iter()
        .flat_map(|source| source.host.into_iter().chain(source.parent).map(|(e, _)| e))
        .collect();
    assert!(!source_hosts.is_empty());
    for host in source_hosts {
        assert!(shown.scene.exits.leaves_from(host));
    }
    assert!(!shown.scene.exits.leaves_from(u32::MAX - 1));
    shown.act(Act::Row("hide", 1));
    shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
    shown.draw(2.0 * FRAME);
    for sample in &shown.scene.exits.samples {
        if let Some(host) = sample.host {
            assert!(shown.scene.exits.leaves_from(host));
        }
    }
    let sample_hosts: Vec<u32> = shown.scene.exits.samples.iter().filter_map(|s| s.host).collect();
    shown.scene.exits.clear();
    for host in sample_hosts {
        assert!(!shown.scene.exits.leaves_from(host));
    }
}

#[test]
fn skipped_exits_allow_flat_display_fast_path_with_exit_styles() {
    let bytes = page();
    let mut skipped_page = Shown::open(&bytes, false);
    let mut drawn_page = Shown::open(&bytes, false);
    skipped_page.page.structural_animation = 0.25;
    drawn_page.page.structural_animation = 0.25;
    assert!(skipped_page.page.has_exit_styles());
    let mut skipped = crate::display::Display::default();
    skipped.exits = crate::display::Exits::Skipped;
    let mut drawn = crate::display::Display::default();
    drawn.exits = crate::display::Exits::Drawn;
    let grid = Grid::default();
    skipped_page.page.display_at(Stage::at(FRAME), skipped_page.size, grid, &mut skipped);
    drawn_page.page.display_at(Stage::at(FRAME), drawn_page.size, grid, &mut drawn);
    assert!(skipped.drawing().is_none());
    assert!(drawn.drawing().is_some());
    assert_eq!(skipped.layers, drawn.layers);
    assert_eq!(skipped.ops, drawn.ops);
}

#[test]
fn exit_slides_keyed_and_dressed_match_fresh_rebuild() {
    use crate::display::keyframes::Keyframes;
    use crate::display::motion::Uneven;
    use crate::values::{Arena, Values};

    let bytes = page();
    let constants = crate::binary::Constants::default();
    let mut arena = Arena::default();
    let scales = [Input::Double(0.7), Input::Double(1.15)];
    let opacities = [Input::Double(0.4), Input::Double(1.0)];
    let fields = [
        ("duration", Input::Double(0.6)),
        ("repeat", Input::Int(0)),
        ("autoreverse", Input::Bool(true)),
        ("scale", Input::List(&scales)),
        ("opacity", Input::List(&opacities)),
    ];
    let raw_keys = Input::Record(&fields).value(&constants, &mut arena).unwrap();
    let values = Values { constants: &constants, arena: &arena };
    let [remembered, fresh] = [false, true].map(|forgets| {
        let mut shown = Shown::open(&bytes, forgets);
        shown.act(Act::Do("flip"));
        shown.session.show(&mut shown.page, &mut Lines, shown.size).unwrap();
        shown.draw(0.0);
        let owner = shown.scene.exits.sources.iter().map(|s| s.element)
            .find(|&e| shown.page.layout.n(e).kind == Kind::HStack).unwrap();
        let child = shown.page.layout.tree.children(owner).first().copied().unwrap_or(owner);
        let keys = std::sync::Arc::new(Keyframes::read(values, &mut shown.page.theme, raw_keys, &shown.page.limits).unwrap());
        let model = shown.page.layout.n(owner).frame;
        let owner_motions = Motions { duration: 0.5, ..Default::default() };
        let child_motions = Motions { duration: 0.5, keyframes: Some(keys), ..Default::default() };
        shown.page.effects.insert(owner, Effects { motions: Some(owner_motions), blur: 2.0, ..Default::default() }.into());
        shown.page.effects.insert(child, Effects { motions: Some(child_motions), ..Default::default() }.into());
        for (x, blur, time) in [(0., 2.0, 1.0), (24., 6.0, 1.1), (48., 10.0, 1.2)] {
            shown.page.layout.tree.put(owner, Frame { x: model.x + x, ..model });
            shown.page.effects.insert(owner, Effects { motions: Some(Motions { duration: 0.5, ..Default::default() }), blur, ..Default::default() }.into());
            shown.page.repaint(owner);
            shown.page.repaint(child);
            shown.draw(time);
        }
        let exits = &shown.scene.exits;
        assert!(!exits.slides.is_empty());
        assert!(exits.memory.is_gliding(child));
        assert!(exits.memory.is_stirred(owner));
        let sampled: Vec<_> = exits.sources.iter().map(|s| {
            let parts: Vec<_> = exits.slides.places(s.slides.clone()).map(|(part, at)| {
                let uneven = exits.slides.unevenly(part).map(|u| match u {
                    Uneven::Straight => 0u8,
                    Uneven::Mirrored => 1,
                    Uneven::Turned => 2,
                });
                (
                    at,
                    exits.slides.at(part, 1.2, 1.3),
                    uneven,
                    exits.slides.scales(part),
                    exits.slides.owner_frame(part, s.frame, 1.2, 1.3),
                )
            }).collect();
            (source(s, &exits.slides, 1.2), parts)
        }).collect();
        sampled
    });
    assert_eq!(remembered, fresh);
}
