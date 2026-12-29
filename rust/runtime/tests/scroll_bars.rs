#![forbid(unsafe_code)]
use loom_runtime::{
    access::{AccessHost, Role},
    controls::{
        Point,
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        scroll::PageDirection,
        wheel::Phase,
    },
    display::Step,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::Kind,
    },
    model::Trust,
    page::{AccessAction, Page, Scroll, Surface},
};

const PAGES: &str = include_str!("fixtures/scroll-bars.txt");
const PLAIN: usize = 0;
const HIDDEN: usize = 1;
const INSETS: usize = 2;
const SHORT: usize = 3;
const ACROSS: usize = 4;
const TWO: usize = 5;
const OVERLAPPING: usize = 6;

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn bytes(page: usize) -> Vec<u8> {
    let hex = PAGES.lines().nth(page).unwrap();
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn at(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

struct Window<'a> {
    page: Page<'a>,
    surface: Surface,
}

impl<'a> Window<'a> {
    fn open(data: &'a [u8], right_to_left: bool) -> Self {
        let viewport = Size { width: 200., height: 200. };
        let surface = Surface { viewport, now: 5., right_to_left, accessibility: true, ..Surface::default() };
        let mut page = Page::open_bytes(data, Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        Self { page, surface }
    }

    fn send(&mut self, inputs: &[Touch<'_>]) {
        let time = self.surface.now;
        let inputs: Vec<_> = inputs.iter().map(|&event| TimedInput { time, event }).collect();
        self.page.step_inputs(&[], &inputs, self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
    }

    fn wait(&mut self, seconds: f64) {
        self.surface.now += seconds;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
    }

    fn hover(&mut self, x: f64, y: f64) {
        self.send(&[Touch::Hover { point: at(x, y), leave_local: None, content_changed: false }]);
    }

    fn press(&mut self, x: f64, y: f64) {
        self.send(&[Touch::ClickPress { point: at(x, y), clicks: 1 }]);
    }

    fn drag(&mut self, x: f64, y: f64) {
        self.send(&[
            Touch::MovePress { point: at(x, y), threshold: 3. },
            Touch::Hover { point: at(x, y), leave_local: None, content_changed: false },
        ]);
    }

    fn release(&mut self, x: f64, y: f64) {
        self.send(&[Touch::Release { point: at(x, y), window_local: None, cancelled: false }]);
    }

    fn wheel(&mut self, x: f64, dy: f64) {
        let (phase, momentum) = (Phase::Changed, Phase::None);
        self.send(&[Touch::Wheel { point: at(x, 100.), dx: 0., dy, phase, momentum, precise: true, modifiers: 0, inverted: false }]);
    }

    fn list(&self) -> u32 {
        let snap = self.page.snapshot().unwrap();
        (0..snap.session.instances().len() as u32)
            .find(|&i| snap.layout.element(i as usize).is_some_and(|e| snap.layout.layout.tree.n(e).kind == Kind::Scroll))
            .unwrap()
    }

    fn offset(&self) -> f64 {
        let list = self.list() as usize;
        let snap = self.page.snapshot().unwrap();
        snap.layout.layout.tree.offset(snap.layout.element(list).unwrap()).y
    }

    fn bars(&self) -> Vec<([f64; 4], f64)> {
        let snap = self.page.snapshot().unwrap();
        let commands = snap.display.drawing().map_or(&[][..], |scene| &scene.commands);
        let bars = commands.iter().filter_map(|command| match command.step {
            Step::Fill { shell, color } if shell.radii == [shell.frame.width / 2.; 4] => {
                let frame = shell.frame;
                Some(([frame.x, frame.y, frame.width, frame.height], color[3]))
            }
            _ => None,
        });
        bars.collect()
    }

    fn bar(&self) -> ([f64; 4], f64) {
        let bars = self.bars();
        assert_eq!(bars.len(), 1, "{bars:?}");
        bars[0]
    }
}

#[test]
fn a_scroll_shows_the_bar_for_a_second_and_it_fades() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    assert_eq!(window.bars(), []);
    window.wheel(100., -80.);
    assert_eq!(window.offset(), 80.);
    let (frame, full) = window.bar();
    assert_eq!(frame, [195., 16., 3., 40.]);
    let (_, due) = window.page.motion_schedule();
    assert!(near(due, 6.), "{due}");
    window.wait(0.9);
    assert_eq!(window.bar(), (frame, full));
    window.wait(0.25);
    let (still, half) = window.bar();
    assert_eq!(still, frame);
    assert!(near(half, full / 2.), "{half} {full}");
    window.wait(0.2);
    assert_eq!(window.bars(), []);
    assert_eq!(window.page.motion_schedule(), (false, f64::INFINITY));
}

#[test]
fn a_skinned_track_has_one_geometry_for_display_and_dragging_and_its_own_clock() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.surface.indicator = Some(loom_runtime::controls::scroll::Indicator {
        width: 8., expanded: 10., radius: 4., inset: 4., top: Some(10.), bottom: Some(10.),
        hold: 0.4, fade: 0.6, color: Some([0.1, 0.2, 0.3, 0.8]),
    });
    window.wait(0.);
    let list = window.page.snapshot().unwrap().session.instances()[window.list() as usize].identity;
    assert_eq!(window.page.indicator_strength(list), Some(0.));
    window.hover(187., 28.);
    assert_eq!(window.page.indicator_strength(list), Some(1.));
    assert_eq!(window.bar(), ([186., 10., 10., 36.], 0.8));
    window.press(187., 28.);
    window.drag(187., 100.);
    assert_eq!(window.offset(), 400.);
    window.drag(187., 200.);
    window.release(187., 200.);
    window.hover(90., 100.);
    assert_eq!(window.offset(), 800.);
    window.wait(0.7);
    let (frame, alpha) = window.bar();
    assert_eq!(frame, [188., 154., 8., 36.]);
    assert!(near(alpha, 0.4), "{alpha}");
    assert!(near(window.page.indicator_strength(list).unwrap(), 0.5));
    window.wait(0.4);
    assert_eq!(window.page.indicator_strength(list), Some(0.));
    assert!(window.bars().is_empty());
    window.surface.indicator = None;
    window.wait(0.);
    window.hover(187., 28.);
    assert!(window.bars().is_empty());
    window.hover(195., 28.);
    assert_eq!(window.bar().0, [191., 160., 7., 40.]);
}

#[test]
fn a_page_whose_host_draws_its_own_bars_has_none_and_rests() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.page.set_native_loops();
    window.wheel(100., -80.);
    assert_eq!(window.offset(), 80.);
    for x in [100., 195.] {
        window.hover(x, 100.);
        assert_eq!(window.bars(), []);
        assert_eq!(window.page.motion_schedule(), (false, f64::INFINITY));
        assert!(!window.page.snapshot().unwrap().moves_on);
    }
}

#[test]
fn every_way_of_scrolling_shows_the_bar() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    let list = window.list();
    for scroll in [
        Touch::TurnPage { instance: list, direction: PageDirection::Down },
        Touch::ScrollBy { instance: list, distance: 30. },
    ] {
        window.send(&[scroll]);
        assert_eq!(window.bars().len(), 1);
        window.wait(2.);
        assert_eq!(window.bars(), []);
    }
    window.page.step(&[], &[Scroll { instance: list, distance: 10. }], window.surface, &mut Host).unwrap();
    assert_eq!(window.bars().len(), 1);
    window.wait(2.);
    assert_eq!(window.bars(), []);
    let snap = window.page.snapshot().unwrap();
    let row = snap.access.iter().position(|node| node.role == Role::ScrollBar).unwrap() as u32;
    let revision = snap.revision;
    assert!(window.page.accessibility_action(revision, row, AccessAction::Increment, Tap::default(), &mut Host).unwrap());
    assert_eq!(window.bars().len(), 1);
}

