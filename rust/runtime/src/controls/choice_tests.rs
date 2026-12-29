use crate::{
    access::{AccessHost, AccessNode, Role},
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input, TimedInput},
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::{SlotId, Trust},
    page::{AccessAction, Page, Surface},
    session::{Event, Input as Argument},
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn segment_width(&mut self, label: &str, _: f32) -> Option<f64> {
        Some(label.len() as f64 * 7.)
    }

    fn marker_width(&mut self, size: f32) -> Option<f64> {
        Some(if size == 11. { 8. } else { 10. })
    }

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

struct Test {
    page: Page<'static>,
    surface: Surface,
}

impl Test {
    fn new(right_to_left: bool) -> Self {
        let text = include_str!("../../tests/fixtures/choices.txt").trim();
        Self::open(text, right_to_left)
    }

    fn open(text: &str, right_to_left: bool) -> Self {
        let bytes: Vec<_> = (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect();
        let surface = Surface {
            viewport: Size {
                width: 180.,
                height: 300.,
            },
            now: 1.,
            right_to_left,
            ..Default::default()
        };
        let page = Page::open_bytes(bytes.leak(), Trust::App, &[], &[], surface, &mut Host);
        Self {
            page: page.unwrap(),
            surface,
        }
    }

    fn state(&self) -> Vec<String> {
        let session = self.page.snapshot().unwrap().session;
        let text = |v: &_| session.values().text(*v).unwrap().to_string();
        session.state().iter().map(text).collect()
    }

    fn wait(&mut self, seconds: f64) -> bool {
        self.surface.now += seconds;
        let snapshot = self.page.step(&[], &[], self.surface, &mut Host);
        snapshot.unwrap().moves_on
    }

    fn busy(&mut self, on: bool) {
        let event = Event::Handler("work", &[Argument::Bool(on)]);
        self.page
            .step(&[event], &[], self.surface, &mut Host)
            .unwrap();
    }

    fn set(&mut self, slot: usize, on: bool) {
        let event = Event::Set(SlotId(slot as u32), Argument::Bool(on));
        self.page
            .step(&[event], &[], self.surface, &mut Host)
            .unwrap();
    }

    fn send(&mut self, event: Input<'_>) -> bool {
        let input = TimedInput {
            time: self.surface.now,
            event,
        };
        let zero = Point::default();
        let tap = |_, _, _| Tap {
            local: zero,
            window: zero,
            modifiers: 0,
        };
        let (_, changes) = self.page.step_inputs(&[], &[input], self.surface, &mut Host, tap).unwrap();
        changes.contains(&Change::Consumed)
    }

    fn point(&self, x: f64, y: f64) -> Point {
        let x = if self.surface.right_to_left {
            180. - x
        } else {
            x
        };
        Point { x, y }
    }

    fn press(&mut self, x: f64, y: f64) {
        let point = self.point(x, y);
        self.send(Input::ClickPress { point, clicks: 1 });
    }

    fn drag(&mut self, x: f64, y: f64) {
        let point = self.point(x, y);
        self.send(Input::MovePress {
            point,
            threshold: 3.,
        });
    }

    fn release(&mut self, x: f64, y: f64, cancelled: bool) {
        self.send(Input::Release {
            point: self.point(x, y),
            window_local: None,
            cancelled,
        });
    }

    fn click(&mut self, x: f64, y: f64) {
        self.press(x, y);
        self.release(x, y, false);
    }

    fn swipe(&mut self, dx: f64, dy: f64, phase: Phase) {
        let dx = if self.surface.right_to_left { -dx } else { dx };
        self.send(Input::Wheel {
            point: Point { x: 90., y: 45. },
            dx,
            dy,
            phase,
            momentum: Phase::None,
            precise: phase != Phase::None,
            modifiers: 0,
            inverted: false,
        });
    }

    fn turn(&mut self, dx: f64, dy: f64, precise: bool, modifiers: u32) -> f64 {
        let dx = if self.surface.right_to_left { -dx } else { dx };
        self.surface.now += 0.01;
        self.send(Input::Wheel {
            point: Point { x: 90., y: 15. },
            dx,
            dy,
            phase: Phase::None,
            momentum: Phase::None,
            precise,
            modifiers,
            inverted: false,
        });
        self.list_offset()
    }

    fn wheel_at(&mut self, y: f64, dx: f64, dy: f64, phase: Phase) {
        self.wheel_with(y, dx, dy, phase, Phase::None, true);
    }

    fn wheel_with(&mut self, y: f64, dx: f64, dy: f64, phase: Phase, momentum: Phase, precise: bool) -> bool {
        let dx = if self.surface.right_to_left { -dx } else { dx };
        self.send(Input::Wheel {
            point: Point { x: 90., y },
            dx,
            dy,
            phase,
            momentum,
            precise,
            modifiers: 0,
            inverted: true,
        })
    }

    fn lift(&mut self) -> f64 {
        self.surface.now += 0.01;
        self.wheel_at(15., 0., 0., Phase::Ended);
        self.list_offset()
    }

    fn titles_offset(&self) -> f64 {
        let s = self.page.snapshot().unwrap();
        let titles = (0..s.session.instances().len())
            .filter_map(|i| s.layout.element(i))
            .find(|e| s.layout.layout.tree.n(*e).kind == Kind::Segments);
        s.display.drawing().unwrap().segment_offset(s.layout, titles.unwrap())
    }

    fn list_offset(&self) -> f64 {
        let tree = &self.page.snapshot().unwrap().layout.layout.tree;
        let list = tree.nodes.iter().position(|n| n.kind == Kind::Scroll).unwrap();
        tree.offset(list as u32).y
    }

    fn wheel(&mut self, y: f64, dy: f64, precise: bool) {
        self.send(Input::Wheel {
            point: Point { x: 90., y },
            dx: 0.,
            dy,
            phase: Phase::None,
            momentum: Phase::None,
            precise,
            modifiers: 0,
            inverted: false,
        });
    }
}

const LOG: usize = 0;
const TAB: usize = 2;
const WIDE: usize = 3;
const HELD: usize = 4;
const STEP: usize = 5;
const MARK: usize = 6;
const LEVEL: usize = 7;
const OFF: usize = 8;
const GONE: usize = 9;

#[test]
fn segments_choose_by_press_and_drag() {
    for right_to_left in [false, true] {
        let mut test = Test::new(right_to_left);
        test.click(150., 15.);
        assert_eq!(test.state()[TAB], "2");
        assert_eq!(test.state()[LOG], "ct");
        test.click(150., 15.);
        assert_eq!(test.state()[LOG], "ctt");
        test.press(150., 15.);
        test.drag(90., 15.);
        test.drag(35., 60.);
        assert_eq!(test.state()[TAB], "2");
        test.release(35., 60., false);
        assert_eq!(test.state()[TAB], "0");
        test.press(150., 15.);
        test.release(150., 60., false);
        test.press(150., 15.);
        test.release(150., 15., true);
        assert_eq!(test.state()[TAB], "0");
        test.click(150., 285.);
        assert_eq!(test.state()[HELD], "0");
    }
}

#[test]
fn wide_titles_scroll_under_the_finger_and_choose_what_is_shown() {
    for right_to_left in [false, true] {
        let mut test = Test::new(right_to_left);
        test.press(170., 45.);
        test.drag(20., 45.);
        test.release(20., 45., false);
        assert_eq!(test.state()[WIDE], "0");
        test.click(170., 45.);
        assert_eq!(test.state()[WIDE], "2");
        test.press(170., 45.);
        test.drag(-300., 45.);
        test.release(-300., 45., false);
        test.click(170., 45.);
        assert_eq!(test.state()[WIDE], "3");
    }
}

#[test]
fn a_page_with_choices_has_no_tab_bar() {
    let test = Test::new(false);
    assert!(!test.page.snapshot().unwrap().has_tab_bar());
}

#[test]
fn a_sideways_wheel_scrolls_wide_titles() {
    for right_to_left in [false, true] {
        let mut test = Test::new(right_to_left);
        test.swipe(-1., 0., Phase::Began);
        test.swipe(-149., 2., Phase::Changed);
        test.swipe(0., 0., Phase::Ended);
        assert_eq!(test.state()[WIDE], "0");
        test.click(170., 45.);
        assert_eq!(test.state()[WIDE], "2");
        test.swipe(-20., 0., Phase::None);
        test.click(170., 45.);
        assert_eq!(test.state()[WIDE], "3");
        let mut test = Test::new(right_to_left);
        test.swipe(-1., 9., Phase::Began);
        test.swipe(-150., 160., Phase::Changed);
        test.swipe(0., 0., Phase::Ended);
        test.swipe(-3., 5., Phase::None);
        test.click(170., 45.);
        assert_eq!(test.state()[WIDE], "1");
    }
}

#[test]
fn a_wheel_without_phases_keeps_its_first_direction() {
    let text = include_str!("../../tests/fixtures/title-wheel.txt").trim();
    for right_to_left in [false, true] {
        let mut test = Test::open(text, right_to_left);
        assert_eq!(test.turn(-20., 0., true, 0), 0.);
        for _ in 0..50 {
            assert_eq!(test.turn(-3., -4., true, 0), 0.);
        }
        assert_eq!(test.turn(-10., 0., true, 0), 0.);
        test.click(100., 15.);
        assert_eq!(test.state()[0], "2");
        test.wait(0.3);
        assert_eq!(test.turn(-1., -2., true, 0), 0.);
        assert_eq!(test.turn(0., -3., true, 0), 5.);
        assert_eq!(test.turn(-20., -1., true, 0), 6.);
    }
}

#[test]
fn a_lift_ends_the_direction_of_a_wheel_without_phases() {
    let text = include_str!("../../tests/fixtures/title-wheel.txt").trim();
    for right_to_left in [false, true] {
        let mut test = Test::open(text, right_to_left);
        assert_eq!(test.turn(-20., 0., true, 0), 0.);
        assert_eq!(test.lift(), 0.);
        assert_eq!(test.turn(0., -6., true, 0), 6.);
        assert_eq!(test.lift(), 6.);
        assert_eq!(test.turn(-160., 0., true, 0), 6.);
        test.lift();
        test.click(100., 9.);
        assert_eq!(test.state()[0], "2");
        assert_eq!(test.turn(0., -3., true, 0), 6.);
        assert_eq!(test.lift(), 9.);
        assert_eq!(test.lift(), 9.);
        test.wheel_at(15., 0., -5., Phase::Ended);
        assert_eq!(test.list_offset(), 14.);
    }
}

#[test]
fn a_cancelled_wheel_forgets_the_titles_and_lets_a_pulled_list_go() {
    let text = include_str!("../../tests/fixtures/title-wheel.txt").trim();
    for right_to_left in [false, true] {
        let mut test = Test::open(text, right_to_left);
        assert_eq!(test.turn(-20., 0., true, 0), 0.);
        test.wheel_at(15., 0., 0., Phase::Cancelled);
        assert_eq!(test.turn(0., -6., true, 0), 6.);
        test.turn(0., -3., true, 0);
        test.wheel_at(15., 0., 0., Phase::Cancelled);
        assert_eq!(test.lift(), 9.);
        test.turn(0., 90., true, 0);
        assert!(test.list_offset() < 0.);
        test.wheel_at(15., 0., 0., Phase::Cancelled);
        test.wait(2.);
        assert_eq!(test.list_offset(), 0.);
    }
}

#[test]
fn a_lifted_wheel_over_titles_moves_as_in_swift() {
    let text = include_str!("../../tests/fixtures/title-wheel.txt").trim();
    for line in include_str!("../../tests/fixtures/title-lift.txt").lines() {
        let [right_to_left, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let mut test = Test::open(text, right_to_left == "true");
        for (step, expected) in steps.split(';').zip(expected.split(';')) {
            let words: Vec<_> = step.split(' ').collect();
            let n = |i: usize| words[i].parse::<f64>().unwrap();
            test.wait(0.016);
            match words[0] {
                "wait" => _ = test.wait(n(1)),
                "lift" => test.wheel_at(15., 0., 0., Phase::Ended),
                _ => test.wheel_at(n(1), n(2), n(3), Phase::None),
            }
            let expected: Vec<f64> = expected.split(' ').map(|n| n.parse().unwrap()).collect();
            let shown = [test.list_offset(), test.titles_offset()];
            assert!(
                shown.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 1e-6),
                "rtl {right_to_left}, {steps}, {step}: {shown:?}, not {expected:?}"
            );
        }
    }
}

#[test]
fn a_lift_ends_swipes_of_rows_and_views_as_in_swift() {
    let mut lines = include_str!("../../tests/fixtures/swipe-lift.txt").lines();
    let text = lines.next().unwrap();
    for line in lines {
        let [right_to_left, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let mut test = Test::open(text, right_to_left == "true");
        for (step, expected) in steps.split(';').zip(expected.split(';')) {
            let words: Vec<_> = step.split(' ').collect();
            let n = |i: usize| words[i].parse::<f64>().unwrap();
            test.wait(0.016);
            match words[0] {
                "lift" => test.wheel_at(0., 0., 0., Phase::Ended),
                "cancel" => test.wheel_at(0., 0., 0., Phase::Cancelled),
                _ => test.wheel_at(n(1), n(2), n(3), Phase::None),
            }
            let shown = format!("{:?} {}", test.titles_offset(), test.state()[0]);
            assert_eq!(shown, expected, "rtl {right_to_left}, {steps}, {step}");
        }
    }
}

#[test]
fn a_glide_moves_what_the_wheel_moved_as_in_swift() {
    let mut lines = include_str!("../../tests/fixtures/wheel-glide.txt").lines();
    let text = lines.next().unwrap();
    let mut wrong = Vec::new();
    for line in lines {
        let [right_to_left, steps, expected] = line.split('|').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let mut test = Test::open(text, right_to_left == "true");
        for (at, (step, expected)) in steps.split(';').zip(expected.split(';')).enumerate() {
            let words: Vec<_> = step.split(' ').collect();
            let n = |i: usize| words[i].parse::<f64>().unwrap();
            test.wait(0.016);
            let mut goes_on = expected.ends_with('+');
            match words[0] {
                "wait" => _ = test.wait(n(1)),
                "calm" => test.surface.reduces_motion = true,
                "lift" => test.wheel_at(0., 0., 0., Phase::Ended),
                "cancel" => test.wheel_at(0., 0., 0., Phase::Cancelled),
                "notch" => _ = test.wheel_with(n(1), 0., n(2), Phase::None, Phase::None, false),
                "turn" => test.wheel_at(n(1), n(2), n(3), Phase::None),
                "glide" => goes_on = test.wheel_with(n(1), n(2), n(3), Phase::None, Phase::Changed, true),
                name => _ = test.page.step(&[Event::Handler(name, &[])], &[], test.surface, &mut Host).unwrap(),
            }
            test.wait(0.);
            let page = test.page.snapshot().unwrap();
            let tree = &page.layout.layout.tree;
            let offset = |e: u32| match tree.n(e).kind {
                Kind::Scroll => Some(tree.offset(e).y),
                Kind::HScroll => Some(tree.offset(e).x),
                _ => None,
            };
            let mut shown: Vec<_> = (0..page.session.instances().len())
                .filter_map(|i| page.layout.element(i))
                .filter_map(offset)
                .collect();
            shown.push(test.titles_offset());
            let wanted: Vec<f64> = expected.split(' ').filter_map(|n| n.parse().ok()).collect();
            if shown.len() != wanted.len() || shown.iter().zip(&wanted).any(|(a, b)| (a - b).abs() > 1e-6) || goes_on != expected.ends_with('+') {
                wrong.push(format!("rtl {right_to_left} {steps}\n  {at} {step}: {shown:?}, Swift {wanted:?}"));
                break;
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn wide_titles_keep_a_sideways_wheel_from_a_row_that_follows_it() {
    let text = include_str!("../../tests/fixtures/title-rows.txt").trim();
    for right_to_left in [false, true] {
        let mut test = Test::open(text, right_to_left);
        for (y, row) in [(135., 0), (165., 1)] {
            assert!(test.page.swipe_target(Point { x: 90., y }, true, None).unwrap().is_some());
            for (dx, phase) in [(-1., Phase::Began), (-149., Phase::Changed), (0., Phase::Ended)] {
                test.wheel_at(y, dx, 0., phase);
            }
            test.click(170., y);
            assert_eq!(test.state()[row], ["2", "0"][row]);
        }
        assert_eq!(test.state()[2], "r");
    }
}

#[test]
fn shift_leaves_a_vertical_wheel_to_the_list() {
    let text = include_str!("../../tests/fixtures/title-wheel.txt").trim();
    let mut test = Test::open(text, false);
    assert!(test.turn(0., -1., false, crate::controls::keyboard::SHIFT) > 0.);
}

#[test]
fn a_step_is_reported_when_the_thumb_has_settled() {
    for right_to_left in [false, true] {
        let mut test = Test::new(right_to_left);
        test.press(20., 124.);
        test.drag(160., 124.);
        test.release(160., 124., false);
        assert_eq!(test.state()[STEP], "0");
        assert!(test.wait(0.41));
        assert_eq!(test.state()[STEP], "0");
        test.wait(0.02);
        assert_eq!(test.state()[STEP], "3");
        assert_eq!(test.state()[LOG], "s");
        assert!(!test.wait(1.));
        test.click(20., 124.);
        test.wait(0.2);
        test.click(160., 124.);
        assert!(!test.wait(1.));
        assert_eq!(test.state()[LOG], "s");
    }
}

#[test]
fn markers_move_the_steps_and_the_place_that_takes_a_press() {
    let mut test = Test::new(false);
    test.click(10., 164.);
    test.click(167., 164.);
    assert!(!test.wait(0.5));
    test.click(90., 164.);
    test.wait(0.5);
    assert_eq!(test.state()[MARK], "2");
}

#[test]
fn a_busy_choice_ends_its_press() {
    let mut test = Test::new(false);
    for (y, slot) in [(75., HELD), (124., STEP)] {
        test.busy(true);
        test.press(150., y);
        test.busy(false);
        test.release(150., y, false);
        test.press(150., y);
        test.busy(true);
        test.release(150., y, false);
        test.busy(false);
        test.wait(1.);
        assert_eq!(test.state()[slot], "0");
        test.click(150., y);
        test.wait(1.);
        assert_ne!(test.state()[slot], "0");
    }
}

#[test]
fn an_arrow_key_goes_on_from_the_step_that_waits() {
    let mut test = Test::new(false);
    test.click(115., 124.);
    for _ in 0..8 {
        test.send(Input::Traverse { forward: true });
        if test.state()[STEP] == "0" {
            test.send(Input::Key("right"));
        }
    }
    assert_eq!(test.state()[TAB], "1");
    assert_eq!(test.state()[STEP], "3");
    assert!(!test.wait(0.5));
    assert_eq!(test.state()[LOG], "cts");
}

#[test]
fn a_step_that_waits_is_reported_once_when_the_page_leaves() {
    let mut test = Test::new(false);
    test.click(160., 124.);
    assert_eq!(test.state()[STEP], "0");
    test.send(Input::Leave);
    assert_eq!(test.state()[STEP], "3");
    test.send(Input::Leave);
    assert!(!test.wait(1.));
    assert_eq!(test.state()[LOG], "s");
}

#[test]
fn a_step_that_waits_is_dropped_when_its_slider_is_disabled_or_goes_away() {
    for slot in [OFF, GONE] {
        for leaves in [false, true] {
            let mut test = Test::new(false);
            test.click(90., 164.);
            test.wait(0.1);
            test.set(slot, true);
            if leaves {
                test.send(Input::Leave);
            }
            test.wait(0.5);
            assert_eq!(test.state()[MARK], "0");
            test.set(slot, false);
            test.send(Input::Leave);
            test.wait(0.5);
            assert_eq!(test.state()[MARK], "0");
            test.click(90., 164.);
            test.send(Input::Leave);
            assert_eq!(test.state()[MARK], "2");
        }
    }
}

#[test]
fn a_held_step_rises_into_a_lens_that_lands_after_the_release() {
    for right_to_left in [false, true] {
        for (calm, plain) in [(false, false), (true, false), (false, true)] {
            let mut test = Test::new(right_to_left);
            (test.surface.reduces_motion, test.surface.reduces_transparency) = (calm, plain);
            test.wait(0.);
            test.press(160., 124.);
            test.wait(0.4);
            let glass = test.thumb_look().and_then(|thumb| thumb.glass);
            assert_eq!(glass.is_some(), !calm && !plain, "{right_to_left} {calm} {plain}");
            if let Some(glass) = glass {
                assert!(glass.lift > 0.9 && glass.opacity == 0., "{glass:?}");
            }
            test.release(160., 124., false);
            test.wait(2.);
            assert!(test.thumb_look().is_none_or(|thumb| thumb.glass.is_none()));
        }
    }
}

#[test]
fn an_accessibility_step_goes_on_from_the_step_that_waits() {
    let mut test = Test::new(false);
    test.surface.accessibility = true;
    test.click(65., 124.);
    let snapshot = test.page.snapshot().unwrap();
    let slider = |n: &AccessNode| n.role == Role::Slider;
    let row = snapshot.access.iter().position(slider).unwrap() as u32;
    let revision = snapshot.revision;
    let action = AccessAction::Increment;
    let tap = Tap {
        local: Point::default(),
        window: Point::default(),
        modifiers: 0,
    };
    let done = test
        .page
        .accessibility_action(revision, row, action, tap, &mut Host);
    assert!(done.unwrap());
    assert_eq!(test.state()[STEP], "2");
    test.wait(0.5);
    assert_eq!(test.state()[STEP], "2");
}

#[test]
fn the_wheel_moves_a_vertical_slider() {
    let mut test = Test::new(false);
    test.wheel(220., 7., true);
    let first: f64 = test.state()[LEVEL].parse().unwrap();
    assert!((first - 60.).abs() < 1e-9, "{first}");
    test.wheel(220., -14., false);
    let second: f64 = test.state()[LEVEL].parse().unwrap();
    assert!((second - 40.).abs() < 1e-9, "{second}");
    test.wheel(150., -14., true);
    assert_eq!(test.state()[LEVEL], second.to_string());
}

impl Test {
    fn pill(&self) -> Option<f64> {
        let page = self.page.snapshot().unwrap();
        let tab = |i: &usize| page.session.instances()[*i].kind == Kind::Segments as u8;
        let first = (0..page.session.instances().len()).find(tab).unwrap();
        let element = page.layout.element(first).unwrap();
        let scene = page.display.drawing().unwrap();
        scene.moved_selection(page.layout, element)
    }

    fn thumb(&self) -> Option<f64> {
        self.thumb_look().map(|thumb| thumb.position)
    }

    fn thumb_look(&self) -> Option<crate::display::ThumbLook> {
        let page = self.page.snapshot().unwrap();
        let items = page.session.instances();
        let step = items.iter().find(|i| i.kind == Kind::StepSlider as u8);
        page.display.thumb(step.unwrap().identity)
    }
}

#[test]
fn the_pill_follows_the_finger_and_slides_when_it_is_let_go() {
    for right_to_left in [false, true] {
        let mut test = Test::new(right_to_left);
        test.press(150., 15.);
        assert!(test.wait(0.1));
        assert!(test.pill().is_some_and(|p| p > 0. && p < 2.));
        test.drag(110., 15.);
        let held = test.pill().unwrap();
        assert!(held > 1. && held < 1.5, "{held}");
        test.wait(0.5);
        assert_eq!(test.pill(), Some(held));
        test.release(110., 15., false);
        assert_eq!(test.state()[TAB], "1");
        assert!(test.wait(0.1));
        assert!(test.pill().is_some_and(|p| p > 1. && p < held));
        assert!(!test.wait(1.));
        assert_eq!(test.pill(), None);
        test.press(150., 15.);
        test.drag(170., 15.);
        assert_eq!(test.pill(), Some(2.));
        test.release(170., 15., true);
        assert!(test.wait(0.1));
        assert!(test.pill().is_some_and(|p| p > 1. && p < 2.));
        test.wait(1.);
        assert_eq!(test.pill(), None);
    }
}

#[test]
fn the_thumb_follows_the_finger_and_stays_on_the_step_that_waits() {
    for right_to_left in [false, true] {
        let mut test = Test::new(right_to_left);
        test.press(20., 124.);
        test.drag(105., 124.);
        let held = test.thumb().unwrap();
        assert!(held > 1.5 && held < 2., "{held}");
        test.release(105., 124., false);
        assert!(test.wait(0.1));
        assert!(test.thumb().is_some_and(|p| p > held));
        test.wait(0.3);
        assert_eq!((test.thumb(), &*test.state()[STEP]), (Some(2.), "0"));
        test.wait(0.05);
        assert_eq!(test.state()[STEP], "2");
        assert!(test.wait(0.1));
        assert_eq!(test.thumb(), Some(2.));
        test.wait(1.);
        assert!(!test.wait(0.1));
        assert_eq!(test.thumb(), None);
    }
}

#[test]
fn nothing_slides_when_the_system_reduces_motion() {
    let mut test = Test::new(false);
    test.surface.reduces_motion = true;
    test.wait(0.);
    test.press(150., 15.);
    assert_eq!(test.pill(), Some(2.));
    test.release(150., 15., true);
    assert_eq!(test.pill(), None);
    test.press(20., 124.);
    test.drag(105., 124.);
    test.release(105., 124., false);
    assert_eq!(test.thumb(), Some(2.));
}

#[test]
fn tab_then_arrows_choose_the_neighbouring_segment() {
    for rtl in [false, true] {
        let mut test = Test::new(rtl);
        test.send(Input::Traverse { forward: true });
        let (next, back) = if rtl {
            ("left", "right")
        } else {
            ("right", "left")
        };
        for (key, expected) in [
            (back, "0"),
            (next, "1"),
            (next, "2"),
            (next, "2"),
            (back, "1"),
        ] {
            test.send(Input::Key(key));
            assert_eq!(test.state()[TAB], expected);
        }
        assert_eq!(test.state()[LOG], "ctctct");

        test.send(Input::Traverse { forward: true });
        for _ in 0..3 {
            test.send(Input::Key(next));
        }
        assert_eq!(test.state()[WIDE], "3");
        let s = test.page.snapshot().unwrap();
        let wide = (0..s.session.instances().len())
            .filter_map(|i| s.layout.element(i))
            .filter(|e| s.layout.layout.tree.n(*e).kind == Kind::Segments)
            .nth(1)
            .unwrap();
        assert!(s.display.drawing().unwrap().segment_offset(s.layout, wide) > 0.);

        test.send(Input::Traverse { forward: true });
        test.busy(true);
        test.send(Input::Key(next));
        assert_eq!(test.state()[HELD], "0");
    }
}

#[test]
fn a_pending_click_is_superseded_only_by_a_step_that_changes_the_value() {
    use super::{ChoiceInput, Effects, Shape, Steps};
    use crate::{controls::step_slider::Geometry, identity::InstanceId};
    let id = InstanceId(1);
    let g = Geometry::new(Size { width: 400., height: 70. }, 4, Default::default(), true, &[], 1.);
    let choice = ChoiceInput { instance: 0, current: 1., shape: Shape::Steps(g) };
    let effects = Effects { calm: false, glass: false };
    for clicked in [1, 2, 3] {
        let mut steps = Steps::default();
        assert_eq!(steps.wake(10.), None);
        let point = Point { x: g.center(clicked), y: g.thumb(0.).y + 10. };
        assert!(steps.press(id, &choice, point, effects, 10.));
        steps.release(id, Some(&choice), effects, 10.);
        if clicked == 1 {
            assert!(steps.is_empty());
            continue;
        }
        assert_eq!(steps.0[0].waiting, Some((clicked, 10. + 0.42)));
        let mut reports = Vec::new();
        steps.report(10.41, |_, i| reports.push(i));
        assert!(reports.is_empty());
        let next = steps.step(id, 1).unwrap();
        assert_eq!(next, (clicked == 2).then_some(3));
        reports.extend(next);
        for at in [10.42, 12.] {
            steps.report(at, |_, i| reports.push(i));
        }
        assert_eq!(reports, [3]);
        steps.follow(12., effects, |_, _| Some(&choice));
        assert_eq!(steps.wake(12.), None);
    }
}

#[test]
fn reducing_motion_mid_drag_or_on_release_only_stops_that_thumbs_animation() {
    use super::{ChoiceInput, Effects, Shape, Steps};
    use crate::{controls::step_slider::Geometry, identity::InstanceId};
    let id = InstanceId(1);
    let g = Geometry::new(Size { width: 400., height: 70. }, 4, Default::default(), true, &[], 1.);
    let choice = ChoiceInput { instance: 0, current: 0., shape: Shape::Steps(g) };
    let normal = Effects { calm: false, glass: true };
    let reduced = Effects { calm: true, glass: true };
    let point = |index| Point { x: g.center(index), y: g.thumb(0.).y + 10. };
    for dragging in [true, false] {
        let mut steps = Steps::default();
        let other = InstanceId(2);
        assert!(steps.press(other, &choice, point(1), normal, 10.));
        assert!(steps.press(id, &choice, point(2), normal, 10.));
        let lifted = steps.thumb(id).unwrap().lens_pose(&g, None);
        assert!(lifted.lifted);
        assert_eq!(lifted.frame, Geometry::lifted(g.thumb(2.)));
        assert_eq!((lifted.frame.width, lifted.frame.height), (46., 28.));
        assert!(steps.thumb(id).unwrap().settle(10.).is_some());
        assert!(steps.looks(10.)[1].1.glass.is_some());
        if dragging {
            for i in [2, 3] {
                steps.drag(id, &choice, point(i), reduced, 10.1);
                assert!(steps.looks(10.1)[1].1.glass.is_none());
                assert_eq!(steps.thumb(id).unwrap().current, i);
                assert!(steps.thumb(id).unwrap().tracking());
            }
        }
        steps.release(id, Some(&choice), reduced, 10.1);
        let target = if dragging { 3 } else { 2 };
        assert_eq!(steps.0[1].waiting, Some((target, 10.1 + 0.42)));
        let s = steps.thumb(id).unwrap();
        assert_eq!(s.current, target);
        assert!(!s.lifted() && s.settle(10.1).is_none());
        assert_eq!(s.lens_pose(&g, None).frame, g.thumb(target as f64));
        assert!(steps.looks(10.1)[1].1.glass.is_none());
        steps.follow(10.1, normal, |key, _| (key == other).then_some(&choice));
        assert!(steps.thumb(id).is_none());
        assert!(steps.looks(10.1)[0].1.glass.is_some());
        assert!(steps.thumb(other).unwrap().settle(10.1).is_some());
        steps.report(12., |_, _| panic!());
    }
}

#[test]
fn a_settled_slider_has_no_pending_frame_or_timer() {
    let mut test = Test::new(false);
    test.click(160., 124.);
    test.wait(0.5);
    assert_eq!(test.state()[STEP], "3");
    assert!(!test.wait(2.));
    assert_eq!(test.thumb(), None);
    assert_eq!(test.page.motion_schedule(), (false, f64::INFINITY));
    assert_eq!(test.page.snapshot().unwrap().display.drawing().unwrap().next_wake(), None);
}

#[test]
fn disabling_a_held_slider_or_briefly_making_it_busy_cancels_the_press() {
    for rtl in [false, true] {
        let mut test = Test::new(rtl);
        test.press(160., 124.);
        assert!(test.thumb().is_some());
        test.busy(true);
        test.busy(false);
        test.release(160., 124., false);
        test.wait(1.);
        assert_eq!(test.state()[STEP], "0");
        test.click(160., 124.);
        test.wait(1.);
        assert_eq!(test.state()[STEP], "3");

        test.press(90., 164.);
        test.set(OFF, true);
        test.release(90., 164., false);
        test.set(OFF, false);
        test.wait(1.);
        assert_eq!(test.state()[MARK], "0");
        test.click(90., 164.);
        test.wait(1.);
        assert_eq!(test.state()[MARK], "2");
    }
}
