#![forbid(unsafe_code)]
use loom_runtime::{
    access::AccessHost,
    controls::{Point, actions::Tap, batch::{Input as Touch, TimedInput}},
    display::{Affine, Effect, Sign, Step},
    layout::{box_model::Size, engine::TextAnswer, page::{TextHost, TextItem}},
    model::Trust,
    page::{Page, Surface},
    session::Event,
};

const RED: [f64; 3] = [1., 0., 0.];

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

#[derive(Clone, Copy, Debug)]
struct Shown {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    color: [f64; 3],
    opacity: f64,
}

struct Screen {
    page: Page<'static>,
    surface: Surface,
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-8
}

impl Screen {
    fn open() -> Self {
        Self::of(include_str!("fixtures/press-answers.txt").trim(), 280.)
    }

    fn of(hex: &str, height: f64) -> Self {
        let digits = (0..hex.len()).step_by(2);
        let data: Vec<u8> = digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let surface = Surface { viewport: Size { width: 100., height }, now: 10., ..Surface::default() };
        let page = Page::open_bytes(data.leak(), Trust::App, &[], &[], surface, &mut Host).unwrap();
        let mut screen = Self { page, surface };
        screen.at(0.);
        screen
    }

    fn touch<const N: usize>(&mut self, time: f64, events: [Touch<'_>; N]) {
        self.surface.now = 10. + time;
        let inputs = events.map(|event| TimedInput { time: self.surface.now, event });
        self.page.step_inputs(&[], &inputs, self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
    }

    fn press(&mut self, time: f64, y: f64) {
        self.touch(time, [Touch::Press { point: Point { x: 50., y } }]);
    }

    fn drag(&mut self, time: f64, y: f64) {
        self.touch(time, [Touch::MovePress { point: Point { x: 50., y }, threshold: 3. }]);
    }

    fn release(&mut self, time: f64, y: f64) {
        self.touch(time, [Touch::Release { point: Point { x: 50., y }, window_local: None, cancelled: false }]);
    }

    fn send(&mut self, time: f64, handler: &str) {
        self.surface.now = 10. + time;
        self.page.step(&[Event::Handler(handler, &[])], &[], self.surface, &mut Host).unwrap();
    }

    fn at(&mut self, time: f64) -> bool {
        self.surface.now = 10. + time;
        self.page.step(&[], &[], self.surface, &mut Host).unwrap().moves_on
    }

    fn all(&self) -> Vec<Shown> {
        let shown = self.page.snapshot().unwrap();
        let scene = shown.display.drawing().unwrap();
        let mut open: Vec<(usize, Affine, f64)> = vec![(usize::MAX, Affine::moved(0., 0.), 1.)];
        let mut fills = Vec::new();
        for (at, command) in scene.commands.iter().enumerate() {
            while open.last().unwrap().0 <= at {
                open.pop();
            }
            let (_, turn, opacity) = *open.last().unwrap();
            match command.step {
                Step::Group { effect, end } => {
                    let inner = scene.flat_turn(effect).map_or(turn, |t| t.then(turn));
                    let opacity = if let Effect::Opacity(share) = effect { opacity * share } else { opacity };
                    open.push((end as usize, inner, opacity));
                }
                Step::Fill { shell, color: [r, g, b, a] } => {
                    let f = shell.frame;
                    let (left, top) = (turn.a * f.x + turn.tx, turn.d * f.y + turn.ty);
                    let (width, height) = (turn.a * f.width, turn.d * f.height);
                    fills.push(Shown { left, top, width, height, color: [r, g, b], opacity: a * opacity });
                }
                _ => {}
            }
        }
        fills
    }

    fn row(&self, row: usize) -> Shown {
        let middle = row as f64 * 40. + 20.;
        let is_row = |s: &&Shown| (s.top + s.height / 2. - middle).abs() < 0.01;
        *self.all().iter().find(is_row).unwrap_or_else(|| panic!("no row {row} in {:?}", self.all()))
    }

    fn opacity(&mut self, time: f64, row: usize) -> f64 {
        self.at(time);
        self.row(row).opacity
    }

    fn scale(&mut self, time: f64, row: usize) -> f64 {
        self.at(time);
        let shown = self.row(row);
        assert!(close(shown.height / 40., shown.width / 100.) && close(shown.left + shown.width / 2., 50.), "{shown:?}");
        shown.width / 100.
    }
}

fn check(shown: f64, wanted: f64) {
    assert!((shown - wanted).abs() < 1e-8, "{shown} instead of {wanted}");
}

#[test]
fn a_held_view_dims_and_comes_back() {
    let mut screen = Screen::open();
    assert!(!screen.at(0.));
    screen.press(1., 20.);
    assert!(screen.page.snapshot().unwrap().moves_on);
    for (time, wanted) in [(1., 1.), (1.0125, 0.83659576), (1.025, 0.67903864), (1.0375, 0.61581641), (1.05, 0.6)] {
        check(screen.opacity(time, 0), wanted);
    }
    assert!(!screen.at(1.1));
    check(screen.opacity(4., 0), 0.6);
    screen.release(5., 20.);
    for (time, wanted) in [(5., 0.6), (5.05, 0.76340424), (5.1, 0.92096136), (5.15, 0.98418359), (5.2, 1.)] {
        check(screen.opacity(time, 0), wanted);
    }
    assert!(!screen.at(5.3));
    check(screen.row(1).opacity, 1.);
}

#[test]
fn a_dim_starts_with_the_frame_that_shows_it_and_turns_back_from_where_it_is() {
    let mut screen = Screen::open();
    screen.press(1., 20.);
    check(screen.opacity(1.01, 0), 1.);
    check(screen.opacity(1.035, 0), 0.67903864);
    screen.release(1.035, 20.);
    check(screen.opacity(1.035, 0), 0.67903864);
    check(screen.opacity(1.135, 0), 0.93657912);
    screen.at(2.);
    screen.press(2., 20.);
    screen.at(2.);
    screen.at(2.1);
    screen.release(2.1, 20.);
    screen.at(2.1);
    check(screen.opacity(2.15, 0), 0.76340424);
    screen.press(2.15, 20.);
    check(screen.opacity(2.15, 0), 0.76340424);
    check(screen.opacity(2.175, 0), 0.63228812);
    check(screen.opacity(2.2, 0), 0.6);
}

#[test]
fn a_release_at_the_first_drawn_press_preserves_one_dimmed_frame() {
    let mut screen = Screen::open();
    screen.surface.renders_frames = true;
    screen.press(1., 20.);
    check(screen.opacity(1., 0), 1.);
    screen.release(1., 20.);
    check(screen.opacity(1.5, 0), 0.6);
    check(screen.opacity(2., 0), 1.);
    assert!(!screen.at(2.1));
}

#[test]
fn a_release_finishes_even_if_the_next_frame_is_late() {
    let mut screen = Screen::open();
    screen.press(1., 20.);
    screen.at(1.);
    check(screen.opacity(1.1, 0), 0.6);
    screen.release(1.1, 20.);
    check(screen.opacity(2., 0), 1.);
    assert!(!screen.at(2.1));
}

#[test]
fn a_press_and_a_release_between_two_frames_leave_no_dim() {
    let mut screen = Screen::open();
    let point = Point { x: 50., y: 20. };
    screen.touch(1., [Touch::Press { point }, Touch::Release { point, window_local: None, cancelled: false }]);
    for time in [1.01, 1.03, 1.06] {
        check(screen.opacity(time, 0), 1.);
    }
    assert!(!screen.at(1.1));
}

#[test]
fn a_dim_starts_with_a_frame_and_not_with_a_later_touch() {
    let mut screen = Screen::open();
    screen.press(1.001, 20.);
    screen.release(1.04, 20.);
    for time in [1.05, 1.06, 1.08] {
        check(screen.opacity(time, 0), 1.);
    }
    screen.press(2.001, 20.);
    screen.drag(2.04, 20.);
    for (time, wanted) in [(2.05, 1.), (2.075, 0.67903864), (2.1, 0.6)] {
        check(screen.opacity(time, 0), wanted);
    }
}

#[test]
fn leaving_a_view_lets_it_go_and_returning_holds_it_again() {
    let mut screen = Screen::open();
    screen.press(1., 20.);
    screen.at(1.);
    check(screen.opacity(1.1, 0), 0.6);
    screen.drag(1.1, 60.);
    screen.at(1.1);
    check(screen.opacity(1.2, 0), 0.92096136);
    check(screen.opacity(1.3, 0), 1.);
    check(screen.row(1).opacity, 1.);
    screen.drag(1.4, 20.);
    screen.at(1.4);
    check(screen.opacity(1.45, 0), 0.6);
    screen.release(1.5, 60.);
    screen.at(1.5);
    check(screen.opacity(1.6, 0), 0.92096136);
}

#[test]
fn a_held_view_shrinks_with_its_background_and_springs_back() {
    let mut screen = Screen::open();
    screen.press(1., 100.);
    for (time, wanted) in [(1., 1.), (1.05, 0.92814099), (1.1, 0.89389561), (1.2, 0.90030081), (1.3, 0.9)] {
        check(screen.scale(time, 2), wanted);
        check(screen.row(2).opacity, 1.);
        assert_eq!(screen.all().len(), 7);
    }
    assert!(!screen.at(1.4));
    screen.release(2., 100.);
    for (time, wanted) in [(2., 0.9), (2.05, 0.97185901), (2.1, 1.00610439), (2.3, 1.)] {
        check(screen.scale(time, 2), wanted);
    }
    assert!(!screen.at(2.4));
}

#[test]
fn an_early_release_springs_from_the_pressed_size() {
    let mut screen = Screen::open();
    screen.press(1., 100.);
    check(screen.scale(1.05, 2), 0.92814099);
    screen.release(1.05, 100.);
    check(screen.scale(1.05, 2), 0.9);
    check(screen.scale(1.1, 2), 0.97185901);
    screen.press(1.1, 100.);
    check(screen.scale(1.1, 2), 0.97185901);
    check(screen.scale(1.15, 2), 0.92022184);
    check(screen.scale(1.4, 2), 0.9);
    screen.release(2., 100.);
    screen.at(2.3);
    screen.press(3., 220.);
    check(screen.scale(3.3, 5), 1.2);
}

#[test]
fn reduced_motion_scales_at_once_and_still_dims() {
    let mut screen = Screen::open();
    screen.surface.reduces_motion = true;
    screen.at(0.);
    screen.press(1., 100.);
    check(screen.scale(1., 2), 0.9);
    screen.release(1.1, 100.);
    check(screen.scale(1.1, 2), 1.);
    screen.press(2., 20.);
    screen.at(2.);
    check(screen.opacity(2.025, 0), 0.67903864);
}

#[test]
fn a_view_with_a_color_for_the_pointer_does_not_dim() {
    let mut screen = Screen::open();
    for (row, start) in [(1, 1.), (3, 2.)] {
        screen.press(start, row as f64 * 40. + 20.);
        screen.at(start);
        check(screen.opacity(start + 0.1, row), 1.);
        screen.release(start + 0.2, row as f64 * 40. + 20.);
        assert!(!screen.at(start + 0.5));
    }
}

#[test]
fn a_disabled_view_dims_and_a_button_that_is_disabled_lets_go() {
    let mut screen = Screen::open();
    screen.press(1., 180.);
    screen.at(1.);
    check(screen.opacity(1.1, 4), 0.2);
    screen.release(1.2, 180.);
    screen.press(2., 260.);
    screen.at(2.);
    check(screen.opacity(2.1, 6), 0.6);
    screen.send(3., "lock");
    check(screen.opacity(3.1, 6), 0.92096136);
    check(screen.opacity(3.2, 6), 1.);
    screen.release(3.3, 260.);
    screen.press(4., 260.);
    screen.at(4.);
    check(screen.opacity(4.1, 6), 1.);
}

#[test]
fn a_press_on_a_field_leaves_its_row_alone_unless_the_field_is_disabled() {
    let mut screen = Screen::of(include_str!("fixtures/press-field-rows.txt").trim(), 120.);
    for (start, row, x, wanted) in [(1., 0, 20., 1.), (2., 0, 80., 0.6), (3., 1, 20., 0.6), (4., 1, 80., 0.6)] {
        let point = Point { x, y: row as f64 * 40. + 20. };
        screen.touch(start, [Touch::Press { point }]);
        screen.at(start);
        check(screen.opacity(start + 0.1, row), wanted);
        screen.touch(start + 0.2, [Touch::Release { point, window_local: None, cancelled: false }]);
        screen.at(start + 0.2);
        check(screen.opacity(start + 0.9, row), 1.);
    }
}

#[test]
fn a_view_that_goes_away_takes_its_answers_along() {
    let mut screen = Screen::open();
    screen.press(1., 260.);
    screen.at(1.);
    screen.at(1.02);
    screen.send(1.03, "hide");
    screen.release(1.04, 260.);
    screen.at(1.05);
    assert!(!screen.at(1.4));
    assert!(screen.all().iter().all(|shown| shown.opacity == 1. && shown.color == RED));
}

#[test]
fn several_views_answer_at_once() {
    let mut screen = Screen::open();
    screen.press(1., 20.);
    screen.at(1.);
    screen.at(1.05);
    screen.release(1.1, 20.);
    screen.press(1.1, 100.);
    screen.at(1.1);
    screen.at(1.2);
    check(screen.row(0).opacity, 0.92096136);
    check(screen.row(2).width / 100., 0.89389561);
}

fn signs() -> Screen {
    Screen::of(include_str!("fixtures/signs.txt").trim(), 340.)
}

impl Screen {
    fn sign(&mut self, name: &str, sign: Sign) {
        self.page.point_out(name, sign).unwrap();
        assert!(self.page.snapshot().unwrap().moves_on && self.page.motion_schedule().0);
    }

    fn one(&self, code: [f64; 3]) -> Shown {
        let color = code.map(|part| part / 255.);
        let all = self.all();
        *all.iter().find(|shown| shown.color == color).unwrap_or_else(|| panic!("no {code:?} in {all:?}"))
    }

    fn opacity_of(&mut self, code: [f64; 3], time: f64) -> f64 {
        self.at(time);
        self.one(code).opacity
    }

    fn lit(&self) -> Vec<Shown> {
        self.all().into_iter().filter(|shown| shown.color == [36. / 255., 129. / 255., 204. / 255.]).collect()
    }
}

const PULSE: [(f64, f64); 7] =
    [(0., 0.), (0.1, 0.54477838), (0.25, 0.94203834), (0.5, 1.), (0.75, 0.94203834), (0.9, 0.54477838), (1., 0.)];

#[test]
fn a_view_pulses_from_what_it_shows_and_ends_there() {
    let mut screen = signs();
    for (name, code, rest) in [("plain", [255., 0., 0.], 1.), ("faint", [254., 0., 0.], 0.8)] {
        let start = screen.surface.now + 1.;
        screen.sign(name, Sign::Pulse { start });
        for (time, share) in PULSE {
            let moves = screen.at(start - 10. + time);
            check(screen.one(code).opacity, rest + (0.5 - rest) * share);
            assert_eq!(moves, time < 1.);
        }
    }
}

#[test]
fn a_second_pulse_begins_where_the_first_one_is() {
    let mut screen = signs();
    screen.sign("plain", Sign::Pulse { start: 11. });
    check(screen.opacity_of([255., 0., 0.], 1.1), 0.72761081);
    screen.sign("plain", Sign::Pulse { start: 11.1 });
    check(screen.opacity_of([255., 0., 0.], 1.1), 0.72761081);
    check(screen.opacity_of([255., 0., 0.], 1.35), 0.51319270);
    check(screen.opacity_of([255., 0., 0.], 1.6), 0.5);
    check(screen.opacity_of([255., 0., 0.], 2.1), 1.);
}

#[test]
fn a_shake_swings_four_times_from_the_step_that_shows_it() {
    let mut screen = signs();
    screen.sign("plain", Sign::Shake { whole: false, start: None });
    let swings = [(1., -3.), (1.01, -1.5), (1.02, 0.), (1.04, 3.), (1.06, 0.), (1.09, -1.5), (1.2, 3.), (1.31, -1.5), (1.32, 0.)];
    for (time, wanted) in swings {
        let moves = screen.at(time);
        check(screen.one([255., 0., 0.]).left, wanted);
        check(screen.one([254., 0., 0.]).left, 0.);
        assert_eq!(moves, time < 1.32);
    }
    screen.sign("plain", Sign::Shake { whole: false, start: None });
    screen.at(2.);
    screen.sign("plain", Sign::Shake { whole: true, start: None });
    screen.at(2.1);
    check(screen.one([255., 0., 0.]).left, -3.);
}

#[test]
fn a_shake_finds_the_view_that_swift_finds() {
    let shaken = |name: &str, whole| {
        let mut screen = signs();
        let rest = screen.at(1.);
        assert!(!rest);
        let before = screen.all();
        screen.page.point_out(name, Sign::Shake { whole, start: None }).unwrap();
        screen.at(2.);
        let moved = |(old, new): &(Shown, Shown)| close(new.left, old.left - 3.);
        let pairs: Vec<_> = before.into_iter().zip(screen.all()).collect();
        assert!(pairs.iter().all(|pair| moved(pair) || close(pair.1.left, pair.0.left)));
        pairs.into_iter().filter(moved).map(|(old, _)| old.color.map(|part| part * 255.)).collect::<Vec<_>>()
    };
    assert_eq!(shaken("plain", false), [[255., 0., 0.]]);
    assert_eq!(shaken("row", false)[0], [0., 0., 255.]);
    assert_eq!(shaken("auth.password", false)[0], [0., 0., 254.]);
    assert_eq!(shaken("code", false)[0], [0., 0., 252.]);
    assert_eq!(shaken("time", false)[0], [0., 0., 251.]);
    assert_eq!(shaken("shared", false), [[253., 0., 0.]]);
    assert_eq!(shaken("shortcut", true)[0], [0., 0., 250.]);
    for name in ["shortcut", "auth.hidden", "missing"] {
        assert!(shaken(name, false).is_empty(), "{name}");
    }
    assert!(shaken("auth.password", true).is_empty());
}

#[test]
fn a_row_lights_up_with_its_divider_and_the_light_follows_the_id() {
    let mut screen = signs();
    let list = screen.one([251., 0., 0.]).top;
    screen.sign("first", Sign::Light { start: 11. });
    screen.at(1.);
    assert!(screen.lit().is_empty());
    for (time, share) in PULSE {
        assert_eq!(screen.at(1. + time), time < 1.);
        let lit = screen.lit();
        if share == 0. {
            assert!(lit.is_empty());
            continue;
        }
        let [light] = lit[..] else { panic!("{lit:?}") };
        assert_eq!((light.left, light.top, light.width, light.height), (0., list, 100., 41.));
        check(light.opacity, share * 0.5 * 0.4);
    }
    screen.sign("first", Sign::Light { start: 13. });
    screen.at(3.2);
    screen.send(3.3, "swap");
    let lit = screen.lit();
    assert_eq!((lit.len(), lit[0].top, lit[0].height), (1, list + 41., 40.));
    screen.sign("first", Sign::Dark);
    assert!(!screen.at(3.4));
    assert!(screen.lit().is_empty());
}

#[test]
fn a_light_stays_inside_the_rounded_card_of_its_row() {
    let mut screen = signs();
    let card = screen.one([249., 0., 0.]);
    screen.sign("carded", Sign::Light { start: 11. });
    screen.at(1.5);
    let lit = screen.lit();
    let [light] = lit[..] else { panic!("{lit:?}") };
    assert_eq!((light.left, light.top, light.width, light.height), (card.left, card.top + 10., 60., 40.));
}

#[test]
fn a_sign_waits_for_the_events_of_the_next_step_and_ends_with_its_view() {
    let mut screen = signs();
    screen.page.point_out("gone", Sign::Pulse { start: 11. }).unwrap();
    screen.page.point_out("gone", Sign::Shake { whole: false, start: None }).unwrap();
    screen.at(1.1);
    check(screen.one([252., 0., 0.]).opacity, 0.72761081);
    check(screen.one([252., 0., 0.]).left, -3.);
    screen.send(1.12, "hide");
    assert!(!screen.at(1.14));
    screen.page.point_out("gone", Sign::Light { start: 11.2 }).unwrap();
    screen.at(1.4);
    assert!(screen.lit().is_empty());
    assert!(!screen.at(2.3));
    screen.page.point_out("second", Sign::Shake { whole: false, start: None }).unwrap();
    screen.send(3., "swap");
    let shift = |screen: &Screen, code| screen.one(code).left;
    check(shift(&screen, [250., 0., 0.]) - shift(&screen, [251., 0., 0.]), 3.);
    assert!(screen.page.point_out("plain", Sign::Pulse { start: f64::NAN }).is_err());
    assert!(screen.page.snapshot().is_ok());
}

#[test]
fn glass_presses_stay_with_the_page() {
    let mut screen = Screen::of(include_str!("fixtures/glass-press.txt").trim(), 160.);
    for y in [20., 60., 100., 140.] {
        let point = Point { x: 50., y };
        let route = screen.page.pointer_route_with_platform(point, true, false, false, |_, _| false).unwrap();
        assert!(route == loom_runtime::controls::page::PointerRoute::Page, "at {y}");
        screen.press(y, y);
        screen.drag(y + 0.1, 180.);
        screen.release(y + 0.2, 180.);
        screen.press(y + 1., y);
        screen.touch(y + 1.1, [Touch::CancelPress]);
        screen.release(y + 1.2, y);
        screen.press(y + 2., y);
        screen.release(y + 2.1, y);
    }
    assert_eq!(screen.page.snapshot().unwrap().session.state()[0], loom_runtime::model::Value::Int(4));
}

fn pulled(screen: &Screen) -> Vec<Affine> {
    let shown = screen.page.snapshot().unwrap();
    let scene = shown.display.drawing().unwrap();
    let turn = |step| if let Step::Group { effect: effect @ Effect::Transform(_), .. } = step { scene.flat_turn(effect) } else { None };
    scene.commands.iter().filter_map(|command| turn(command.step)).filter(|t| *t != Affine::moved(t.tx, t.ty)).collect()
}

fn near(shown: Affine, [across, down, x, y]: [f64; 4]) {
    let moved = [x + 50. * (1. - across), y];
    for (shown, wanted) in [(shown.a, across), (shown.d, down), (shown.tx, moved[0]), (shown.ty, moved[1])] {
        assert!((shown - wanted).abs() < 1e-6, "{shown} instead of {wanted}");
    }
}

fn glass_screen() -> Screen {
    Screen::of(include_str!("fixtures/glass-press.txt").trim(), 160.)
}

#[test]
fn pressed_glass_grows_follows_the_pointer_and_springs_back() {
    for top in [0., 40.] {
        let (width, height, middle) = if top == 0. { (100., 40., 20.) } else { (60., 30., 60.) };
        let mut screen = glass_screen();
        assert!(pulled(&screen).is_empty());
        screen.press(1., top + 20.);
        assert!(screen.at(1.05));
        let grown = 1. + 4. / width;
        let part = pulled(&screen)[0].a;
        assert!(part > 1. && part < grown, "{part}");
        assert!(!screen.at(2.));
        near(pulled(&screen)[0], [grown, grown, 0., middle * (1. - grown)]);
        screen.drag(2.1, top + 60.);
        let aspect: f64 = width / height;
        let share = 1. - 1. / ((40. / height) / (5. * aspect) + 1.);
        let long = 1. + (16. / aspect / height) * share * aspect;
        near(pulled(&screen)[0], [grown / long, grown * long, 0., 24. * share + middle * (1. - grown * long)]);
        screen.release(2.2, top + 60.);
        assert!(screen.at(2.25));
        assert!(!pulled(&screen).is_empty());
        assert!(!screen.at(6.));
        assert!(pulled(&screen).is_empty());
    }
}

#[test]
fn a_released_glass_springs_back_once() {
    let shown = |moves: bool| {
        let mut screen = glass_screen();
        screen.press(1., 20.);
        screen.at(2.);
        screen.release(2.1, 20.);
        if moves {
            screen.drag(2.13, 30.);
        }
        screen.at(2.16);
        pulled(&screen)[0].a
    };
    check(shown(true), shown(false));
}

#[test]
fn cancelled_glass_lets_go_and_reduced_motion_keeps_it_still() {
    let mut screen = glass_screen();
    screen.press(1., 20.);
    screen.at(2.);
    screen.touch(2.1, [Touch::CancelPress]);
    screen.at(6.);
    assert!(pulled(&screen).is_empty());
    screen.press(7., 100.);
    screen.at(7.5);
    assert!(pulled(&screen).is_empty());
    screen.release(7.6, 100.);
    screen.surface.reduces_motion = true;
    screen.press(8., 20.);
    screen.drag(8.1, 60.);
    screen.at(8.5);
    assert!(pulled(&screen).is_empty());
}