#[test]
fn a_list_that_moves_to_the_focused_control_shows_no_bar() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    let list = window.list();
    for bars in [0, 1] {
        if bars == 0 {
            window.page.reveal_focus_next();
        }
        window.page.step(&[], &[Scroll { instance: list, distance: 10. }], window.surface, &mut Host).unwrap();
        assert_eq!(window.bars().len(), bars);
    }
    assert_eq!(window.offset(), 20.);
}

#[test]
fn the_bar_grows_under_the_pointer_and_fades_when_it_leaves() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.hover(187., 100.);
    assert_eq!(window.bars(), []);
    window.hover(189., 100.);
    let (frame, full) = window.bar();
    assert_eq!(frame, [191., 0., 7., 40.]);
    window.wait(10.);
    assert_eq!(window.bar(), (frame, full));
    assert_eq!(window.page.motion_schedule(), (false, f64::INFINITY));
    window.hover(100., 100.);
    assert_eq!(window.bar(), ([195., 0., 3., 40.], full));
    window.wait(1.15);
    assert!(near(window.bar().1, full / 2.));
    window.wait(1.);
    assert_eq!(window.bars(), []);
    window.hover(195., 100.);
    window.send(&[Touch::Leave]);
    assert_eq!(window.bar().0[2], 3.);
}

#[test]
fn a_key_shows_the_bar_also_at_the_end_of_the_list() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.send(&[Touch::Key("left")]);
    assert_eq!(window.bars(), []);
    window.send(&[Touch::Key("up")]);
    assert_eq!((window.offset(), window.bars().len()), (0., 1));
    window.wait(5.);
    assert_eq!(window.bars(), []);
}

#[test]
fn a_held_bar_stays_large_until_it_is_let_go() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.press(195., 10.);
    assert_eq!(window.bar().0, [191., 0., 7., 40.]);
    window.drag(20., 90.);
    assert_eq!(window.offset(), 400.);
    assert_eq!(window.bar().0, [191., 80., 7., 40.]);
    window.send(&[Touch::Leave]);
    window.wait(5.);
    assert_eq!(window.bar().0[2], 7.);
    window.release(20., 90.);
    assert_eq!(window.bar().0, [195., 80., 3., 40.]);
}

#[test]
fn a_press_with_shift_jumps_to_the_pointer() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    let press = Touch::ClickPress { point: at(195., 100.), clicks: 1 };
    window.send(&[Touch::HoldShift, press]);
    assert_eq!(window.offset(), 400.);
    window.drag(195., 120.);
    assert_eq!(window.offset(), 500.);
    window.release(195., 120.);
    window.press(195., 190.);
    assert_eq!(window.offset(), 676.);
    window.release(195., 190.);
    window.send(&[Touch::HoldShift, Touch::ClickPress { point: at(100., 100.), clicks: 1 }]);
    window.release(100., 100.);
    window.press(195., 1.);
    assert_eq!(window.offset(), 500.);
}

#[test]
fn a_press_for_a_host_that_turns_the_pages_itself_still_drags_the_knob() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    let press = |y| [Touch::KeepPage, Touch::ClickPress { point: at(195., y), clicks: 1 }];
    window.send(&press(100.));
    window.drag(20., 150.);
    assert_eq!((window.offset(), window.bar().0[2]), (0., 7.));
    window.release(20., 150.);
    window.send(&press(10.));
    window.drag(20., 90.);
    assert_eq!(window.offset(), 400.);
    window.release(20., 90.);
    window.press(195., 190.);
    assert_eq!(window.offset(), 576.);
}

#[test]
fn a_pointer_that_moves_without_a_button_lets_the_knob_go() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.press(195., 10.);
    window.drag(195., 90.);
    window.send(&[Touch::Hover { point: at(100., 90.), leave_local: None, content_changed: true }]);
    window.drag(195., 50.);
    assert_eq!(window.offset(), 200.);
    window.send(&[Touch::Hover { point: at(100., 90.), leave_local: None, content_changed: false }]);
    window.drag(195., 160.);
    assert_eq!(window.offset(), 200.);
}

#[test]
fn a_drag_that_began_in_a_row_leaves_the_bar_alone() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.press(100., 100.);
    window.drag(195., 100.);
    window.send(&[Touch::Hover { point: at(195., 100.), leave_local: None, content_changed: true }]);
    assert_eq!(window.bars(), []);
    window.release(195., 100.);
    window.hover(195., 100.);
    assert_eq!(window.bar().0[2], 7.);
}

#[test]
fn a_pulled_edge_shortens_the_bar() {
    let data = bytes(PLAIN);
    let mut window = Window::open(&data, false);
    window.wheel(100., 40.);
    let pulled = window.offset();
    assert!(pulled < 0.);
    let [_, y, _, height] = window.bar().0;
    assert_eq!(y, 0.);
    assert!(near(height, 40. + pulled), "{height} {pulled}");
}

#[test]
fn insets_and_hidden_bars_count_and_the_bar_stays_on_the_right() {
    let expected = [
        (INSETS, false, Some([195., 60., 3., 24.])),
        (PLAIN, true, Some([195., 0., 3., 40.])),
        (HIDDEN, false, None),
        (SHORT, false, None),
    ];
    for (page, right_to_left, expected) in expected {
        let data = bytes(page);
        let mut window = Window::open(&data, right_to_left);
        window.wheel(100., -1.);
        window.wheel(100., 1.);
        let bars: Vec<_> = window.bars().iter().map(|bar| bar.0).collect();
        assert_eq!(bars, expected.into_iter().collect::<Vec<_>>(), "{page}");
        window.hover(195., 100.);
        assert_eq!(window.bars().len(), usize::from(expected.is_some()), "{page}");
    }
    let data = bytes(ACROSS);
    let mut window = Window::open(&data, false);
    window.hover(195., 100.);
    assert_eq!(window.bars(), []);
}

#[test]
fn only_the_list_that_moved_last_shows_a_fading_bar() {
    let data = bytes(TWO);
    let mut window = Window::open(&data, false);
    window.wheel(50., -40.);
    assert_eq!(window.bar().0, [95., 8., 3., 40.]);
    window.hover(195., 100.);
    let frames: Vec<_> = window.bars().iter().map(|bar| bar.0).collect();
    assert_eq!(frames, [[95., 8., 3., 40.], [191., 0., 7., 40.]]);
    window.hover(150., 100.);
    assert_eq!(window.bar().0, [195., 0., 3., 40.]);
}

#[test]
fn hiding_the_front_list_releases_the_next_precise_wheel_event() {
    use loom_runtime::{
        model::SlotId,
        session::{Event, Input},
    };

    let data = bytes(OVERLAPPING);
    for hidden in [false, true] {
        let mut window = Window::open(&data, false);
        let front = window.page.named_instance("front").unwrap() as usize;
        let front_offset = |window: &Window<'_>| {
            let snap = window.page.snapshot().unwrap();
            snap.layout
                .layout
                .tree
                .offset(snap.layout.element(front).unwrap())
                .y
        };
        window.wheel(100., -40.);
        assert_eq!((front_offset(&window), window.offset()), (40., 0.));
        window.surface.now += 0.05;
        let hide = Event::Set(SlotId(0), Input::Bool(hidden));
        window
            .page
            .step(&[hide], &[], window.surface, &mut Host)
            .unwrap();
        window.wheel(100., -30.);
        let expected = if hidden { (40., 30.) } else { (70., 0.) };
        assert_eq!((front_offset(&window), window.offset()), expected);
    }
}
