use super::*;
use crate::desktop::{backdrop::{LoomBackdrop, loom_backdrop}, blend, glass::loom_glass, media::{self, loom_image_paint, tests::{Photo, exclusive}}, stage::{*, cycle::REFUSES, soft::{loom_turn_begin, loom_turn_end}}, text};
use crate::glass::tests::shift_program;
use gpui::{AnyWindowHandle, RequestFrameOptions, TestAppContext, TestBackgroundExecutorExt as _};
use std::{collections::HashMap, ffi::CStr};

const EVERY: f64 = 0.04;
const COLORS: [u32; 5] = [0xff3b30ff, 0x34c759cc, 0x007affff, 0xffcc0066, 0xffffff33];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Content {
    Bare,
    Two,
    Cut,
    Round,
    RoundCut,
    Pill,
    Faded,
    Grouped,
    Masked,
    Blurred,
    Mixed,
    Behind,
    Above,
    Between,
    Covered,
    Apart,
    Cast,
    Veiled,
    Paced,
    Steady,
    Other,
    Offbeat,
    Gone,
    Parts,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Block([f32; 4], f32, u32),
    Rounded([f32; 4]),
    Glass(u32),
    Frost([f32; 4], f32, f32),
    Gradient([f32; 4], f32, u32, u32, Option<u32>),
    Shadow([f32; 4], u32),
    Line([f32; 4], u32),
    Cut([f32; 4]),
    Faded,
    Mixed([f32; 4], u32),
    RoundOpen,
    RoundClose([f32; 4], f32),
    FadeOpen,
    FadeClose(f32),
    GroupOpen([f32; 4]),
    GroupClose(f32),
    Wheel(f32, f32),
    Emoji(f32),
    ClipOpen([f32; 4]),
    ClipClose,
    Text(usize, [f32; 3], f32, u32),
    Moving(f32, f32),
    Flash,
    Picture(u32, [f32; 4]),
    Turned([f32; 4], f32, u32),
    BlurOpen,
    BlurClose(f32),
    Pattern([f32; 4], bool),
}

#[derive(Clone, Copy, Debug)]
enum Look {
    Plain,
    Blurred,
    Faded,
    Turned,
    Shaded,
}

const WORDS: [&[(&CStr, f32, u32, u32)]; 9] = [
    &[(c"Hello, how are you today?", 9., 0, 0xffffffff)],
    &[(c"\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}, \u{43a}\u{430}\u{43a} \u{434}\u{435}\u{43b}\u{430}?", 10., 0, 0xffe080ff)],
    &[(c"ok", 11., 0, 0xffffffff)],
    &[(c"12:45", 8., 0, 0xa0c0ffc0)],
    &[(c"fine \u{1f44d} thanks", 10., 0, 0xffffffff)],
    &[(c"e\u{301}a\u{30a} q\u{323}\u{308} marks", 10., 0, 0xffffffff)],
    &[(c"many ", 9., 0, 0xff8080ff), (c"colors ", 9., 0, 0x80ff80ff), (c"here", 9., 0, 0x8080ffff)],
    &[(c"small and ", 8., 0, 0xffffffff), (c"large", 12., 0, 0xffffffff)],
    &[(c"\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} abc", 10., 0, 0xffffffff)],
];

thread_local! {
    static TEXTS: RefCell<HashMap<usize, u32>> = RefCell::default();
    static PARTS: RefCell<Vec<Part>> = const { RefCell::new(Vec::new()) };
    static CONTENT: Cell<Content> = const { Cell::new(Content::Bare) };
    static STAGED: Cell<u32> = const { Cell::new(0) };
    static PLAYED: Cell<bool> = const { Cell::new(false) };
    static LAST: Cell<f64> = const { Cell::new(0.) };
    static WAIT: Cell<Option<f64>> = const { Cell::new(None) };
    static PICTURE: Cell<u32> = const { Cell::new(0) };
    static DRAWN: Cell<bool> = const { Cell::new(false) };
    static ENDS: Cell<f64> = const { Cell::new(f64::INFINITY) };
    static EMOJI: Cell<u32> = const { Cell::new(0) };
    static LOOK: Cell<Look> = const { Cell::new(Look::Plain) };
    static MARKS: RefCell<Vec<(u32, f32, f32)>> = const { RefCell::new(Vec::new()) };
    static INK: Rc<gpui::EffectImage> = Rc::new(gpui::EffectImage {
        texture: gpui::EffectTexture { size: [8, 8], format: gpui::EffectFormat::Rgba8Unorm, mip_levels: 1 },
        contents: gpui::EffectContents::Pixels((0..64_u8).flat_map(|at| [0, 0, 0, at * 4]).collect()),
    });
}

fn block(x: f32, y: f32, w: f32, h: f32, color: u32) {
    loom_quad(x, y, w, h, 6., 6., 6., 6., color, 0., 0);
}

fn mark(x: f32, y: f32, time: f64) {
    let part = (time * 7.31).fract() as f32;
    match LOOK.get() {
        Look::Plain => plain_mark(x, y, time),
        Look::Blurred => [Part::BlurOpen, Part::Block([x + 10. * part, y, 8., 8.], 2., 0x34c759ff), Part::BlurClose(2.)].iter().for_each(|part| show(part, time)),
        Look::Faded => [Part::FadeOpen, Part::Block([x + 10. * part, y, 8., 8.], 2., 0x34c759ff), Part::Block([x + 4., y + 4., 8., 8.], 2., 0xff3b30ff), Part::FadeClose(0.4)].iter().for_each(|part| show(part, time)),
        Look::Turned => show(&Part::Turned([x, y, 20., 14.], 30., 0xff0000ff | (part * 65535.) as u32 * 256), time),
        Look::Shaded => [Part::FadeOpen, Part::Shadow([x, y, 8. + 10. * part, 8.], 0x000000a0), Part::Block([x + 4., y + 4., 8., 8.], 2., 0x34c759ff), Part::FadeClose(0.4)].iter().for_each(|part| show(part, time)),
    }
}

fn plain_mark(x: f32, y: f32, time: f64) {
    let (step, turn) = ((time / EVERY) as usize, (time * 1.3).fract() as f32);
    let lines = [2, 0, 1, 3, 0, 4, 1][step % 7];
    for line in 0..lines {
        loom_path_begin();
        loom_path_move(x + 9. * line as f32, y);
        loom_path_line(x + 30. * turn, y + 14.);
        loom_path_stroke(0xff3b30c0, 3.3, 1, 1);
    }
    if lines > 2 {
        block(x + 20. * turn, y + 4., 8., 8., 0x34c75980);
    }
}

fn wait(time: f64) -> f64 {
    WAIT.get().filter(|_| time < ENDS.get()).unwrap_or(-1.)
}

extern "C" fn mark_again(part: u32, elapsed: f64) -> f64 {
    let (_, x, y) = MARKS.with_borrow(|marks| *marks.iter().find(|mark| mark.0 == part).unwrap());
    let time = LAST.get() + elapsed;
    assert!(!path_cycle_at(&COLORS, time, EVERY));
    mark(x, y, time);
    wait(time)
}

fn moving(x: f32, y: f32, time: f64) {
    loom_part_begin();
    mark(x, y, time);
    let part = loom_part_end(wait(time), mark_again);
    MARKS.with_borrow_mut(|marks| marks.push((part, x, y)));
    PLAYED.set(PLAYED.get() & (part > 0 || wait(time) < 0.));
    loom_path_begin();
    loom_path_move(x, y);
    loom_path_line(x + 20., y + 14.);
}

fn wheel(x: f32, y: f32, time: f64, every: f64, colors: &[u32]) {
    let ring = [colors, colors].concat();
    let turn = (time / every).floor().rem_euclid(colors.len() as f64) as usize;
    for first in 0..colors.len() {
        loom_path_begin();
        loom_path_move(x + 7. * first as f32, y);
        loom_path_line(x + 7. * first as f32 + 3., y + 14.);
        PLAYED.set(PLAYED.get() & path_cycle_at(&ring[first..][..colors.len()], time, every));
        loom_path_stroke(ring[first + turn], 3.3, 1, 1);
    }
}

fn show(part: &Part, time: f64) {
    match *part {
        Part::Block([x, y, w, h], radius, color) => loom_quad(x, y, w, h, radius, radius, radius, radius, color, 0., 0),
        Part::Rounded([x, y, w, h]) => {
            DRAWN.set(loom_image_paint(PICTURE.get(), 0., x, y, w, h, x, y, w, h, 3., 3., 3., 3., 0, 1., 1., None));
        }
        Part::Glass(side) => assert!(loom_glass(shift_program(side, 0.).as_slice().into())),
        Part::Frost(frame, radius, opacity) => {
            let look = LoomBackdrop { blur: 3., saturation: 1.4, opacity, tint: 0x40506060, ..Default::default() };
            assert!(loom_backdrop(frame, [radius; 4], look, &[]));
        }
        Part::Gradient([x, y, w, h], angle, a, b, c) => {
            loom_gradient(angle);
            loom_gradient_stop(0., a);
            if let Some(mid) = c {
                loom_gradient_stop(0.5, mid);
            }
            loom_gradient_stop(1., b);
            loom_quad(x, y, w, h, 2., 2., 2., 2., 0, 0., 0);
        }
        Part::Shadow([x, y, w, h], color) => loom_shadow(x, y, w, h, 4., 4., 4., 4., 0., 2., 8., 0., false, color),
        Part::Line([x, y, w, h], color) => {
            loom_path_begin();
            loom_path_move(x, y);
            loom_path_line(x + w, y + h);
            loom_path_stroke(color, 3., 1, 1);
        }
        Part::Cut([x, y, w, h]) => {
            loom_clip_push(x, y, w, h);
            block(x - 4., y - 4., w, h, 0xff8040c0);
            block(x + 6., y + 6., w, h, 0x4080ffc0);
            loom_clip_pop();
        }
        Part::Faded => {
            loom_fade_begin();
            block(4., 4., 30., 40., 0x208020ff);
            block(24., 4., 30., 40., 0x802020ff);
            loom_fade_end(0.4);
        }
        Part::Mixed([x, y, w, h], color) => {
            loom_blend(1, false);
            loom_quad(x, y, w, h, 0., 0., 0., 0., color, 0., 0);
        }
        Part::RoundOpen => loom_round_begin(),
        Part::RoundClose(frame, radius) => loom_round_end(frame, [radius; 4], false),
        Part::FadeOpen => {
            assert!(loom_fade_begin());
        }
        Part::FadeClose(opacity) => {
            assert!(loom_fade_end(opacity));
        }
        Part::GroupOpen([x, y, w, h]) => {
            assert!(loom_group_begin(x, y, w, h, true));
        }
        Part::GroupClose(opacity) => {
            assert!(loom_group_end(1, opacity));
        }
        Part::Wheel(x, y) => wheel(x, y, time, EVERY, &COLORS),
        Part::Emoji(scale) => {
            if text::block(EMOJI.get()).is_none() {
                text::loom_text_begin();
                text::loom_text_span(c"\u{1f600}\u{1f525}\u{1f44b}\u{1f60d}\u{1f389}\u{1f44d}\u{1f680}\u{1f604}\u{1f60e}\u{1f973}\u{1f64f}\u{1f4af}\u{1f622}\u{1f914}".into(), c".SystemUIFont".into(), 6., 400., 0, 0xff, 0., 0.);
                text::loom_text_line(0, u32::MAX, false, 0, 0);
                EMOJI.set(text::loom_text_end());
            }
            loom_text_paint(EMOJI.get(), 0, 4., 40., scale, 1., false, 0);
        }
        Part::Pattern([x, y, w, h], effects) => {
            glass::set_window_effects(effects);
            let (picture, blend) = (INK.with(Rc::clone), blend::Blend::new(8, false).unwrap());
            assert!(pattern(blend::Pattern { blend, bounds: rect(x, y, w, h), radii: Default::default(), tile: rect(0., 0., 16., 16.), columns: 8, opacity: 1., id: 1, picture, is_covered: false }));
        }
        Part::BlurOpen => loom_blur_begin(),
        Part::BlurClose(sigma) => assert!(loom_blur_end(sigma)),
        Part::ClipOpen([x, y, w, h]) => loom_clip_push(x, y, w, h),
        Part::Picture(id, [x, y, w, h]) => assert!(media::loom_image_paint(id, 0., x, y, w, h, x, y, w, h, 0., 0., 0., 0., 0, 1., 1., None)),
        Part::ClipClose => loom_clip_pop(),
        Part::Text(words, [x, y, scale], opacity, ink) => loom_text_paint(text_of(words), 0, x, y, scale, opacity, ink > 0, ink),
        Part::Moving(x, y) => moving(x, y, time),
        Part::Flash => {
            extern "C" fn flash(_: u32, _: f64) -> f64 {
                block(70., 42., 14., 8., 0xff3b30ff);
                1.
            }
            loom_part_begin();
            block(63., 41., 12., 8., 0x34c759ff);
            loom_part_end(0., flash);
        }
        Part::Turned([x, y, w, h], degrees, color) => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            assert!(loom_turn_begin());
            loom_gradient(0.);
            loom_gradient_stop(0., color);
            loom_gradient_stop(1., 0xffffff00);
            loom_quad(-w / 2., -h / 2., w, h, 0., 0., 0., 0., 0, 0., 0);
            assert!(loom_turn_end(cos, sin, -sin, cos, x + w / 2., y + h / 2., 1.));
        }
    }
}

fn text_of(words: usize) -> u32 {
    TEXTS.with_borrow_mut(|texts| {
        *texts.entry(words).or_insert_with(|| {
            text::loom_text_begin();
            for &(words, size, flags, color) in WORDS[words] {
                text::loom_text_span(words.into(), c".SystemUIFont".into(), size, 400., flags, color, 0., 0.);
            }
            text::loom_text_line(0, u32::MAX, false, 0, 0);
            text::loom_text_end()
        })
    })
}

extern "C" fn draw(_: f32, _: f32, _: f32, time: f64) {
    STAGED.set(STAGED.get() + 1);
    PLAYED.set(true);
    LAST.set(time);
    let content = CONTENT.get();
    loom_quad(0., 0., 120., 90., 0., 0., 0., 0., 0x1c2733ff, 0., 0);
    block(4., 4., 60., 40., 0x3390ecff);
    MARKS.take();
    let ring = |x, y| match WAIT.get() {
        Some(_) => moving(x, y, time),
        None => wheel(x, y, time, EVERY, &COLORS),
    };
    match content {
        Content::Bare => ring(10., 10.),
        Content::Two => {
            ring(10., 10.);
            (0..20).for_each(|at| block(5. * at as f32, 50., 4., 8., 0xffffff80));
            wheel(30.4, 60.3, time, 0.07, &COLORS[..3]);
        }
        Content::Cut => {
            loom_clip_push(12., 12., 20., 7.5);
            ring(10., 10.);
            loom_clip_pop();
        }
        Content::Round | Content::RoundCut => {
            loom_round_begin();
            ring(10., 10.);
            let (x, y, radius) = if content == Content::Round { (-10., -10., 4.) } else { (8., 8., 12.) };
            loom_round_end([x, y, 80., 50.], [radius; 4], false);
        }
        Content::Pill => {
            loom_round_begin();
            block(0., 0., 80., 60., 0x204080ff);
            ring(16., 9.);
            loom_round_end([8., 6., 50., 20.], [10.; 4], false);
        }
        Content::Faded => {
            assert!(loom_fade_begin());
            block(4., 4., 60., 40., 0x208020ff);
            ring(10., 10.);
            loom_fade_end(0.4);
        }
        Content::Grouped => {
            if loom_group_begin(0., 0., 80., 60., true) {
                ring(10., 10.);
                loom_group_end(1, 0.5);
            }
        }
        Content::Masked => {
            glass::set_window_effects(false);
            assert!(loom_group_begin(0., 0., 80., 60., false));
            block(0., -10., 80., 90., 0x204080ff);
            ring(16., 30.);
            loom_group_next();
            loom_gradient(180.);
            [(0., 0), (0.25, 0xff), (1., 0xff)].map(|(at, color)| loom_gradient_stop(at, color));
            loom_quad(0., 0., 80., 60., 0., 0., 0., 0., 0, 0., 0);
            loom_group_end(0, 1.);
        }
        Content::Blurred => {
            loom_blur_begin();
            block(2., 2., 6., 6., 0x208020ff);
            ring(10., 10.);
            assert!(!PLAYED.get());
            assert!(loom_blur_end(3.));
        }
        Content::Mixed => {
            assert!(loom_fade_begin());
            block(2., 2., 6., 6., 0x208020ff);
            ring(10., 10.);
            assert!(loom_mix_end(1, false, 1.));
        }
        Content::Behind => {
            ring(10., 10.);
            loom_blend(1, false);
            block(20., 4., 30., 30., 0xff8080ff);
        }
        Content::Above => {
            loom_blend(1, false);
            block(4., 4., 90., 60., 0xff8080ff);
            ring(10., 10.);
        }
        Content::Between => {
            loom_blend(1, false);
            block(4., 4., 90., 60., 0xff8080ff);
            ring(10., 10.);
            loom_blend(1, false);
            block(20., 4., 30., 30., 0x80ff80ff);
        }
        Content::Covered => {
            ring(10., 10.);
            loom_path_stroke(0xffffffff, 1., 1, 1);
            block(20., 12., 30., 30., 0xffffff90);
        }
        Content::Apart => {
            loom_fade_begin();
            block(4., 4., 30., 40., 0x208020ff);
            block(24., 4., 30., 40., 0x802020ff);
            loom_fade_end(0.4);
            ring(10., 10.);
            loom_fade_begin();
            block(30., 14., 30., 40., 0x208020ff);
            block(24., 24., 30., 40., 0x802020ff);
            loom_fade_end(0.7);
        }
        Content::Cast => {
            ring(10., 10.);
            loom_shadow(30., 20., 50., 40., 6., 6., 6., 6., 0., 2., 12., 0., false, 0x000000a0);
            loom_quad(30., 20., 50., 40., 6., 6., 6., 6., 0xffffffff, 0., 0);
            ring(40., 30.);
        }
        Content::Veiled => {
            ring(76., 60.);
            loom_fade_begin();
            block(90., 58., 20., 12., 0x208020ff);
            block(96., 62., 20., 12., 0x802020ff);
            loom_fade_end(0.6);
        }
        Content::Paced => {
            ring(10., 10.);
            loom_host_pace(0.1);
        }
        Content::Steady => loom_host_pace(1. / 60.),
        Content::Other => wheel(10., 10., time, EVERY, &[0x00ff00ff, 0x0000ffff, 0xff0000ff]),
        Content::Offbeat => {
            loom_path_begin();
            loom_path_move(10., 10.);
            loom_path_line(30., 30.);
            PLAYED.set(path_cycle_at(&COLORS, time, EVERY));
            let turn = (time / EVERY).floor().rem_euclid(COLORS.len() as f64) as usize;
            loom_path_stroke(COLORS[turn] & 0xffffff00 | 0x40, 3.3, 1, 1);
        }
        Content::Gone => {}
        Content::Parts => PARTS.with_borrow(|parts| parts.iter().for_each(|part| show(part, time))),
    }
    if !PLAYED.get() {
        let every = if content == Content::Two { 0.01 } else { EVERY };
        loom_host_wake((time / every).floor() * every + every - time);
    }
    block(70., 4., 20., 20., 0xffffff30);
}

extern "C" fn tick() -> f64 {
    TEST_TIME.get().unwrap_or_default()
}

extern "C" fn mouse(_: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {}
extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool, _: u32) {}
extern "C" fn key(_: u32, _: u32, _: u32) {}

struct Stand {
    cx: TestAppContext,
    window: AnyWindowHandle,
}

impl Stand {
    fn new(content: Content, scale: f32) -> Self {
        CONTENT.set(content);
        Self::of(draw, scale)
    }

    fn of(draw: extern "C" fn(f32, f32, f32, f64), scale: f32) -> Self {
        Self::using(draw, scale, gpui_platform::current_headless_renderer)
    }

    fn using(draw: extern "C" fn(f32, f32, f32, f64), scale: f32, renderer: fn() -> gpui::Result<Option<Box<dyn gpui::PlatformHeadlessRenderer>>>) -> Self {
        forget();
        surface::recycle();
        TEXTS.take().into_values().for_each(|id| text::loom_text_free(id));
        TEST_TIME.set(Some(10.));
        install_hooks(draw, mouse, scroll, key);
        let system = gpui_platform::current_text_system();
        text::install_platform(system.clone());
        let cx = TestAppContext::builder().with_text_system(system).with_renderer_factory(renderer).build();
        let window: AnyWindowHandle = cx.open_headless_window(size(px(120.), px(90.)), screen).unwrap().into();
        cx.platform().window(window).unwrap().simulate_scale_factor_change(scale);
        let mut stand = Self { cx, window };
        stand.repaint();
        stand
    }

    fn pixels(&mut self) -> Vec<u8> {
        self.cx.update_window(self.window, |_, window, _| window.render_to_image().unwrap().into_bytes()).unwrap()
    }

    fn repaint(&mut self) {
        self.cx.update_window(self.window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
    }

    fn tick(&mut self, options: RequestFrameOptions) {
        self.cx.platform().window(self.window).unwrap().simulate_frame_request(options);
        self.cx.run_until_parked();
        if let Some(Shown { scene, steps: Some(steps), scale, .. }) = SHOWN.with_borrow(Option::clone) {
            assert!(steps.shows_like_a_whole_frame(&scene, scale), "the pieces hold other drawings than a whole frame");
        }
    }

    fn pass(&mut self, time: f64) {
        let before = TEST_TIME.replace(Some(time)).unwrap();
        self.cx.advance_clock(Duration::from_secs_f64(time - before + 0.002));
        self.cx.run_until_parked();
        self.tick(RequestFrameOptions::default());
    }

    fn painted(&self) -> (u32, u32) {
        (STAGED.get(), surface::snapshot().frames)
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        SHOWS_DAMAGE.set(false);
        TEST_TIME.set(None);
        forget();
        surface::recycle();
    }
}

fn fresh(content: Content, scale: f32, time: f64) -> Vec<u8> {
    let mut stand = Stand::new(content, scale);
    for time in [time + EVERY, time] {
        TEST_TIME.set(Some(time));
        stand.repaint();
    }
    stand.pixels()
}

fn each_mark(mut check: impl FnMut(f32)) {
    for (wait, scale) in [(None, 1.), (None, 2.), (Some(EVERY), 1.), (Some(1. / 60.), 1.5)] {
        WAIT.set(wait);
        check(scale);
    }
    WAIT.set(None);
}

const PLAYING: [Content; 13] = [Content::Bare, Content::Masked, Content::Above, Content::Between, Content::Two, Content::Cut, Content::Round, Content::Covered, Content::Apart, Content::Cast, Content::Veiled, Content::Other, Content::Behind];
const STAGING_AGAIN: [Content; 7] = [Content::RoundCut, Content::Pill, Content::Faded, Content::Grouped, Content::Blurred, Content::Mixed, Content::Offbeat];

fn moment(step: u32) -> f64 {
    10.001 + f64::from(step) * EVERY
}

#[test]
fn a_step_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    each_mark(|scale| {
        for content in PLAYING.into_iter().chain(STAGING_AGAIN) {
            let whole: Vec<_> = (1..=7).map(|step| fresh(content, scale, moment(step))).collect();
            assert!(whole.windows(2).all(|pair| pair[0] != pair[1]), "{content:?} turns");
            let mut stand = Stand::new(content, scale);
            let before = stand.painted();
            for (step, whole) in (1..).zip(&whole) {
                stand.pass(moment(step));
                assert!(stand.pixels() == *whole, "{content:?} at {scale}, step {step}");
            }
            let after = stand.painted();
            let staged = if STAGING_AGAIN.contains(&content) || matches!(content, Content::Behind | Content::Between) && !glass::loom_glass_supported() { 7..=16 } else { 0..=0 };
            assert!(staged.contains(&(after.0 - before.0)), "{content:?} staged {} times", after.0 - before.0);
            assert!((7..=8).contains(&(after.1 - before.1)), "{content:?} painted {} times", after.1 - before.1);
        }
    });
}

#[test]
fn a_late_step_shows_the_turn_of_its_time() {
    let _guard = exclusive();
    each_mark(|scale| {
        let late = [1, 2, 9, 10, 33, 2000, 2001];
        let whole = late.map(|step| fresh(Content::Two, scale, moment(step)));
        let mut stand = Stand::new(Content::Two, scale);
        let staged = stand.painted().0;
        for (step, whole) in late.into_iter().zip(whole) {
            stand.pass(moment(step));
            assert!(stand.pixels() == whole, "step {step}");
        }
        assert_eq!(stand.painted().0, staged);
    });
}

#[test]
fn a_frame_between_two_steps_shows_the_turn_of_its_time() {
    let _guard = exclusive();
    each_mark(|scale| {
        let whole = fresh(Content::Two, scale, moment(1));
        let mut stand = Stand::new(Content::Two, scale);
        stand.tick(RequestFrameOptions::default());
        TEST_TIME.set(Some(moment(1)));
        let staged = stand.painted().0;
        loom_host_redraw();
        stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
        stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        assert!(stand.painted().0 > staged);
        assert!(stand.pixels() == whole);
    });
}

#[test]
fn a_step_is_shown_with_the_first_frame_of_its_turn() {
    let _guard = exclusive();
    let turn = |time: f64| (time / EVERY).floor();
    let mut stand = Stand::new(Content::Bare, 1.);
    TICK.set(Some(tick));
    let mut before = (turn(10.), stand.painted());
    for frame in 1..=240 {
        let time = 10. + f64::from(frame) / 120.;
        TEST_TIME.set(Some(time));
        stand.cx.update_window(stand.window, |_, window, cx| {
            STAGING.set(false);
            advance(window, cx);
            if NEXT.with_borrow(Option::is_some) {
                window.draw(cx).clear(cx);
            }
        }).unwrap();
        let after = (turn(time), stand.painted());
        let steps = after.1.1 - before.1.1;
        assert_eq!((after.1.0 - before.1.0, steps), (0, u32::from(after.0 != before.0)), "at {time}");
        before = after;
    }
}

#[test]
fn a_window_where_nothing_turns_draws_nothing() {
    let _guard = exclusive();
    let mut stand = Stand::new(Content::Gone, 1.);
    stand.pass(moment(1));
    let still = stand.painted();
    (2..=60).for_each(|step| stand.pass(moment(step)));
    assert_eq!(stand.painted(), still);
}

#[test]
fn a_changed_or_removed_wheel_leaves_nothing_behind() {
    let _guard = exclusive();
    each_mark(|scale| {
        for next in [Content::Other, Content::Gone, Content::Two, Content::Faded] {
            let whole = fresh(next, scale, moment(4));
            let mut stand = Stand::new(Content::Bare, scale);
            (1..=3).for_each(|step| stand.pass(moment(step)));
            CONTENT.set(next);
            loom_host_redraw();
            stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
            stand.pass(moment(4));
            assert!(stand.pixels() == whole, "{next:?}");
            let painted = stand.painted();
            stand.pass(moment(30));
            assert_eq!(stand.painted() == painted, next == Content::Gone);
        }
    });
}

#[test]
fn a_hidden_window_takes_no_steps() {
    let _guard = exclusive();
    each_mark(|scale| {
        let whole = fresh(Content::Two, scale, moment(26));
        let mut stand = Stand::new(Content::Two, scale);
        (1..=2).for_each(|step| stand.pass(moment(step)));
        let platform = stand.cx.platform().window(stand.window).unwrap();
        platform.simulate_visibility_change(gpui::WindowVisibility::Hidden);
        stand.pass(moment(3));
        let hidden = stand.painted();
        (4..=25).for_each(|step| stand.pass(moment(step)));
        assert_eq!(stand.painted(), hidden, "a hidden window draws no steps");
        platform.simulate_visibility_change(gpui::WindowVisibility::Visible);
        stand.pass(moment(26));
        assert!(stand.pixels() == whole, "after it was hidden");
    });
}

#[test]
fn the_first_frame_is_drawn_while_the_window_still_counts_as_hidden() {
    let _guard = exclusive();
    let mut stand = Stand::new(Content::Two, 1.);
    let whole = stand.pixels();
    stand.cx.platform().window(stand.window).unwrap().simulate_visibility_change(gpui::WindowVisibility::Hidden);
    SHOWN.set(None);
    let staged = STAGED.get();
    stand.repaint();
    assert!(stand.pixels() == whole, "an empty frame is shown first");
    stand.repaint();
    assert_eq!(STAGED.get(), staged + 1, "a hidden window is drawn once");
}

#[test]
fn a_new_device_and_a_new_size_paint_everything_again() {
    let _guard = exclusive();
    each_mark(|scale| {
        let whole = fresh(Content::Two, scale, moment(28));
        let mut stand = Stand::new(Content::Two, scale);
        (1..=27).for_each(|step| stand.pass(moment(step)));
        let staged = stand.painted().0;
        TEST_TIME.set(Some(moment(28)));
        stand.cx.advance_clock(Duration::from_secs_f64(EVERY));
        stand.cx.run_until_parked();
        stand.tick(RequestFrameOptions { force_render: true, ..Default::default() });
        assert_eq!(stand.painted().0, staged);
        assert!(stand.pixels() == whole, "with a new graphics device");
        stand.cx.platform().window(stand.window).unwrap().simulate_resize(size(px(140.), px(90.)));
        stand.pass(moment(29));
        assert_eq!(stand.painted().0, staged + 1, "a new size is a new frame");
    });
}

#[test]
fn a_step_is_not_staged_again_while_a_screen_reader_listens() {
    let _guard = exclusive();
    each_mark(|scale| {
        let whole: Vec<_> = (1..=4).map(|step| fresh(Content::Bare, scale, moment(step))).collect();
        let mut stand = Stand::new(Content::Bare, scale);
        gpui::VisualTestContext::from_window(stand.window, &stand.cx).simulate_accessibility_activation();
        stand.repaint();
        let staged = stand.painted().0;
        for (step, whole) in (1..).zip(&whole) {
            stand.pass(moment(step));
            assert!(stand.pixels() == *whole, "step {step} at {scale}");
        }
        assert_eq!(stand.painted().0, staged);
    });
}

#[test]
fn the_screen_is_described_once_when_a_screen_reader_starts_to_listen() {
    let _guard = exclusive();
    each_mark(|scale| {
        let mut stand = Stand::new(Content::Bare, scale);
        (1..=2).for_each(|step| stand.pass(moment(step)));
        let staged = stand.painted().0;
        gpui::VisualTestContext::from_window(stand.window, &stand.cx).simulate_accessibility_activation();
        stand.pass(moment(3));
        stand.pass(moment(4));
        assert_eq!(stand.painted().0, staged + 1, "the turning screen is staged for the reader");
        (5..=8).for_each(|step| stand.pass(moment(step)));
        assert_eq!(stand.painted().0, staged + 1, "and turns on without staging");
    });
}

#[test]
fn a_part_is_drawn_again_as_often_as_it_asks() {
    let _guard = exclusive();
    for (wait, steps) in [(0., 240), (1. / 60., 120), (EVERY, 48)] {
        WAIT.set(Some(wait));
        let mut stand = Stand::new(Content::Bare, 1.);
        let before = stand.painted();
        for frame in 1..=240 {
            TEST_TIME.set(Some(10. + f64::from(frame) / 120.));
            stand.cx.advance_clock(Duration::from_secs_f64(1. / 120.));
            stand.cx.run_until_parked();
            stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        }
        let after = stand.painted();
        assert_eq!((after.0 - before.0, after.1 - before.1), (0, steps), "every {wait} s");
    }
    WAIT.set(None);
}

#[test]
fn a_redraw_and_an_animation_share_one_platform_request() {
    let _guard = exclusive();
    let mut stand = Stand::new(Content::Steady, 1.);
    let before = stand.painted().0;
    TEST_TIME.set(Some(moment(1)));
    let callbacks = stand.cx.update_window(stand.window, |_, window, cx| {
        loom_host_redraw();
        settle(window, cx);
        window.run_next_frame_callbacks(cx)
    }).unwrap();
    assert_eq!(stand.painted().0, before + 1);
    assert_eq!(callbacks, 1);
}

#[test]
fn a_turn_due_during_the_previous_frame_needs_no_timer() {
    let _guard = exclusive();
    let expected = fresh(Content::Bare, 1., moment(1));
    let mut stand = Stand::new(Content::Bare, 1.);
    let before = stand.painted();
    TEST_TIME.set(Some(moment(1)));
    stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
    stand.tick(RequestFrameOptions::default());
    assert_eq!(stand.painted(), (before.0, before.1 + 1));
    assert!(stand.pixels() == expected);
}

#[test]
fn only_the_first_of_many_frames_starts_a_task() {
    let _guard = exclusive();
    let mut stand = Stand::new(Content::Steady, 1.);
    let frames = [20, 40, 60, 80].map(|time| {
        let staged = stand.painted().0;
        TEST_TIME.set(Some(10. + f64::from(time) / 1000.));
        stand.cx.platform().window(stand.window).unwrap().simulate_frame_request(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        let has_task = stand.cx.tick();
        stand.cx.run_until_parked();
        (stand.painted().0 - staged, has_task)
    });
    assert_eq!(frames, [(1, true), (1, false), (1, false), (1, false)]);
}

#[test]
fn a_part_that_ends_leaves_a_window_at_rest() {
    let _guard = exclusive();
    for wait in [EVERY, 1. / 60.] {
        (WAIT.set(Some(wait)), ENDS.set(moment(3)));
        let whole = fresh(Content::Bare, 1., moment(3));
        let mut stand = Stand::new(Content::Bare, 1.);
        let staged = stand.painted().0;
        (1..=2).for_each(|step| stand.pass(moment(step)));
        assert_eq!(stand.painted().0, staged, "every {wait} s");
        stand.pass(moment(3));
        let ended = stand.painted();
        assert_eq!(ended.0, staged + 1, "every {wait} s");
        (4..=60).for_each(|step| stand.pass(moment(step)));
        assert!(stand.pixels() == whole, "every {wait} s");
        assert_eq!(stand.painted(), ended, "every {wait} s");
    }
    (WAIT.set(None), ENDS.set(f64::INFINITY));
}

fn drawn_before_the_awaited_frame(content: Content) -> (u32, u32, bool) {
    let mut stand = Stand::new(content, 1.);
    let immediate = || RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() };
    loom_host_redraw();
    stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
    stand.repaint();
    stand.tick(immediate());
    let before = stand.painted();
    for step in 1..=100 {
        TEST_TIME.set(Some(10. + f64::from(step) / 50.));
        stand.cx.advance_clock(Duration::from_secs_f64(0.02));
        stand.cx.run_until_parked();
        if stand.cx.platform().window(stand.window).unwrap().frame_scheduled() {
            stand.tick(immediate());
        }
    }
    let after = stand.painted();
    let armed = TURN_AT.get().is_some() || TURN_TASK.with_borrow(Option::is_some);
    (after.0 - before.0, after.1 - before.1, armed)
}

#[test]
fn a_part_staged_by_a_draw_before_the_awaited_frame_still_gets_its_turns() {
    let _guard = exclusive();
    WAIT.set(Some(0.45));
    let turned = drawn_before_the_awaited_frame(Content::Bare);
    WAIT.set(None);
    assert_eq!(turned, (0, 4, true));
}

#[test]
fn a_still_page_drawn_before_the_awaited_frame_arms_nothing() {
    let _guard = exclusive();
    PARTS.set(vec![Part::Block([10., 10., 30., 20.], 0., 0xff3b30ff)]);
    assert_eq!(drawn_before_the_awaited_frame(Content::Parts), (0, 0, false));
}

#[test]
fn a_part_leaves_the_pace_of_the_frames_beside_it() {
    let _guard = exclusive();
    for wait in [EVERY, 1. / 60.] {
        WAIT.set(Some(wait));
        let mut stand = Stand::new(Content::Paced, 1.);
        let before = stand.painted();
        (1..=60).for_each(|step| stand.pass(moment(step)));
        let after = stand.painted();
        assert_eq!((after.0 - before.0, after.1 - before.1), (20, 60), "every {wait} s");
    }
    WAIT.set(None);
}

#[test]
fn an_equal_frame_hands_its_parts_on() {
    let _guard = exclusive();
    for wait in [EVERY, 1. / 60.] {
        WAIT.set(Some(wait));
        let whole = fresh(Content::Two, 1., moment(1));
        let mut stand = Stand::new(Content::Two, 1.);
        let before = stand.painted();
        loom_host_redraw();
        stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
        stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        assert_eq!((stand.painted().0, stand.painted().1), (before.0 + 1, before.1), "every {wait} s");
        stand.pass(moment(1));
        assert_eq!(stand.painted().0, before.0 + 1, "every {wait} s");
        assert!(stand.pixels() == whole, "every {wait} s");
    }
    WAIT.set(None);
}

impl Stand {
    fn change(&mut self, parts: &[Part]) -> usize {
        PARTS.set(parts.to_vec());
        loom_host_redraw();
        self.cx.update_window(self.window, |_, window, cx| settle(window, cx)).unwrap();
        let before = painted_items();
        self.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        painted_items() - before
    }
}

fn whole(parts: &[Part], scale: f32) -> Vec<u8> {
    PARTS.set(parts.to_vec());
    Stand::new(Content::Parts, scale).pixels()
}

#[test]
fn a_blinking_block_paints_only_itself() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let caret = |shown: bool| if shown { [&still[..40], &[Part::Block([30., 30., 2., 14.], 0., 0xff0000ff)], &still[40..]].concat() } else { still.clone() };
    let shots = [false, true].map(|shown| whole(&caret(shown), 2.));
    PARTS.set(still.clone());
    let mut stand = Stand::new(Content::Parts, 2.);
    let counts: Vec<usize> = (0..8).map(|blink| {
        let count = stand.change(&caret(blink % 2 == 0));
        assert!(stand.pixels() == shots[usize::from(blink % 2 == 0)], "blink {blink}");
        count
    }).collect();
    assert!(counts[0] > 60 && counts[1..].iter().all(|count| *count <= 2), "{counts:?}");
}

#[test]
fn a_box_without_a_visible_color_paints_nothing() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let with = |color: u32| [&still[..30], &[Part::Block([20., 20., 60., 30.], 4., color)], &still[30..]].concat();
    let shots = [0xffffff00, 0xffffff08, 0xffffff80].map(|color| (with(color), whole(&with(color), 1.)));
    let bare = whole(&still, 1.);
    PARTS.set(still.clone());
    let mut stand = Stand::new(Content::Parts, 1.);
    let frames = stand.painted().1;
    for _ in 0..3 {
        assert_eq!((stand.change(&shots[0].0), stand.change(&still)), (0, 0));
    }
    assert!(stand.pixels() == bare && shots[0].1 == bare && stand.painted().1 == frames);
    for (parts, shown) in shots.iter().chain(shots.iter().rev()) {
        stand.change(parts);
        assert!(stand.pixels() == *shown);
    }
    assert!(shots[1].1 != bare && shots[2].1 != shots[1].1);
}

#[test]
fn grown_emoji_turn_exact_a_few_in_a_frame_and_the_window_rests() {
    let _guard = exclusive();
    for (scale, blinks) in [(1., false), (1., true), (2., false), (2., true)] {
        let parts = |size, step: u32| [Part::Emoji(size), Part::Block([60., 4., 9., 9.], 0., if blinks { step << 24 | 0xff } else { 0xff })];
        PARTS.set(parts(0.7, 0).to_vec());
        let mut stand = Stand::new(Content::Parts, scale);
        for (step, size) in (1..).zip([0.8, 0.9, 1.]) {
            stand.change(&parts(size, step));
        }
        let waits = || SHOWN.with_borrow(|shown| shown.as_ref().unwrap().paint != super::PaintState::Current);
        assert!(waits(), "at {scale}");
        let steps: Vec<_> = (4..9).map(|step| {
            let before = stand.painted();
            if blinks {
                PARTS.set(parts(1., step).to_vec());
                loom_host_redraw();
            }
            stand.pass(moment(step));
            assert_eq!(stand.painted().0 - before.0, u32::from(blinks), "at {scale}, step {step}");
            (stand.painted().1 - before.1, waits())
        }).collect();
        let later = (u32::from(blinks), false);
        assert_eq!(steps, [(1, true), (1, true), (1, false), later, later], "at {scale}");
        assert!(stand.pixels() == whole(&parts(1., 8), scale), "at {scale}");
    }
}

#[test]
fn grown_emoji_turn_exact_with_the_same_pixels_as_restaging_every_frame() {
    let _guard = exclusive();
    for scale in [1., 2.] {
        for background in [0xffffffff, 0x1c2733ff] {
            let play = |restage| {
                let parts = |size| [Part::Block([0., 0., 120., 90.], 0., background), Part::Emoji(size)];
                PARTS.set(parts(0.7).to_vec());
                let mut stand = Stand::new(Content::Parts, scale);
                for size in [0.8, 0.9, 1.] { stand.change(&parts(size)); }
                let before = stand.painted();
                let frames = [4, 5, 6].map(|step| {
                    if restage { stand.change(&parts(1.)); } else { stand.pass(moment(step)); }
                    stand.pixels()
                });
                assert_eq!(stand.painted(), (before.0 + if restage { 3 } else { 0 }, before.1 + 3));
                frames
            };
            assert!(play(false) == play(true), "at {scale}, background {background:x}");
        }
    }
}

#[test]
fn a_changed_part_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let mut seed = 0x9e37_79b9_u32;
    let mut next = move |most: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % most
    };
    let mut part = move || {
        let mut at = |most: u32| next(most) as f32;
        let area = [at(100), at(70), 4. + at(50), 4. + at(40)];
        let color = next(0xffffff) << 8 | [0xff, 0xff, 0x80, 0x30][next(4) as usize];
        (match next(12) {
            0 => Part::Faded,
            1 => Part::Cut(area),
            2 => Part::Mixed(area, color),
            3 | 4 => Part::Line(area, color),
            _ => Part::Block(area, [0., 0., 6.][next(3) as usize], color),
        }, next(1 << 16) as usize)
    };
    let mut kept = 0;
    for scale in [1., 1.5, 2.] {
        let mut parts: Vec<Part> = (0..40).map(|_| part().0).collect();
        PARTS.set(parts.clone());
        let mut stand = Stand::new(Content::Parts, scale);
        let mut shown = Vec::new();
        for step in 0..160 {
            let (new, at) = part();
            let place = if step % 16 == 0 { at % parts.len() } else { 17 + at % 3 };
            match at % 5 {
                0 => parts.insert(place, new),
                1 if parts.len() > 30 => _ = parts.remove(place),
                _ => parts[place] = new,
            }
            let count = stand.change(&parts);
            kept += usize::from(count < parts.len() / 2);
            shown.push((parts.clone(), stand.pixels()));
        }
        drop(stand);
        for (step, (parts, pixels)) in shown.into_iter().enumerate() {
            assert!(pixels == whole(&parts, scale), "step {step} at {scale}");
        }
    }
    assert!(kept > 60, "{kept}");
}

fn whole_at(parts: &[Part], scale: f32, time: f64) -> Vec<u8> {
    PARTS.set(parts.to_vec());
    fresh(Content::Parts, scale, time)
}

#[test]
fn a_blinking_block_inside_a_rounded_or_faded_group_paints_only_itself() {
    let _guard = exclusive();
    let background: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let cases: [(&str, Vec<Part>, Vec<Part>); 3] = [
        (
            "round",
            vec![
                Part::RoundOpen,
                Part::Line([8., 8., 64., 44.], 0x40c0ffff),
                Part::Block([14., 14., 52., 32.], 0., 0x203040ff),
            ],
            vec![Part::Block([50., 22., 10., 10.], 2., 0xffffff60), Part::RoundClose([8., 8., 72., 48.], 12.)],
        ),
        (
            "faded",
            vec![
                Part::FadeOpen,
                Part::Block([10., 10., 50., 36.], 4., 0x208020ff),
                Part::Block([26., 16., 44., 30.], 4., 0x802020ff),
            ],
            vec![Part::FadeClose(0.65)],
        ),
        (
            "grouped",
            vec![
                Part::GroupOpen([8., 8., 72., 48.]),
                Part::Block([12., 12., 56., 36.], 4., 0x224466ff),
            ],
            vec![Part::GroupClose(0.75)],
        ),
    ];
    for scale in [1., 2.] {
        for (name, open, close) in &cases {
            let scene = |shown: bool| {
                let mut parts = background.clone();
                parts.extend_from_slice(open);
                if shown {
                    parts.push(Part::Block([30., 24., 2., 14.], 0., 0xff0000ff));
                }
                parts.extend_from_slice(close);
                parts
            };
            let shots = [false, true].map(|shown| whole(&scene(shown), scale));
            assert_ne!(shots[0], shots[1], "{name} at {scale} visibly blinks");
            PARTS.set(scene(false));
            let mut stand = Stand::new(Content::Parts, scale);
            let mut counts = Vec::new();
            for blink in 0..8 {
                let shown = blink % 2 == 0;
                counts.push(stand.change(&scene(shown)));
                assert!(stand.pixels() == shots[usize::from(shown)], "{name} at {scale}, blink {blink}");
            }
            assert!(counts[1..].iter().all(|&count| count <= 2), "{name} at {scale}: {counts:?}");
            stand.tick(RequestFrameOptions { force_render: true, ..Default::default() });
            assert!(stand.pixels() == shots[0], "{name} at {scale}, force_render");
            stand.change(&scene(true));
            assert!(stand.pixels() == shots[1], "{name} at {scale}, after force_render");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Panel {
    Plain,
    Frosted,
}

fn menu(panel: Panel, [x, y, w, h]: [f32; 4], open: f32, hovered: Option<usize>) -> Vec<Part> {
    if open <= 0. {
        return Vec::new();
    }
    let area = [x, y - 6. * (1. - open), w, h * (0.6 + 0.4 * open)];
    let mut parts = match panel {
        Panel::Plain => Vec::new(),
        Panel::Frosted => vec![Part::Shadow(area, (160. * open) as u32), Part::Frost(area, 5., open)],
    };
    if open < 1. {
        parts.push(Part::FadeOpen);
    }
    match panel {
        Panel::Plain => parts.extend([Part::Shadow(area, 0x000000a0), Part::Block(area, 5., 0x243040ff)]),
        Panel::Frosted => parts.push(Part::Block(area, 5., 0x24304060)),
    }
    for row in 0..(h / 13.) as usize {
        let top = area[1] + 2. + 13. * open * row as f32;
        if hovered == Some(row) {
            parts.push(Part::Block([x + 2., top, w - 4., 12.], 3., 0xffffff30));
        }
        parts.push(Part::Text(row % 5, [x + 4., top + 9., 1.], 1., 0));
    }
    if open < 1. {
        parts.push(Part::FadeClose(open));
    }
    parts
}

fn page_with_menus(panel: Panel, open: f32, hovered: Option<usize>, submenu: f32, clock: usize) -> Vec<Part> {
    let mut parts: Vec<Part> = (0..90).map(|at| Part::Block([(at % 10) as f32 * 12., (at / 10) as f32 * 10., 10., 8.], 2., 0x3390ec40 + 0x07050300 * (at as u32 % 9))).collect();
    parts.extend((0..5).map(|row| Part::Text(row, [4., 14. + 16. * row as f32, 1.], 1., 0)));
    parts.extend([Part::Rounded([40., 34., 48., 36.]), Part::Glass(56), Part::Mixed([60., 50., 30., 24.], 0xff8080c0), Part::Frost([0., 0., 120., 14.], 0., 1.)]);
    parts.extend(menu(panel, [28., 12., 52., 62.], open, hovered));
    parts.extend(menu(panel, [74., 36., 40., 42.], submenu, None));
    parts.extend([Part::Frost([16., 66., 72., 18.], 6., 1.), Part::Text(3 + 2 * (clock % 2), [20., 79., 1.], 1., 0)]);
    parts.extend((0..20).map(|at| Part::Block([at as f32 * 6., 86., 4., 3.], 0., 0xffffff80)));
    parts
}

fn menu_steps(panel: Panel) -> Vec<(&'static str, Vec<Part>)> {
    let page = |open, hovered, submenu, clock| page_with_menus(panel, open, hovered, submenu, clock);
    let mut steps = vec![("the clock changes without a menu", page(0., None, 0., 1))];
    steps.extend([0.2, 0.5, 0.8, 1.].map(|open| ("the menu opens", page(open, None, 0., 1))));
    steps.push(("the pointer moves", page(1., Some(2), 0., 1)));
    steps.extend([0.25, 0.5, 0.75, 1.].map(|submenu| ("the submenu opens", page(1., Some(2), submenu, 1))));
    steps.push(("the clock changes under both menus", page(1., Some(2), 1., 0)));
    steps.extend([0.7, 0.4, 0.1, 0.].map(|submenu| ("the submenu closes", page(1., Some(2), submenu, 0))));
    steps.push(("the clock changes while the menu fades", page(0.9, None, 0., 1)));
    steps.extend([0.5, 0.1, 0.].map(|open| ("the menu closes", page(open, None, 0., 1))));
    steps.push(("the clock changes after the menu", page(0., None, 0., 0)));
    steps
}

fn settled(parts: &[Part], scale: f32, photo: &Photo) -> Stand {
    PARTS.set(parts.to_vec());
    let mut stand = Stand::new(Content::Parts, scale);
    PICTURE.set(photo.open());
    stand.repaint();
    while media::wait() {
        stand.repaint();
    }
    stand.repaint();
    assert!(DRAWN.get(), "the picture is decoded");
    stand
}

fn check_menus(panel: Panel, scales: &[f32]) {
    let _guard = exclusive();
    let photo = Photo::new("menu", 192, 144);
    let (start, steps) = (page_with_menus(panel, 0., None, 0., 0), menu_steps(panel));
    let mut wrong = Vec::new();
    for &scale in scales {
        let whole: Vec<_> = steps.iter().map(|(_, parts)| settled(parts, scale, &photo).pixels()).collect();
        for (pair, (name, _)) in whole.windows(2).zip(&steps[1..]) {
            assert!(pair[0] != pair[1], "{name} at {scale}: nothing to see");
        }
        let mut stand = settled(&start, scale, &photo);
        for (step, ((name, parts), whole)) in steps.iter().zip(&whole).enumerate() {
            let count = stand.change(parts);
            println!("{panel:?} at {scale}, {name}: {count} of {} parts", parts.len());
            assert!(step == 0 || count <= 40, "{name} at {scale}: {count} parts are painted");
            if let Some((area, _)) = marked(&stand.pixels(), whole, (120. * scale) as usize) {
                wrong.push(format!("{name} at {scale}: {area:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} steps differ from a whole frame:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_menu_over_text_a_picture_and_glass_shows_what_a_whole_frame_shows() {
    check_menus(Panel::Plain, &[1., 1.25]);
}

#[test]
fn a_frosted_menu_over_text_a_picture_and_glass_shows_what_a_whole_frame_shows() {
    check_menus(Panel::Frosted, &[1.5]);
}

#[test]
fn a_picture_in_strips_looks_like_a_whole_one() {
    let _guard = exclusive();
    for (scale, at, stretch) in [(1., [4., 2.], 1.), (1.5, [4., 2.], 1.), (2., [3.5, 2.5], 1.), (2., [4., 2.], 0.9)] {
        PARTS.take();
        let mut stand = Stand::new(Content::Parts, scale);
        let id = media::loom_image_create();
        let [width, height] = [100., 80.].map(|side: f32| (side * scale) as u32);
        let mut rgba: Vec<u8> = (0..width * height).flat_map(|pixel| [pixel % width, pixel / width, pixel % 7, 255].map(|channel| (channel % 128) as u8)).collect();
        let parts = [Part::Block([0., 0., 120., 90.], 0., 0x3390ecff), Part::Picture(id, [at[0], at[1], 100. * stretch, 80. * stretch])];
        assert!(media::strips::push(id, width, height, &rgba));
        stand.change(&parts);
        let mut shown = Vec::new();
        for band in 0..height as usize / 16 {
            let row = width as usize * 4;
            rgba[band * 16 * row..(band + 1) * 16 * row].iter_mut().for_each(|channel| *channel ^= 32);
            assert!(media::strips::push(id, width, height, &rgba));
            stand.change(&parts);
            shown.push((rgba.clone(), stand.pixels()));
        }
        for (band, (rgba, pixels)) in shown.into_iter().enumerate() {
            assert!(media::loom_image_push(id, width, height, Some(rgba.as_slice().into())));
            stand.change(&parts);
            assert!(stand.pixels() == pixels, "band {band} at {scale}, {at:?}, {stretch}");
        }
    }
}

#[test]
fn two_far_apart_changes_keep_the_middle_including_effects() {
    let _guard = exclusive();
    let middle: Vec<Part> = (0..64)
        .map(|at| match at {
            20 => Part::Faded,
            40 => Part::Mixed([20., 40., 30., 24.], 0xff8080ff),
            50 => Part::Cut([40., 20., 24., 18.]),
            _ => Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 11., 9., 9.], 2., 0x3390ec80),
        })
        .collect();
    let build = |timer_on: bool, caret_on: bool| {
        let timer = if timer_on { 0x34c759ff } else { 0xffcc00ff };
        let mut parts = vec![
            Part::Block([4., 4., 10., 10.], 2., 0x223344ff),
            Part::Block([18., 4., 10., 10.], 2., timer),
        ];
        parts.extend_from_slice(&middle);
        if caret_on {
            parts.push(Part::Block([96., 70., 2., 14.], 0., 0xff0000ff));
        }
        parts.push(Part::Block([102., 70., 10., 10.], 2., 0x556677ff));
        parts
    };
    for scale in [1., 2.] {
        let shots = [
            whole(&build(false, false), scale),
            whole(&build(false, true), scale),
            whole(&build(true, false), scale),
            whole(&build(true, true), scale),
        ];
        let shot = |timer_on: bool, caret_on: bool| &shots[usize::from(timer_on) * 2 + usize::from(caret_on)];
        PARTS.set(build(false, false));
        let mut stand = Stand::new(Content::Parts, scale);
        let simultaneous: Vec<usize> = (0..8)
            .map(|step| {
                let on = step % 2 == 0;
                let count = stand.change(&build(on, on));
                assert!(stand.pixels() == *shot(on, on), "simultaneous scale {scale}, step {step}");
                count
            })
            .collect();
        assert!(simultaneous[1..].iter().all(|&count| count <= 3), "simultaneous scale {scale}: {simultaneous:?}");
        stand.tick(RequestFrameOptions { force_render: true, ..Default::default() });
        assert!(stand.pixels() == *shot(false, false), "scale {scale}, force_render");

        PARTS.set(build(false, false));
        let mut alt = Stand::new(Content::Parts, scale);
        let (mut timer_on, mut caret_on) = (false, false);
        let alternating: Vec<usize> = (0..10)
            .map(|step| {
                if step % 2 == 0 {
                    caret_on = !caret_on;
                } else {
                    timer_on = !timer_on;
                }
                let count = alt.change(&build(timer_on, caret_on));
                assert!(alt.pixels() == *shot(timer_on, caret_on), "alternating scale {scale}, step {step}");
                count
            })
            .collect();
        assert!(alternating[2..].iter().all(|&count| count <= 3), "alternating scale {scale}: {alternating:?}");
    }
}

#[test]
fn a_film_under_a_box_with_a_list_and_a_bar_paints_only_itself() {
    let _guard = exclusive();
    let page = |step: u32, sticker: u32| {
        let small = |count: usize| (0..count).map(|at| Part::Block([(at % 20) as f32 * 6., (at / 20) as f32 * 9., 5., 7.], 1., 0x3390ec80 + at as u32));
        let mut parts = vec![Part::Block([0., 0., 120., 90.], 0., 0xd0e0c0ff), Part::Block([36., 0., 84., 90.], 0., 0xc0d8b0ff)];
        parts.push(Part::Gradient([70., 0., 48., 32.], step as f32 * 9., 0xff5500ff, 0x0055ffff, None));
        parts.extend(small(20));
        parts.push(Part::Gradient([42., 50., 26., 26.], sticker as f32 * 9., 0x34c759ff, 0xffcc00ff, None));
        parts.extend(small(70));
        parts.extend([Part::Block([0., 0., 120., 90.], 0., 0x00000080), Part::Shadow([34., 4., 50., 82.], 0x000000a0), Part::Block([34., 4., 50., 82.], 4., 0xf0f0f0ff)]);
        parts.push(Part::ClipOpen([34., 4., 50., 82.]));
        for row in 0..12 {
            let y = 14. + row as f32 * 7.;
            parts.extend([Part::Block([34., y, 50., 7.], 0., 0xffffffff), Part::Line([37., y + 2., 3., 3.], 0x202020ff), Part::Text(row % 9, [44., y + 5., 0.4], 1., 0x202020ff)]);
        }
        parts.push(Part::ClipClose);
        parts.extend([Part::Text(2, [54., 11., 0.6], 1., 0x202020ff), Part::Line([78., 7., 3., 3.], 0x202020ff)]);
        parts
    };
    for scale in [1., 2.] {
        let shots: Vec<_> = (0..10).map(|step| whole(&page(step, step / 3), scale)).collect();
        PARTS.set(page(0, 0));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<_> = (1..10).map(|step| {
            let count = stand.change(&page(step, step / 3));
            assert!(stand.pixels() == shots[step as usize], "step {step} at {scale}");
            count
        }).collect();
        assert_eq!(counts[3..], [1, 1, 2, 1, 1, 2], "{counts:?} at {scale}");
    }
}

#[test]
fn a_blinking_block_beside_a_spinning_wheel_reuses_the_rest() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..64)
        .map(|at| match at {
            30 => Part::Faded,
            45 => Part::Mixed([30., 30., 24., 20.], 0x80ff80ff),
            _ => Part::Block([(at % 10) as f32 * 11., 28. + (at / 10) as f32 * 9., 8., 7.], 2., 0x3390ec80),
        })
        .collect();
    let build = |caret: bool| {
        let mut parts = vec![Part::Wheel(10., 8.)];
        parts.extend_from_slice(&still);
        if caret {
            parts.push(Part::Block([96., 70., 2., 14.], 0., 0xff0000ff));
        }
        parts.push(Part::Block([102., 70., 10., 10.], 2., 0x556677ff));
        parts
    };
    for scale in [1., 2.] {
        let spin_shots: Vec<Vec<u8>> = (1..=6).map(|step| whole_at(&build(step % 2 == 0), scale, moment(step))).collect();
        let blink_shots: Vec<Vec<u8>> = (1..=6).map(|step| whole_at(&build(step % 2 == 1), scale, moment(step))).collect();
        PARTS.set(build(false));
        let mut stand = Stand::new(Content::Parts, scale);
        let mut counts = Vec::new();
        for step in 1..=6 {
            let t = moment(step);
            let before = painted_items();
            stand.pass(t);
            let spin_painted = painted_items() - before;
            assert!(stand.pixels() == spin_shots[step as usize - 1], "spin {step} at {scale}");
            let blink_to = step % 2 == 1;
            let blink_painted = stand.change(&build(blink_to));
            assert!(stand.pixels() == blink_shots[step as usize - 1], "blink {step} at {scale}");
            counts.push((spin_painted, blink_painted));
        }
        assert!(counts[1..].iter().all(|&(spin, blink)| spin <= 7 && blink <= 7), "scale {scale}: {counts:?}");
    }
}

#[test]
fn a_changing_gradient_keeps_later_gradients_cached() {
    let _guard = exclusive();
    let prefix: Vec<Part> = (0..25).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 10., 9., 8.], 2., 0x3390ec80)).collect();
    let suffix: Vec<Part> = (0..40)
        .map(|at| {
            if at % 5 == 0 {
                Part::Gradient([(at % 8) as f32 * 13., 34. + (at / 8) as f32 * 11., 11., 9.], 90., 0xff5500ff, 0x0055ffff, None)
            } else {
                Part::Block([(at % 8) as f32 * 13., 34. + (at / 8) as f32 * 11., 11., 9.], 2., 0x22558880)
            }
        })
        .collect();
    let build = |mode: usize| {
        let mut parts = prefix.clone();
        match mode {
            0 => parts.push(Part::Gradient([20., 22., 20., 10.], 0., 0xff0000ff, 0x00ff00ff, None)),
            1 => parts.push(Part::Gradient([20., 22., 20., 10.], 0., 0x0000ffff, 0xffff00ff, Some(0xff00ffff))),
            _ => {}
        }
        parts.extend_from_slice(&suffix);
        parts
    };
    for scale in [1., 2.] {
        let shots = [0, 1, 2].map(|mode| whole(&build(mode), scale));
        assert_ne!(shots[0], shots[1]);
        assert_ne!(shots[1], shots[2]);
        PARTS.set(build(2));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<usize> = (0..9)
            .map(|step| {
                let mode = step % 3;
                let count = stand.change(&build(mode));
                assert!(stand.pixels() == shots[mode], "scale {scale}, step {step}");
                count
            })
            .collect();
        assert!(counts[1..].iter().all(|&count| count <= 2), "scale {scale}: {counts:?}");
        stand.tick(RequestFrameOptions { force_render: true, ..Default::default() });
        assert!(stand.pixels() == shots[2], "scale {scale}, force_render");
        stand.change(&build(0));
        assert!(stand.pixels() == shots[0], "scale {scale}, after force_render");
    }
}

#[test]
fn an_occluded_background_stays_skipped_during_partial_steps() {
    let _guard = exclusive();
    let hidden: Vec<Part> = (0..80).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 10., 9., 8.], 2., 0x3390ecff)).collect();
    let foreground: Vec<Part> = (0..12).map(|at| Part::Block([6. + (at % 6) as f32 * 16., 10. + (at / 6) as f32 * 24., 12., 12.], 2., 0x44aa88ff)).collect();
    let build = |shown: bool| {
        let mut parts = hidden.clone();
        parts.push(Part::Block([0., 0., 120., 90.], 0., 0x101820ff));
        parts.extend_from_slice(&foreground);
        if shown {
            parts.push(Part::Block([50., 50., 2., 14.], 0., 0xff0000ff));
        }
        parts
    };
    for scale in [1., 2.] {
        let shots = [false, true].map(|shown| whole(&build(shown), scale));
        assert_ne!(shots[0], shots[1]);
        PARTS.set(build(false));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<usize> = (0..6)
            .map(|blink| {
                let shown = blink % 2 == 0;
                let count = stand.change(&build(shown));
                assert!(stand.pixels() == shots[usize::from(shown)], "scale {scale}, blink {blink}");
                count
            })
            .collect();
        assert!(counts[0] < 30 && counts[1..].iter().all(|&count| count <= 2), "scale {scale}: {counts:?}");
    }
}

#[test]
fn a_pattern_under_a_card_that_comes_and_goes_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let dots: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 5., 5.], 2., 0x3390ec80)).collect();
    let (under, dot) = ([3.3, 4.6, 101.4, 71.2], Part::Mixed([50., 40., 1., 1.], 0xff0000ff));
    let page = |over: &[Part]| [&[Part::Block([0., 0., 120., 90.], 0., 0x3366ccff), Part::Pattern(under, true)], &dots[..30], over, &dots[30..]].concat();
    let [x, y, w, h] = under;
    let cards = [
        Part::Block(under, 0., 0x203040ff),
        Part::Block([x - 3., y, w + 9., h], 0., 0x203040ff),
        Part::Block([x, y, w - 2., h], 0., 0x203040ff),
        Part::Block(under, 9., 0x203040ff),
        Part::Block(under, 0., 0x203040c0),
    ];
    let mut pages = vec![page(&[])];
    pages.extend(cards.iter().map(|card| page(&[*card])));
    for scale in [1., 1.25, 1.5, 2., 2.625] {
        let shots: Vec<_> = pages.iter().map(|page| whole(page, scale)).collect();
        assert!(shots[0] != whole(&[&pages[0][..1], &dots].concat(), scale), "no pattern at {scale}");
        for (at, card) in cards[..4].iter().enumerate() {
            assert!(shots[at + 1] == whole(&page(&[dot, *card]), scale), "card {at} at {scale}");
        }
        PARTS.set(pages[1].clone());
        let mut stand = Stand::new(Content::Parts, scale);
        for at in [0, 2, 3, 1, 5, 2, 4, 1, 0] {
            stand.change(&pages[at]);
            assert!(stand.pixels() == shots[at], "page {at} at {scale}");
        }
    }
}

#[test]
fn a_blinking_cover_after_a_shadow_updates_the_shadow_mask() {
    let _guard = exclusive();
    let base: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let build = |covered: bool| {
        let mut parts = base.clone();
        parts.push(Part::Shadow([24., 24., 40., 30.], 0x000000b0));
        if covered {
            parts.push(Part::Block([24., 24., 40., 30.], 4., 0xffffffff));
        }
        parts
    };
    for scale in [1., 2.] {
        let shots = [false, true].map(|covered| whole(&build(covered), scale));
        assert_ne!(shots[0], shots[1]);
        PARTS.set(build(false));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<usize> = (0..6)
            .map(|step| {
                let covered = step % 2 == 0;
                let count = stand.change(&build(covered));
                assert!(stand.pixels() == shots[usize::from(covered)], "scale {scale}, step {step}");
                count
            })
            .collect();
        assert!(counts[1..].iter().all(|&count| count <= 2), "scale {scale}: {counts:?}");
    }
}

#[test]
fn randomized_in_group_gradient_and_dual_edits_match_whole_frames() {
    let _guard = exclusive();
    let mut seed = 0x517c_c1b7_u32;
    let mut next = move |most: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % most
    };
    let mut plain_part = move || {
        let mut at = |most: u32| next(most) as f32;
        let area = [at(96), at(66), 4. + at(24), 4. + at(20)];
        let color = next(0xffffff) << 8 | [0xff, 0xff, 0x80][next(3) as usize];
        let other = next(0xffffff) << 8 | 0xff;
        match next(6) {
            0 => Part::Gradient(area, [0., 90., 180.][next(3) as usize], color, other, (next(2) == 0).then_some(0x4080c0ff)),
            1 => Part::Shadow(area, 0x00000090),
            2 => Part::Line(area, color),
            _ => Part::Block(area, [0., 2., 6.][next(3) as usize], color),
        }
    };
    for scale in [1., 1.5, 2.] {
        let mut parts = vec![Part::RoundOpen, Part::Line([6., 6., 80., 56.], 0x4090ffff)];
        for _ in 0..24 {
            parts.push(plain_part());
        }
        parts.push(Part::Faded);
        for _ in 0..24 {
            parts.push(plain_part());
        }
        parts.push(Part::RoundClose([6., 6., 108., 78.], 10.));
        PARTS.set(parts.clone());
        let mut stand = Stand::new(Content::Parts, scale);
        let mut kept = 0usize;
        let mut history = Vec::new();
        for step in 0..100 {
            let early = 2 + (step % 4);
            let late = parts.len() - 4 - (step % 3);
            parts[early] = plain_part();
            if step % 3 == 0 {
                parts.insert(late, plain_part());
            } else if step % 3 == 1 && parts.len() > 54 {
                parts.remove(late);
            } else {
                parts[late] = plain_part();
            }
            let count = stand.change(&parts);
            if count < parts.len() / 2 {
                kept += 1;
            }
            if step % 15 == 0 {
                stand.tick(RequestFrameOptions { force_render: true, ..Default::default() });
            }
            history.push((parts.clone(), stand.pixels()));
        }
        drop(stand);
        for (step, (parts, pixels)) in history.into_iter().enumerate() {
            assert!(pixels == whole(&parts, scale), "scale {scale}, step {step}");
        }
        assert!(kept > 50, "scale {scale}: kept only {kept}");
    }
}

const GREEN: [u8; 3] = [0x00, 0xc8, 0x53];
const RED: [u8; 3] = [0xff, 0x17, 0x44];

fn marked(pixels: &[u8], plain: &[u8], width: usize) -> Option<([usize; 4], [u8; 3])> {
    let changed = pixels.as_chunks::<4>().0.iter().zip(plain.as_chunks::<4>().0).enumerate().filter(|(_, (pixel, plain))| pixel != plain);
    let area = changed.map(|(at, _)| [at % width, at / width, at % width + 1, at / width + 1]).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])?;
    let [b, g, r, _] = pixels.as_chunks::<4>().0[area[1] * width + area[0]];
    Some((area, [r, g, b]))
}

#[test]
fn a_blinking_block_is_marked_alone_and_a_whole_frame_around_the_window() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let caret = [&still[..40], &[Part::Block([30., 30., 2., 14.], 0., 0xff0000ff)], &still[40..]].concat();
    let other: Vec<Part> = still.iter().rev().copied().collect();
    let plain = [&still, &caret, &other].map(|parts| whole(parts, 2.));
    PARTS.set(still.clone());
    SHOWS_DAMAGE.set(true);
    let mut stand = Stand::new(Content::Parts, 2.);
    let (window, part) = (Some(([0, 0, 240, 180], RED)), Some(([56, 56, 68, 92], GREEN)));
    assert_eq!(marked(&stand.pixels(), &plain[0], 240), window, "the first frame");
    let grid = Some(([0, 0, 220, 142], GREEN));
    let frames = [
        (&caret, &plain[1], grid, "first blink keeps the background"),
        (&still, &plain[0], part, "gone"),
        (&caret, &plain[1], part, "shown"),
        (&other, &plain[2], grid, "every square changed"),
    ];
    for (parts, plain, mark, name) in frames {
        stand.change(parts);
        assert_eq!(marked(&stand.pixels(), plain, 240), mark, "{name}");
    }
    stand.repaint();
    assert_eq!(
        marked(&stand.pixels(), &plain[2], 240),
        window,
        "full refresh"
    );
}

#[test]
fn the_page_below_a_row_and_a_menu_is_not_painted_with_them() {
    let _guard = exclusive();
    let page = |hovered: bool, menu: f32| {
        let mut parts = vec![Part::Block([0., 0., 120., 90.], 0., 0x182533ff), Part::Mixed([0., 0., 120., 90.], 0x80a0ffff)];
        parts.extend(grid(64));
        parts.push(Part::Block([4., 60., 20., 8.], 2., if hovered { 0x3390ecff } else { 0x3390ec80 }));
        parts.extend([Part::Frost([4., 72., 20., 10.], 2., 1.), Part::Mixed([28., 72., 10., 10.], 0xff8080ff)]);
        if menu > 0. {
            parts.extend([Part::FadeOpen, Part::Block([10., 40., 30., 14.], 2., 0xffffffff), Part::Block([12., 42., 20., 4.], 1., 0x3390ecff), Part::FadeClose(menu)]);
        }
        parts
    };
    let steps = [page(true, 0.), page(false, 0.), page(false, 0.4), page(false, 0.8), page(false, 0.5), page(false, 0.)];
    for scale in [1., 1.5, 2.] {
        let plain = steps.each_ref().map(|parts| whole(parts, scale));
        PARTS.set(page(false, 0.));
        SHOWS_DAMAGE.set(true);
        let mut stand = Stand::new(Content::Parts, scale);
        for (step, parts) in steps.iter().enumerate() {
            stand.change(parts);
            let shown = stand.pixels();
            let painted = shown.as_chunks::<4>().0.iter().zip(plain[step].as_chunks::<4>().0).filter(|(shown, plain)| shown != plain).count();
            assert!(painted * 16 < shown.len(), "step {step} at {scale}: {painted} of {}", shown.len() / 4);
        }
        SHOWS_DAMAGE.set(false);
    }
}

#[test]
fn glass_and_a_blend_that_stay_show_what_changes_below_them() {
    let _guard = exclusive();
    let page = |[ink, side]: [u32; 2], [x, beside]: [f32; 2], fade: f32| {
        let mut parts = vec![Part::Block([0., 0., 120., 90.], 0., 0x182533ff)];
        parts.extend(grid(70));
        parts.extend([Part::Block([x, 40., 14., 12.], 2., ink), Part::Block([62. + beside, 34., 3., 24.], 0., side), Part::Block([4., 4., 20., 20.], 0., ink), Part::Block([90., 60., 16., 12.], 0., ink)]);
        parts.extend([Part::FadeOpen, Part::Block([44., 44., 20., 14.], 3., 0xff3b30ff), Part::Block([50., 48., 24., 16.], 3., 0x34c759ff), Part::FadeClose(fade)]);
        parts.extend(grid(70));
        parts.extend([Part::Frost([30., 34., 30., 24.], 5., 1.), Part::Glass(28), Part::Mixed([86., 56., 24., 20.], 0xff8080ff)]);
        parts.extend(grid(70));
        parts
    };
    let steps = [
        ("the ground changes", page([0xffcc00ff, 0x3390ecff], [34., 0.], 0.7)),
        ("the ground moves", page([0xffcc00ff, 0x3390ecff], [35., 0.], 0.7)),
        ("a neighbour in the blur changes", page([0xffcc00ff, 0xff3b30ff], [35., 0.], 0.7)),
        ("a neighbour in the blur moves", page([0xffcc00ff, 0xff3b30ff], [35., 1.], 0.7)),
        ("a group below fades", page([0xffcc00ff, 0xff3b30ff], [35., 1.], 0.4)),
        ("a group below fades again", page([0xffcc00ff, 0xff3b30ff], [35., 1.], 0.2)),
        ("everything below changes", page([0x3390ecff, 0x34c759ff], [38., 2.], 0.9)),
    ];
    for scale in [1., 1.25, 1.5, 2.] {
        let plain = steps.each_ref().map(|(_, parts)| whole(parts, scale));
        PARTS.set(page([0x3390ecff; 2], [34., 0.], 0.7));
        let mut stand = Stand::new(Content::Parts, scale);
        for ((name, parts), plain) in steps.iter().zip(&plain) {
            let before = stand.pixels();
            let count = stand.change(parts);
            let shown = stand.pixels();
            assert!(shown == *plain && shown != before, "{name} at {scale}");
            assert!(count * 2 < parts.len(), "{name} at {scale}: {count} of {}", parts.len());
        }
    }
}

#[test]
fn a_group_that_leaves_or_comes_beside_an_equal_one_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let page = |groups: &[u32]| {
        let mut parts = grid(70);
        for &ink in groups {
            parts.extend([Part::GroupOpen([0., 0., 120., 60.]), Part::Block([0., 0., 120., 60.], 0., ink), Part::GroupClose(0.5)]);
        }
        parts.extend(grid(70));
        parts
    };
    let [red, green, blue] = [0xff3b30ff, 0x34c759ff, 0x007affff];
    let steps: [&[u32]; 9] = [&[red, green], &[green], &[red, green], &[red], &[blue, red], &[red, blue, red], &[red, red], &[red], &[]];
    for scale in [1., 1.5] {
        let shots = steps.map(|groups| whole(&page(groups), scale));
        PARTS.set(page(steps[0]));
        let mut stand = Stand::new(Content::Parts, scale);
        let wrong: Vec<_> = (1..steps.len()).filter(|&step| {
            stand.change(&page(steps[step]));
            stand.pixels() != shots[step]
        }).collect();
        assert!(wrong.is_empty(), "steps {wrong:?} at {scale}");
    }
}

#[test]
fn lights_that_move_over_turned_pictures_leave_the_cards_beside_them() {
    let _guard = exclusive();
    let page = |step: u32| {
        (0..6).flat_map(|at| {
            let (x, y) = ((at % 3) as f32 * 40., (at / 3) as f32 * 45.);
            let mut card: Vec<Part> = (0..20).map(|dot| Part::Block([x + (dot % 5) as f32 * 7., y + (dot / 5) as f32 * 4., 5., 3.], 1., 0x3390ec80)).collect();
            card.extend([Part::GroupOpen([x, y + 32., 36., 10.]), Part::Block([x, y + 32., 36., 10.], 0., 0x34c759ff), Part::GroupClose(0.5)]);
            card.push(Part::Turned([x + 24., y + 18., 10., 10.], 45., 0xff3b30ff));
            let light = if at % 2 == 0 { step * 0x30 << 24 | 0x80ff80c0 } else { 0x80ff80c0 };
            card.push(Part::Turned([x + 4., y + 18., 10., 10.], 45., light));
            card
        }).collect::<Vec<_>>()
    };
    for scale in [1., 1.5] {
        let shots: Vec<_> = (0..5).map(|step| whole(&page(step), scale)).collect();
        PARTS.set(page(0));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<usize> = (1..5).map(|step| {
            let count = stand.change(&page(step as u32));
            assert!(stand.pixels() == shots[step], "step {step} at {scale}");
            count
        }).collect();
        assert!(counts[1..].iter().all(|count| *count <= 3), "{counts:?} at {scale}");
    }
}

#[test]
fn a_block_that_left_is_marked_once_beside_a_turning_wheel() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..64).map(|at| Part::Block([(at % 10) as f32 * 11., 28. + (at / 10) as f32 * 9., 8., 7.], 2., 0x3390ec80)).collect();
    let caret = [&[Part::Wheel(10., 8.)], &still[..], &[Part::Block([96., 70., 2., 14.], 0., 0xff0000ff)]].concat();
    let bare = &caret[..caret.len() - 1];
    let plain = [(1, &caret[..]), (1, bare), (2, bare)].map(|(step, parts)| whole_at(parts, 1., moment(step)));
    PARTS.set(caret.clone());
    SHOWS_DAMAGE.set(true);
    let mut stand = Stand::new(Content::Parts, 1.);
    let seen = |stand: &mut Stand, plain| marked(&stand.pixels(), plain, 120).unwrap();
    stand.pass(moment(1));
    assert_eq!(seen(&mut stand, &plain[0]), ([0, 0, 120, 90], RED));
    for (parts, plain) in [(bare, &plain[1]), (&caret, &plain[0]), (bare, &plain[1])] {
        stand.change(parts);
        let (area, color) = seen(&mut stand, plain);
        assert!(area[3] > 80, "{area:?} {color:?}");
    }
    assert_eq!(seen(&mut stand, &plain[1]).1, GREEN);
    let staged = stand.painted().0;
    stand.pass(moment(2));
    let (area, color) = seen(&mut stand, &plain[2]);
    assert_eq!((stand.painted().0, color), (staged, GREEN));
    assert!(area[2] < 60 && area[3] < 40, "{area:?}");
}

#[test]
fn still_drawings_between_two_spinners_stay_out_of_each_turn() {
    let _guard = exclusive();
    let still = [
        Part::Block([2., 38., 116., 50.], 0., 0x203040ff),
        Part::Block([5., 40., 110., 45.], 2., 0x4070a0ff),
        Part::Text(0, [8., 58., 0.8], 1., 0xffffffff),
    ];
    for gap in 1..=still.len() {
        let mut parts = vec![Part::Wheel(10., 8.)];
        parts.extend_from_slice(&still[..gap]);
        parts.push(Part::Wheel(74., 8.));
        for scale in [1., 1.5, 2.] {
            let plain = [2, 3, 4].map(|step| whole_at(&parts, scale, moment(step)));
            assert!(plain.windows(2).all(|pair| pair[0] != pair[1]));
            PARTS.set(parts.clone());
            for show in [true, false] {
                SHOWS_DAMAGE.set(show);
                let mut stand = Stand::new(Content::Parts, scale);
                stand.pass(moment(1));
                let builds = STAGED.get();
                for (step, expected) in (2..).zip(&plain) {
                    let before = painted_items();
                    stand.pass(moment(step));
                    let drawn = painted_items() - before;
                    let image = stand.pixels();
                    if show {
                        let area = image
                            .chunks_exact(4)
                            .zip(expected.chunks_exact(4))
                            .filter(|(a, b)| a != b)
                            .count();
                        let panel = (120. * scale) as usize * (38. * scale) as usize * 4;
                        assert!(
                            area > 0 && area <= (120. * 38. * scale * scale) as usize,
                            "marked {area} pixels at {scale}"
                        );
                        assert!(image[panel..] == expected[panel..]);
                    } else {
                        assert!(image == *expected, "step {step} at {scale}");
                    }
                    assert_eq!(drawn, 2 * COLORS.len());
                }
                assert_eq!(STAGED.get(), builds);
            }
        }
    }
}

#[test]
fn a_moving_part_is_marked_where_it_is_now() {
    let _guard = exclusive();
    WAIT.set(Some(EVERY));
    let plain: Vec<_> = (1..=8).map(|step| fresh(Content::Bare, 1., moment(step))).collect();
    SHOWS_DAMAGE.set(true);
    let mut stand = Stand::new(Content::Bare, 1.);
    let staged = stand.painted().0;
    stand.pass(moment(1));
    for (step, shots) in (2..).zip(plain.windows(2)) {
        stand.pass(moment(step));
        let (mark, color) = marked(&stand.pixels(), &shots[1], 120).unwrap();
        let (change, _) = marked(&shots[0], &shots[1], 120).unwrap();
        let is_around = mark[0] <= change[0] && mark[1] <= change[1] && mark[2] >= change[2] && mark[3] >= change[3];
        let is_close = mark.iter().zip(change).all(|(mark, change)| mark.abs_diff(change) < 15);
        assert!(color == GREEN && is_around && is_close, "step {step}: {mark:?} around {change:?}");
    }
    assert_eq!(stand.painted().0, staged);
    WAIT.set(None);
}

#[test]
fn a_switch_marks_both_windows_at_once_then_what_changes_and_takes_every_mark_away() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let caret = [&still[..40], &[Part::Block([30., 30., 2., 14.], 0., 0xff0000ff)], &still[40..]].concat();
    let plain = [&still, &caret].map(|parts| whole(parts, 2.));
    PARTS.set(still.clone());
    let mut stand = Stand::new(Content::Parts, 2.);
    let (first, second) = (stand.window, stand.cx.open_headless_window(size(px(120.), px(90.)), screen).unwrap().into());
    stand.cx.platform().window(second).unwrap().simulate_scale_factor_change(2.);
    let mut shots = |change: &dyn Fn()| {
        change();
        for window in [first, second] {
            stand.cx.update_window(window, |_, window, cx| settle(window, cx)).unwrap();
        }
        [first, second].map(|window| {
            stand.window = window;
            stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
            stand.pixels()
        })
    };
    let turn = |on: bool| move || panes::loom_show_damage(on);
    let show = |parts: &[Part]| {
        PARTS.set(parts.to_vec());
        panes::redraw_window(1);
    };
    let (window, part) = (Some(([0, 0, 240, 180], RED)), Some(([56, 56, 68, 92], GREEN)));
    let marks = |shots: &[Vec<u8>; 2], other: usize| [marked(&shots[0], &plain[0], 240), marked(&shots[1], &plain[other], 240)];
    shots(&|| {});
    assert!(shots(&|| {}) == [&plain[0], &plain[0]].map(Vec::clone), "switched off");
    assert_eq!(marks(&shots(&turn(true)), 0), [window, window], "switched on");
    shots(&|| show(&caret));
    let gone = shots(&|| show(&still));
    assert_eq!(marks(&gone, 0), [window, part], "only the second window changed");
    let painted = painted_items();
    assert!(shots(&|| {}) == gone && shots(&turn(true)) == gone && painted_items() == painted, "at rest");
    assert!(shots(&turn(false)) == [&plain[0], &plain[0]].map(Vec::clone), "switched off again");
}

const ROW: f32 = 7.;

fn list(rows: &[(usize, f32, f32, u32)], down: f32) -> Vec<Part> {
    let mut parts = vec![Part::ClipOpen([6., 10., 100., 70.])];
    for (row, &(words, x, opacity, ink)) in rows.iter().enumerate() {
        let y = down + ROW * row as f32;
        parts.push(Part::Block([x - 2., y, 90., 7.], 3., 0x30507080));
        parts.push(Part::Text(words, [x, y + 7., 1.], opacity, ink));
    }
    parts.push(Part::ClipClose);
    parts
}

#[test]
fn a_line_that_only_moves_up_or_down_is_prepared_once() {
    let _guard = exclusive();
    let rows: Vec<_> = (0..9).map(|row| (row, 10.3, 1., 0)).collect();
    PARTS.set(list(&rows, 14.));
    let mut stand = Stand::new(Content::Parts, 2.);
    stand.change(&list(&rows, 15.));
    let prepared = text::prepared_lines();
    for down in [16., 16.5, 13.25, 14.] {
        stand.change(&list(&rows, down));
    }
    assert_eq!(text::prepared_lines(), prepared);
    let blue = [&[(0, 10.3, 1., 0x0000ffff)], &rows[1..]].concat();
    stand.change(&list(&blue, 15.));
    assert_eq!(text::prepared_lines(), prepared + 1);
}

#[test]
fn a_moving_line_with_an_emoji_keeps_the_letters_on_both_sides() {
    let _guard = exclusive();
    let rows: Vec<_> = (0..9).map(|i| (4, 9.25 + i as f32, 0.75, 0)).collect();
    for scale in [1., 1.875, 2.] {
        let steps = [14.25, 14.5, 15.125, 15.75].map(|y| list(&rows, y));
        let fresh = steps.each_ref().map(|parts| whole(parts, scale));
        PARTS.set(list(&rows, 13.));
        let mut stand = Stand::new(Content::Parts, scale);
        stand.change(&list(&rows, 14.));
        let gathered = text::GATHERED.get();
        for (parts, pixels) in steps.iter().zip(fresh) {
            stand.change(parts);
            assert!(stand.pixels() == pixels, "at scale {scale}");
            assert_eq!(text::GATHERED.get(), gathered);
        }
    }
}

#[test]
fn scrolled_texts_show_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let mut seed = 0x2545_f491_u32;
    let mut next = move |most: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % most
    };
    for scale in [1., 1.25, 1.5, 2.] {
        let row = |next: &mut dyn FnMut(u32) -> u32| (next(WORDS.len() as u32) as usize, 8. + next(40) as f32 / 8., [1., 1., 1., 0.6][next(4) as usize], [0, 0, 0xff4040ff][next(3) as usize]);
        let mut rows: Vec<_> = (0..16).map(|_| row(&mut next)).collect();
        let mut down = -8.;
        PARTS.set(list(&rows, down));
        let mut stand = Stand::new(Content::Parts, scale);
        let (mut shown, prepared) = (Vec::new(), text::prepared_lines());
        for step in 0..60 {
            down += [0.25, 0.5, 1., 3.5, 7.1, -0.25, -1., -4., -6.7][next(9) as usize];
            if down < -20. {
                rows.remove(0);
                rows.push(row(&mut next));
                down += ROW;
            } else if down > 0. {
                rows.pop();
                rows.insert(0, row(&mut next));
                down -= ROW;
            }
            if step % 9 == 0 {
                let at = next(16) as usize;
                rows[at] = row(&mut next);
            }
            let parts = list(&rows, down);
            stand.change(&parts);
            shown.push((parts, stand.pixels()));
        }
        drop(stand);
        assert!((8..200).contains(&(text::prepared_lines() - prepared)), "at {scale}");
        for (step, (parts, pixels)) in shown.into_iter().enumerate() {
            assert!(pixels == whole(&parts, scale), "step {step} at {scale}");
        }
    }
}

const BESIDE: usize = 60;

fn beside_a_list(rows: std::ops::Range<i32>, by: f32) -> Vec<Part> {
    let beside = (0..BESIDE).map(|at| Part::Block([(at % 4) as f32 * 9., (at / 4) as f32 * 5., 8., 4.], 1., 0x3390ec80));
    let rows = rows.flat_map(|row| (0..6).map(move |at| Part::Block([40. + at as f32 * 13., row as f32 * 7. + by, 12., 6.], 1., 0x34c75960 + row.rem_euclid(10) as u32 * 16)));
    let above = [Part::Shadow([40., 2., 78., 12.], 0x00000060), Part::Block([40., 2., 78., 12.], 4., 0xffffffc0), Part::Line([44., 6., 30., 2.], 0xff3b30ff)];
    beside.chain(rows).chain(above).collect()
}

#[test]
fn a_list_that_scrolls_paints_only_itself() {
    let _guard = exclusive();
    for scale in [1., 1.5, 2.] {
        let lists: Vec<_> = (0..24).map(|step| beside_a_list(-step / 7..13 - step / 7, step as f32 * 1.25)).collect();
        let shots: Vec<_> = lists.iter().map(|list| whole(list, scale)).collect();
        PARTS.set(lists[0].clone());
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<_> = (1..lists.len()).map(|step| {
            let count = stand.change(&lists[step]);
            assert!(stand.pixels() == shots[step], "step {step} at {scale}");
            count
        }).collect();
        assert!(counts[0] > 78 + BESIDE && counts[1..].iter().all(|count| *count <= 80), "{counts:?}");
    }
}

#[test]
fn a_long_row_that_changes_together_with_a_far_block_leaves_the_rest_alone() {
    let _guard = exclusive();
    let frame = |step: u32, long: u32| {
        let block = |x: f32, y: f32, color: u32| Part::Block([x, y, 3., 5.], 0., color);
        let beside = (0..BESIDE as u32).map(|at| block((at % 30) as f32 * 4., (at / 30) as f32 * 7., 0x3390ecff));
        let row = (0..long).map(|at| block((at % 30) as f32 * 4., 40. + (at / 30) as f32 * 7., 0x34c75900 + 0x80 + (step * 9 + at) % 0x70));
        std::iter::once(block(0., 80., 0xff3b3000 + 0x80 + step * 9)).chain(beside).chain(row).collect::<Vec<_>>()
    };
    for (long, scale) in [(12, 1.), (17, 1.), (40, 1.), (40, 1.5)] {
        let frames: Vec<_> = (0..8).map(|step| frame(step, long)).collect();
        let shots: Vec<_> = frames.iter().map(|parts| whole(parts, scale)).collect();
        PARTS.set(frames[0].clone());
        let mut stand = Stand::new(Content::Parts, scale);
        for step in 1..frames.len() {
            let count = stand.change(&frames[step]);
            assert!(stand.pixels() == shots[step], "{long} in step {step} at {scale}");
            assert!(step == 1 || count <= long as usize + 1, "{count} for {long} in step {step} at {scale}");
        }
    }
}

#[test]
fn a_blinking_block_in_a_list_paints_only_itself_soon_after_the_list_stands_still() {
    let _guard = exclusive();
    let list = |by: f32, shown: bool| {
        let mut parts = beside_a_list(0..13, by);
        parts.insert(BESIDE + 39, Part::Block([60., 50. + by, 2., 6.], 0., if shown { 0xff0000ff } else { 0x00ff00ff }));
        parts
    };
    let shots = [false, true].map(|shown| whole(&list(4., shown), 1.));
    PARTS.set(list(0., false));
    let mut stand = Stand::new(Content::Parts, 1.);
    for by in 1..5 {
        stand.change(&list(by as f32, false));
    }
    let counts: Vec<_> = (0..20).map(|blink| {
        let count = stand.change(&list(4., blink % 2 == 0));
        assert!(stand.pixels() == shots[usize::from(blink % 2 == 0)], "blink {blink}");
        count
    }).collect();
    assert!(counts[12..].iter().all(|count| *count <= 2), "{counts:?}");
}

#[test]
fn a_list_that_scrolls_and_changes_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let mut seed = 0x2545_f491_u32;
    let mut next = move |most: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % most
    };
    let mut kept = 0;
    for scale in [1., 1.25, 2.] {
        let (mut first, mut count, mut by, mut blink) = (0, 12, 0., 0);
        let mut lists = vec![beside_a_list(0..12, 0.)];
        for _ in 0..120 {
            match next(12) {
                0 => first -= next(3) as i32,
                1 => count = 4 + next(14) as i32,
                2 => blink = next(4),
                3 | 4 => {}
                _ => by = (by + next(9) as f32 * 0.75 - 2.) % 40.,
            }
            let mut parts = beside_a_list(first..first + count, by);
            for at in 0..blink as usize {
                parts[7 + at * 11] = [Part::Faded, Part::Mixed([2., 20., 20., 20.], 0x80ff80ff), Part::Gradient([2., 40., 30., 9.], 90., 0xff0000ff, 0x00ff00ff, None)][at];
            }
            lists.push(parts);
        }
        PARTS.set(lists[0].clone());
        let mut stand = Stand::new(Content::Parts, scale);
        let shown: Vec<_> = lists.iter().map(|parts| {
            kept += usize::from(stand.change(parts) + BESIDE / 2 < parts.len());
            stand.pixels()
        }).collect();
        drop(stand);
        for (step, (parts, pixels)) in lists.iter().zip(shown).enumerate() {
            assert!(pixels == whole(parts, scale), "step {step} at {scale}");
        }
    }
    assert!(kept > 200, "{kept}");
}

fn grid(count: usize) -> Vec<Part> {
    (0..count).map(|at| Part::Block([(at % 20) as f32 * 6., (at / 20) as f32 * 4., 5., 3.], 1., 0x3390ec80 + (at % 50) as u32)).collect()
}

#[test]
fn what_changed_once_rests_while_another_part_changes_in_each_frame() {
    let _guard = exclusive();
    for count in [30, 90, 400] {
        let mut parts = grid(count);
        PARTS.set(parts.clone());
        let mut stand = Stand::new(Content::Parts, 1.);
        let mut turn = |parts: &mut Vec<Part>, step: u32| {
            parts[count / 2] = Part::Block([50., 40., 9., 9.], 2., step * 0x1f3d00 | 0xff);
            stand.change(parts)
        };
        (0..6).for_each(|step| _ = turn(&mut parts, step));
        for (once, at) in [2, count / 2 - 3, count / 2 + 3, count - 2].into_iter().enumerate() {
            parts[at] = Part::Block([10. * at as f32 % 100., 60., 7., 7.], 1., 0xff00ffff);
            turn(&mut parts, 10 + 5 * once as u32);
            let counts: Vec<_> = (11..15).map(|step| turn(&mut parts, step + 5 * once as u32)).collect();
            assert!(counts[0] <= 4 && counts[1..] == [1; 3], "{counts:?} at {at} of {count}");
        }
        assert!(stand.pixels() == whole(&parts, 1.), "{count}");
    }
}

#[test]
fn a_list_that_moves_again_after_a_rest_paints_only_itself() {
    let _guard = exclusive();
    let page = |by: f32, caret: u32| -> Vec<Part> {
        let rows = (0..72).map(|at| Part::Block([10. + (at % 3) as f32 * 30., (at / 3) as f32 * 3. + by, 28., 2.], 0., 0x34c759ff));
        grid(12).into_iter().chain(rows).chain(grid(90)).chain([Part::Block([100., 80., 2., 6.], 0., caret)]).collect()
    };
    PARTS.set(page(0., 0xff));
    let mut stand = Stand::new(Content::Parts, 1.);
    assert!(stand.change(&page(1., 0xff)) <= 72 + 2 * 64);
    for by in 2..6 {
        let rest: Vec<_> = (1..10).map(|step| stand.change(&page(by as f32 - 1., step * 0x100 | 0xff))).collect();
        assert!(rest[1..] == [1; 8], "{rest:?} before step {by}");
        let count = stand.change(&page(by as f32, 9 * 0x100 | 0xff));
        assert_eq!(count, 72, "step {by}");
    }
    assert!(stand.pixels() == whole(&page(5., 9 * 0x100 | 0xff), 1.));
}

#[test]
fn many_places_that_change_in_each_frame_leave_what_lies_between_them() {
    let _guard = exclusive();
    for between in [1, 2, 5] {
        let page = |light: u32| -> Vec<Part> {
            grid(30 * (between + 1)).into_iter().enumerate().map(|(at, part)| match part {
                Part::Block(area, radius, _) if at % (between + 1) == 0 => Part::Block(area, radius, light + at as u32 * 0x100),
                part => part,
            }).collect()
        };
        PARTS.set(page(0xff));
        let mut stand = Stand::new(Content::Parts, 1.);
        let counts: Vec<_> = (1..8).map(|step| stand.change(&page(step * 0x20000 | 0xff))).collect();
        assert_eq!(counts[1..], [30; 6], "{between}");
        assert!(stand.pixels() == whole(&page(7 * 0x20000 | 0xff), 1.), "{between}");
    }
}

#[test]
fn the_first_change_in_a_short_scene_leaves_a_large_background_alone() {
    let _guard = exclusive();
    for extra in [0, 59, 60] {
        let page = |back, ink| {
            let mut parts = vec![Part::Block([2., 4., 116., 82.], 8., back)];
            parts.extend((0..extra).map(|i| {
                Part::Block(
                    [72. + (i % 10) as f32, 6. + (i / 10) as f32, 1., 1.],
                    0.,
                    0xffffff60,
                )
            }));
            parts.push(Part::Block([80., 10., 8., 10.], 3., ink));
            parts
        };
        let initial = page(0x203040ff, 0x777777ff);
        let switched = page(0x203040ff, 0x0080ffff);
        let changed = page(0x602030ff, 0x0080ffff);
        for scale in [1., 1.5, 2.] {
            let [first, next, last] =
                [&initial, &switched, &changed].map(|parts| whole(parts, scale));
            assert!(first != next && next != last);
            for show in [true, false] {
                PARTS.set(initial.clone());
                SHOWS_DAMAGE.set(show);
                let mut stand = Stand::new(Content::Parts, scale);
                let count = stand.change(&switched);
                assert!((1..=extra + 2).contains(&count));
                let image = stand.pixels();
                if show {
                    let width = (120. * scale) as usize;
                    let ([x, y, right, bottom], color) = marked(&image, &next, width).unwrap();
                    let area = (right - x) * (bottom - y);
                    assert!(
                        area > 0 && area <= (24. * 24. * scale * scale) as usize,
                        "marked {area} pixels at {scale}"
                    );
                    assert_eq!(color, GREEN);
                } else {
                    assert!(image == next);
                    assert!(stand.change(&changed) > 0);
                    assert!(stand.pixels() == last);
                }
            }
        }
    }
}

#[test]
fn wide_backgrounds_that_changed_once_rest_while_a_small_picture_loads() {
    let _guard = exclusive();
    let page = |color: u32, shine: u32| {
        let wide = [[0., 0., 120., 90.], [0., 0., 120., 80.], [4., 10., 110., 70.], [6., 12., 100., 60.]].map(|area| Part::Block(area, 2., color));
        [&grid(12)[..], &wide[..2], &grid(3)[..], &wide[2..], &grid(5)[..], &[Part::Block([30., 30., 9., 9.], 2., shine)], &grid(8)[..]].concat()
    };
    for scale in [1., 2.] {
        PARTS.set(page(0x203040ff, 0xff));
        let mut stand = Stand::new(Content::Parts, scale);
        stand.change(&page(0x203040ff, 0x11ff));
        stand.change(&page(0x405060ff, 0x22ff));
        let counts: Vec<_> = (3..12).map(|step| stand.change(&page(0x405060ff, step * 0x1100 | 0xff))).collect();
        assert_eq!(counts, [1; 9]);
        assert!(stand.pixels() == whole(&page(0x405060ff, 11 * 0x1100 | 0xff), scale));
    }
}

#[test]
fn a_change_in_a_new_place_paints_a_piece_of_the_window() {
    let _guard = exclusive();
    let parts = grid(460);
    PARTS.set(parts.clone());
    let mut stand = Stand::new(Content::Parts, 1.);
    let changed = |at: usize| [&parts[..at], &[Part::Block([at as f32 % 90., 30., 9., 9.], 2., 0xff3b30ff)], &parts[at..]].concat();
    let places = [100, 400, 260, 10, 110, 459, 101];
    let shown = places.map(|at| (stand.change(&changed(at)), stand.pixels()));
    let hovers: Vec<_> = (0..460).step_by(3).map(|at| stand.change(&changed(at))).collect();
    assert!(hovers.iter().sum::<usize>() <= 20 * hovers.len(), "{hovers:?}");
    let last = [stand.change(&parts), stand.change(&changed(457))];
    assert!(last.iter().all(|count| *count <= 40), "{last:?}");
    drop(stand);
    for (at, (count, pixels)) in places.into_iter().zip(shown) {
        assert!(count <= 70, "{count} at {at}");
        assert!(pixels == whole(&changed(at), 1.), "{at}");
    }
}

#[test]
fn hovers_changes_scrolls_and_sizes_in_any_order_show_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let mut seed = 0x6a09_e667_u32;
    let mut next = move |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % most
    };
    let row = |at: usize, y: f32, looks: usize| {
        let mut parts = vec![Part::Shadow([14., y, 70., 6.], 0x00000060), Part::Block([14., y, 70., 6.], 2., if looks & 1 > 0 { 0x3390ecff } else { 0x20304060 })];
        parts.push(Part::Text(at % WORDS.len(), [16., y + 5., 1.], 1., 0));
        match if (10. ..70.).contains(&y) { looks >> 1 } else { 0 } {
            1 => parts.push(Part::Mixed([20., y, 30., 6.], 0xff8080ff)),
            2 => parts.push(Part::Cut([20., y, 30., 6.])),
            3 => parts.extend([Part::RoundOpen, Part::Line([15., y, 60., 6.], 0x40c0ffff), Part::RoundClose([15., y, 60., 6.], 3.)]),
            4 => parts.push(Part::Wheel(60., y)),
            5 => parts.push(Part::Gradient([30., y, 20., 5.], 90., 0xff0000ff, 0x00ff00ff, None)),
            6 => parts.extend([Part::BlurOpen, Part::Line([40., y - 4., 20., 14.], 0xffcc00ff), Part::BlurClose(1.5)]),
            7 => parts.extend([Part::FadeOpen, Part::Shadow([20., y - 3., 40., 12.], 0x000000a0), Part::Block([20., y - 3., 40., 12.], 3., 0x34c759ff), Part::Block([30., y - 5., 9., 16.], 1., 0xff3b30ff), Part::FadeClose(0.5)]),
            _ => {}
        }
        parts
    };
    let scene = |looks: &[usize], by: f32, menu: usize| {
        let mut parts = grid(90);
        parts.push(Part::ClipOpen([12., 8., 90., 74.]));
        parts.extend(looks.iter().enumerate().flat_map(|(at, &looks)| row(at, by + at as f32 * 7., looks)));
        parts.push(Part::ClipClose);
        parts.extend([Part::Frost([12., 2., 90., 14.], 4., 1.), Part::Block([12., 2., 90., 14.], 4., 0xffffff30), Part::Line([20., 6., 30., 2.], 0xff3b30ff)]);
        parts.extend(grid(30));
        match menu {
            1 => parts.extend([Part::FadeOpen, Part::Block([40., 20., 50., 50.], 4., 0xffffffff), Part::Block([44., 24., 40., 6.], 2., 0x3390ecff), Part::FadeClose(0.6)]),
            2 => parts.extend([Part::GroupOpen([40., 20., 50., 50.]), Part::Block([40., 20., 50., 50.], 4., 0x203040ff), Part::GroupClose(0.8), Part::Frost([50., 30., 20., 20.], 4., 1.)]),
            3 => parts.push(Part::Block([0., 0., 120., 90.], 0., 0x101820ff)),
            _ => {}
        }
        parts
    };
    let (mut small, mut steps) = (0, 0);
    for scale in [1., 1.25, 1.5, 2.] {
        let (mut looks, mut by, mut menu, mut wide) = ((0..12).map(|_| next(2)).collect::<Vec<_>>(), 0., 0, false);
        PARTS.set(scene(&looks, by, menu));
        let mut stand = Stand::new(Content::Parts, scale);
        let mut shown = Vec::new();
        for step in 0..150 {
            match next(10) {
                0..4 => {
                    let at = next(looks.len());
                    looks[at] ^= 1;
                }
                4 | 5 => {
                    let at = next(looks.len());
                    looks[at] = next(16);
                }
                6 => by = next(40) as f32 * 0.75 - 20.,
                7 => menu = next(4),
                8 if next(2) == 0 => _ = looks.pop(),
                8 => looks.push(next(16)),
                _ if step % 3 == 0 => {
                    wide = !wide;
                    stand.cx.platform().window(stand.window).unwrap().simulate_resize(size(px(if wide { 150. } else { 120. }), px(90.)));
                    stand.cx.run_until_parked();
                }
                _ => {}
            }
            let parts = scene(&looks, by, menu);
            let count = stand.change(&parts);
            small += usize::from(count * 3 < parts.len());
            steps += 1;
            if !wide {
                let blurred: Vec<f32> = looks.iter().enumerate().filter(|(_, looks)| **looks >> 1 == 6).map(|(at, _)| by + at as f32 * 7.).collect();
                shown.push((step, parts, stand.pixels(), blurred));
            }
        }
        drop(stand);
        for (step, parts, pixels, blurred) in shown {
            let plain = whole(&parts, scale);
            let width = (120. * scale) as usize;
            let differs = |at: usize| {
                let (x, y) = ((at / 4 % width) as f32 / scale, (at / 4 / width) as f32 / scale);
                let is_blurred = scale == 1.5 && (34. ..66.).contains(&x) && blurred.iter().any(|row| (row - 10. ..row + 16.).contains(&y));
                pixels[at] != plain[at] && !(is_blurred && pixels[at].abs_diff(plain[at]) < 28)
            };
            let first = (0..plain.len()).find(|&at| pixels[at] != plain[at] && differs(at));
            assert!(first.is_none(), "step {step} at {scale}: {:?} {blurred:?} {:?}", first.map(|at| (at / 4 % width, at / 4 / width, pixels[at], plain[at])), marked(&pixels, &plain, width));
        }
    }
    assert!(small * 2 > steps, "{small} of {steps}");
}

#[test]
fn a_film_and_its_controls_leave_the_rest_of_a_small_window() {
    let _guard = exclusive();
    for fades in [false, true] {
        let page = |step: u32| {
            let shown = 0.95 - step as f32 * 0.05;
            let controls = [Part::Block([30., 60., 60., 12.], 4., 0x203040ff), Part::Block([34., 64., 4. + step as f32, 3.], 1., 0xffffffff), Part::Block([80., 62., 6., 6.], 3., 0xff3b30ff)];
            let film = Part::Gradient([10., 10., 100., 66.], step as f32 * 9., 0xff5500ff, 0x0055ffff, None);
            let mut parts = [&grid(10)[..], &[film], &grid(3)].concat();
            if fades { parts.push(Part::FadeOpen); }
            parts.extend(controls);
            if fades { parts.push(Part::FadeClose(shown)); }
            parts.extend(grid(3));
            parts
        };
        for scale in [1., 1.5] {
            let shots: Vec<_> = (0..12).map(|step| whole(&page(step), scale)).collect();
            PARTS.set(page(0));
            let mut stand = Stand::new(Content::Parts, scale);
            let counts: Vec<_> = (1..12).map(|step| {
                let count = stand.change(&page(step));
                assert!(stand.pixels() == shots[step as usize], "step {step} at {scale}");
                count
            }).collect();
            println!("film and controls, fades {fades} at {scale}: {counts:?} of {}", page(0).len() + 3);
            assert!(counts[2..].iter().all(|count| *count <= if fades { 8 } else { 2 }), "{counts:?}");
        }
    }
}

#[test]
fn two_places_a_few_drawings_apart_are_painted_alone() {
    let _guard = exclusive();
    let blink = |step: usize| if step % 2 == 0 { 0xff0000ff } else { 0xff000040 };
    let login = |step: usize| {
        let mut parts = grid(25);
        parts[9] = Part::Turned([20. + step as f32 * 2., 50., 20., 20.], 30., 0x3390ecff);
        parts[19] = Part::Block([80., 50., 2., 14.], 0., blink(step));
        parts
    };
    let poll = |step: usize| [&grid(105)[..], &[Part::Wheel(10., 70.)], &grid(20), &[Part::Block([96., 70., 2., 14.], 0., blink(step))], &grid(5)].concat();
    let pages: [(&dyn Fn(usize) -> Vec<Part>, usize); 2] = [(&login, 2), (&poll, COLORS.len() + 1)];
    for (at, (page, most)) in pages.into_iter().enumerate() {
        let shots: Vec<_> = (0..6).map(|step| whole(&page(step), 1.5)).collect();
        PARTS.set(page(0));
        let mut stand = Stand::new(Content::Parts, 1.5);
        let counts: Vec<usize> = (1..6).map(|step| {
            let count = stand.change(&page(step));
            assert!(stand.pixels() == shots[step], "page {at}, step {step}");
            count
        }).collect();
        assert!(counts[1..].iter().all(|count| *count <= most), "page {at}: {counts:?}");
    }
}

#[test]
fn a_frosted_glass_that_changes_and_one_that_stays_leave_the_rest() {
    let _guard = exclusive();
    let page = |wide: f32, light: u32| -> Vec<Part> {
        [&grid(200)[..], &[Part::Frost([20., 20., wide, 30.], 4., 1.), Part::Block([20., 20., wide, 30.], 4., 0xffffff30)], &grid(100), &[Part::Block([90., 70., 9., 9.], 2., light)], &grid(100)].concat()
    };
    for scale in [1., 1.25, 1.5] {
        let page = |step: usize| page(40. + step.min(6) as f32, step as u32 * 0x100 | 0xff);
        let shots: Vec<_> = (0..12).map(|step| whole(&page(step), scale)).collect();
        PARTS.set(page(0));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<_> = (1..12).map(|step| {
            let count = stand.change(&page(step));
            assert!(stand.pixels() == shots[step], "step {step} at {scale}");
            count
        }).collect();
        assert!(counts[1..6].iter().all(|count| *count <= 40) && counts[6..] == [1; 5], "{counts:?}");
    }
}

#[test]
fn a_pressed_glass_paints_its_own_parts_and_a_glass_at_rest_none() {
    let _guard = exclusive();
    let page = |side: u32, light: u32| [&grid(200)[..], &[Part::Glass(side), Part::Block([20., 20., 12., 12.], 6., 0xffffff30)], &grid(100), &[Part::Block([90., 70., 9., 9.], 2., light)], &grid(100)].concat();
    for scale in [1., 1.25, 1.5] {
        let page = |step: u32| page(40 + step.min(6), step * 0x100 | 0xff);
        let shots: Vec<_> = (0..12).map(|step| whole(&page(step), scale)).collect();
        PARTS.set(page(0));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<_> = (1..12).map(|step| {
            let count = stand.change(&page(step));
            assert!(stand.pixels() == shots[step as usize], "step {step} at {scale}");
            count
        }).collect();
        assert!(counts[1..6].iter().all(|count| *count <= 40) && counts[6..] == [1; 5], "{counts:?}");
    }
}

#[test]
fn a_group_that_changes_leaves_the_other_groups() {
    let _guard = exclusive();
    let card = |at: usize, shown: f32, light: u32| -> Vec<Part> {
        let [x, y] = [8. + 40. * (at % 2) as f32, 8. + 30. * (at / 2) as f32];
        let mut parts = vec![Part::Block([x, y, 30., 22.], 4., 0x3a6ea5ff)];
        if shown > 0. {
            parts.extend([Part::GroupOpen([x, y, 30., 22.]), Part::Block([x + 2., y + 2., 14., 18.], 3., light), Part::Block([x + 10., y + 6., 16., 8.], 2., 0xffffffff), Part::GroupClose(shown)]);
        }
        parts
    };
    let page = |shown: [f32; 4], light: u32, all: f32| -> Vec<Part> {
        let mut parts = grid(60);
        parts.push(Part::GroupOpen([0., 0., 110., 80.]));
        for (at, shown) in shown.into_iter().enumerate() {
            parts.extend(card(at, shown, if at == 1 { light } else { 0xff9500ff }));
            parts.extend(grid(60));
        }
        parts.push(Part::GroupClose(all));
        parts.extend(grid(60));
        parts
    };
    let steps = [
        ([0.5; 4], 0x34c759ff, 0.9),
        ([0.5; 4], 0xff3b30ff, 0.9),
        ([0.5, 0.7, 0.5, 0.5], 0xff3b30ff, 0.9),
        ([0.5, 0.7, 0., 0.5], 0xff3b30ff, 0.9),
        ([0.5, 0.7, 0.4, 0.5], 0xff3b30ff, 0.9),
        ([0.5, 0., 0.4, 0.5], 0xff3b30ff, 0.9),
        ([0.5, 0.2, 0.4, 0.5], 0x34c759ff, 0.9),
    ];
    for scale in [1., 1.25, 1.5] {
        let shots: Vec<_> = steps.iter().map(|&(shown, light, all)| whole(&page(shown, light, all), scale)).collect();
        PARTS.set(page([0.5; 4], 0x0a84ffff, 0.9));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<_> = steps.iter().zip(&shots).enumerate().map(|(step, (&(shown, light, all), shot))| {
            let count = stand.change(&page(shown, light, all));
            assert!(stand.pixels() == *shot, "step {step} at {scale}");
            count
        }).collect();
        println!("groups at {scale}: {counts:?} of {}", page([0.5; 4], 0, 0.9).len());
        assert!(counts[1..].iter().all(|count| *count <= 40), "{counts:?}");
        let last = page([0.5, 0.2, 0.4, 0.5], 0x34c759ff, 0.4);
        let shot = whole(&last, scale);
        PARTS.set(page([0.5; 4], 0x0a84ffff, 0.9));
        let mut stand = Stand::new(Content::Parts, scale);
        stand.change(&page([0.5, 0.2, 0.4, 0.5], 0x34c759ff, 0.9));
        stand.change(&last);
        assert!(stand.pixels() == shot, "the outer group at {scale}");
    }
}

#[test]
fn a_menu_that_opens_and_closes_paints_only_itself() {
    let _guard = exclusive();
    let below = grid(300);
    let menu = |[x, y]: [f32; 2], shown: f32| {
        let mut parts = vec![Part::GroupOpen([x - 4., y - 4., 48., 52. * shown]), Part::Shadow([x, y, 40., 44. * shown], 0x00000080), Part::Frost([x, y, 40., 44. * shown], 4., 1.), Part::Block([x, y, 40., 44. * shown], 4., 0x203040c0)];
        parts.extend((0..24).map(|row| Part::Block([x + 3., y + 3. + row as f32 * 1.7, 30., 1.], 0., 0xffffffff - row * 0x0a0000)));
        parts
    };
    let scene = |outer: f32, inner: f32| {
        let mut parts = below.clone();
        if outer > 0. {
            parts.extend(menu([20., 20.], outer));
            if inner > 0. {
                parts.extend(menu([50., 30.], inner));
                parts.push(Part::GroupClose(inner));
            }
            parts.push(Part::GroupClose(outer));
            parts.push(Part::Line([90., 70., 20., 9.], 0xff3b30ff));
        }
        parts
    };
    let opens = [0.2, 0.5, 0.8, 1.];
    let steps: Vec<(f32, f32)> = opens.map(|shown| (shown, 0.)).into_iter()
        .chain(opens.map(|shown| (1., shown)))
        .chain([0.927, 0.498, 0.07, 0.].map(|shown| (1., shown)))
        .chain([0.996, 0.843, 0.192, 0.].map(|shown| (shown, 0.)))
        .collect();
    for scale in [1., 1.25, 1.5] {
        let shots: Vec<_> = steps.iter().map(|&(outer, inner)| whole(&scene(outer, inner), scale)).collect();
        PARTS.set(scene(0., 0.));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<_> = steps.iter().zip(&shots).map(|(&(outer, inner), shot)| {
            let count = stand.change(&scene(outer, inner));
            assert!(stand.pixels() == *shot, "{outer} {inner} at {scale}");
            count
        }).collect();
        assert!(counts.iter().all(|count| *count <= 140) && counts.last() == Some(&0), "{counts:?}");
    }
}

#[test]
fn a_scrolled_list_beside_kept_parts_keeps_its_ready_lines() {
    let _guard = exclusive();
    let beside: Vec<Part> = (0..56).map(|at| Part::Block([at as f32 * 2., 2., 1., 5.], 0., 0x3390ec80)).collect();
    let rows: Vec<_> = (0..12).map(|row| (row % WORDS.len(), 10.3, 1., 0)).collect();
    let parts = |down: f32| [&beside[..], &list(&rows, down)].concat();
    for scale in [1., 1.5, 2.] {
        let steps = [12., 13., 14.5, 11.25, 10., 9.5];
        let shots = steps.map(|down| whole(&parts(down), scale));
        PARTS.set(parts(steps[0]));
        let mut stand = Stand::new(Content::Parts, scale);
        let mut ready = 0;
        for (step, down) in steps.into_iter().enumerate().skip(1) {
            let before = text::prepared_lines();
            let count = stand.change(&parts(down));
            assert!(stand.pixels() == shots[step], "step {step} at {scale}");
            if step > 2 {
                assert!(count <= 26, "{count} in step {step} at {scale}");
                ready += usize::from(text::prepared_lines() == before);
            }
        }
        assert!(ready >= 2, "{ready} at {scale}");
    }
}

fn lines_in_the_third_step(page: &dyn Fn(f32) -> Vec<Part>, scale: f32) -> usize {
    let shots = [0., 1., 2., 3.].map(|by| whole(&page(by), scale));
    PARTS.set(page(0.));
    let mut stand = Stand::new(Content::Parts, scale);
    let mut lines = 0;
    for step in 1..4 {
        let before = text::prepared_lines();
        stand.change(&page(step as f32));
        lines = text::prepared_lines() - before;
        assert!(stand.pixels() == shots[step], "step {step} at {scale}");
    }
    lines
}

#[test]
fn a_scrolled_list_with_an_effect_below_a_frosted_header_prepares_no_line_again() {
    let _guard = exclusive();
    let rows: Vec<_> = (0..12).map(|row| (row % WORDS.len(), 10.3, 1., 0)).collect();
    let effects: [&dyn Fn(f32) -> Vec<Part>; 3] = [
        &|y| vec![Part::FadeOpen, Part::Block([60., y, 30., 8.], 2., 0x34c759ff), Part::Block([66., y + 2., 30., 8.], 2., 0xff3b30ff), Part::FadeClose(0.5)],
        &|y| vec![Part::Mixed([60., y, 30., 8.], 0xff8080ff)],
        &|y| vec![Part::BlurOpen, Part::Block([60., y, 30., 8.], 2., 0x34c759ff), Part::BlurClose(1.5)],
    ];
    for (kind, effect) in effects.iter().enumerate() {
        let page = |by: f32| {
            let mut parts = [grid(30), list(&rows, 12. - by)].concat();
            let middle = parts.len() - 6;
            parts.splice(middle..middle, effect(45. - by));
            parts.extend([Part::Frost([0., 0., 120., 12.], 0., 1.), Part::Block([0., 0., 120., 12.], 0., 0xffffff30), Part::Text(0, [6., 9., 1.], 1., 0)]);
            parts
        };
        for scale in [1., 1.25, 2.] {
            assert_eq!(lines_in_the_third_step(&page, scale), 0, "effect {kind} at {scale}");
        }
    }
}

#[test]
fn a_scrolled_list_beside_a_moving_sidebar_row_prepares_no_line_again() {
    let _guard = exclusive();
    let rows: Vec<_> = (0..12).map(|row| (row % WORDS.len(), 10.3, 1., 0)).collect();
    let page = |by: f32| {
        let row = [Part::Block([2., 40. + by, 20., 8.], 2., 0x3390ecff), Part::Text(1, [3., 46. + by, 1.], 1., 0)];
        [&grid(40)[..], &row, &grid(40), &list(&rows, 12. - by)].concat()
    };
    for scale in [1., 1.25, 2.] {
        assert_eq!(lines_in_the_third_step(&page, scale), 0, "at {scale}");
    }
}

fn beside_a_moving_part() -> [Vec<Part>; 2] {
    let still = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., 28. + (at / 10) as f32 * 9., 8., 7.], 2., 0x3390ec80));
    let bare: Vec<Part> = std::iter::once(Part::Moving(10., 8.)).chain(still).collect();
    let shown = [&bare[..], &[Part::Block([96., 70., 2., 14.], 0., 0xff0000ff)]].concat();
    [bare, shown]
}

#[test]
fn a_blinking_block_beside_a_moving_part_paints_only_both() {
    let _guard = exclusive();
    WAIT.set(Some(EVERY));
    let blinks = beside_a_moving_part();
    let shots = [0, 1].map(|step| blinks.each_ref().map(|parts| whole_at(parts, 1., 10. + f64::from(step) * EVERY)));
    PARTS.set(blinks[0].clone());
    let mut stand = Stand::new(Content::Parts, 1.);
    let mut counts = Vec::new();
    for (step, shots) in shots.iter().enumerate() {
        let staged = stand.painted().0;
        stand.pass(10. + step as f64 * EVERY);
        assert!(stand.painted().0 == staged && stand.pixels() == shots[0], "step {step}");
        for shown in [1, 0, 1, 0] {
            counts.push(stand.change(&blinks[shown]));
            assert!(stand.pixels() == shots[shown], "step {step}, block {shown}");
        }
    }
    assert!(counts[1..].iter().all(|count| *count < 10), "{counts:?}");
    WAIT.set(None);
}

#[test]
fn a_part_that_starts_to_move_in_kept_items_is_not_kept_with_them() {
    let _guard = exclusive();
    let [bare, shown] = beside_a_moving_part();
    PARTS.set(bare.clone());
    let mut stand = Stand::new(Content::Parts, 1.);
    let counts = [&shown, &bare].map(|parts| stand.change(parts));
    assert!(counts[1] < 10, "{counts:?}");
    WAIT.set(Some(EVERY));
    stand.change(&shown);
    let staged = stand.painted().0;
    stand.pass(moment(1));
    assert_eq!(stand.painted().0, staged);
    let pixels = stand.pixels();
    drop(stand);
    assert!(pixels == whole_at(&shown, 1., moment(1)));
    WAIT.set(None);
}

#[cfg(feature = "capture")]
#[test]
fn another_pointer_over_the_same_page_paints_nothing() {
    use crate::desktop::pointer::{loom_cursor_ask, loom_cursor_release};
    let _guard = exclusive();
    let still: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let [left, right] = [30., 70.].map(|x| [&still[..], &[Part::Block([x, 30., 2., 14.], 0., 0xff0000ff)]].concat());
    PARTS.set(still.clone());
    let mut stand = Stand::new(Content::Parts, 1.);
    let shape = |stand: &mut Stand| stand.cx.update(|cx| cx.debug_state()["windows"][0]["cursor_style"].as_str().unwrap_or_default().to_owned());
    let over = |stand: &mut Stand, parts: &[Part]| {
        let (pixels, frames) = (stand.pixels(), stand.painted().1);
        for (kind, name) in [(1, "PointingHand"), (2, "IBeam"), (1, "PointingHand"), (3, "ResizeLeftRight")] {
            loom_cursor_ask(kind);
            assert_eq!((stand.change(parts), shape(stand).as_str()), (0, name));
        }
        loom_cursor_release();
        assert_eq!((stand.change(parts), shape(stand).as_str()), (0, "Arrow"));
        assert!(stand.pixels() == pixels && stand.painted().1 == frames);
    };
    over(&mut stand, &still);
    assert!(stand.change(&left) > 0);
    over(&mut stand, &left);
    loom_cursor_ask(2);
    assert!(stand.change(&right) > 0 && shape(&mut stand) == "IBeam");
    assert!(stand.pixels() == whole(&right, 1.));
    loom_cursor_release();
}

#[test]
fn a_light_that_moves_over_a_turned_picture_paints_only_its_place() {
    let _guard = exclusive();
    let still: Vec<Part> = (0..60).map(|at| Part::Block([(at % 10) as f32 * 11., (at / 10) as f32 * 12., 9., 9.], 2., 0x3390ec80)).collect();
    let page = |step: u32| [&still[..40], &[Part::Turned([30., 30., 20., 20.], 45., step * 0x30 << 24 | 0x80ff80c0)], &still[40..]].concat();
    for scale in [1., 2.] {
        let shots: Vec<_> = (0..5).map(|step| whole(&page(step), scale)).collect();
        assert!(shots.windows(2).all(|pair| pair[0] != pair[1]));
        PARTS.set(page(0));
        let mut stand = Stand::new(Content::Parts, scale);
        let counts: Vec<usize> = (1..5).map(|step| {
            let count = stand.change(&page(step as u32));
            assert!(stand.pixels() == shots[step], "step {step} at {scale}");
            count
        }).collect();
        assert!(counts[0] > 60 && counts[1..].iter().all(|count| *count <= 2), "{counts:?} at {scale}");
    }
}

#[test]
fn a_page_over_a_wallpaper_leaves_the_wallpaper_out_of_each_wheel_step() {
    let _guard = exclusive();
    let chat: Vec<Part> = std::iter::once(Part::Frost([0., 0., 120., 90.], 0., 1.))
        .chain((0..40).map(|at| Part::Block([(at % 8) as f32 * 14., (at / 8) as f32 * 16., 12., 12.], 2., 0x3390ecff)))
        .collect();
    let page = |width: f32, cover: u32, by: f32, bar: u32| -> Vec<Part> {
        let rows = (0..30).map(|row| Part::Block([6., by + row as f32 * 8., 50., 6.], 1., 0x44aa_00ff | (row * 7) << 8));
        let over = [Part::Block([0., 0., width, 90.], 0., 0x1018_2000 | cover)].into_iter().chain(rows).chain([Part::Block([58., 4., 2., 20.], 1., 0xffff_ff00 | bar)]);
        chat.iter().cloned().chain(over).collect()
    };
    for (width, most_when_covered) in [(120., 33), (60., 33)] {
        let wheel = (1..5).map(|step| (page(width, 0xff, step as f32 * -5., 0xa0), most_when_covered));
        let bar = [0x80, 0x60, 0x40, 0x20].map(|bar| (page(width, 0xff, -20., bar), 2));
        let back = [(chat.clone(), chat.len() + 2), (page(width, 0x20, 0., 0xa0), 34)];
        // The first step of the fade is a change in a new place and cuts the piece that holds the cover.
        let fade = [(0x40, 14), (0x60, 2), (0x80, 2), (0xa0, 2), (0xc0, 2)].map(|(cover, most)| (page(width, cover, 0., 0xa0), most));
        let full = [(page(width, 0xff, 0., 0xa0), 33)];
        let steps: Vec<_> = wheel.chain(bar).chain(back).chain(fade).chain(full).collect();
        for scale in [1., 2.] {
            let shots: Vec<_> = steps.iter().map(|(parts, _)| whole(parts, scale)).collect();
            PARTS.set(chat[..chat.len() - 1].to_vec());
            let mut stand = Stand::new(Content::Parts, scale);
            stand.change(&chat);
            stand.change(&page(width, 0xff, 0., 0xa0));
            for (at, (parts, most)) in steps.iter().enumerate() {
                let count = stand.change(parts);
                assert!(count <= *most, "{count} drawings in step {at}, {width} wide at {scale}");
                assert!(stand.pixels() == shots[at], "step {at}, {width} wide at {scale}");
            }
        }
    }
}

#[test]
fn a_turning_part_leaves_the_pictures_of_its_page_and_none_of_its_own() {
    let _guard = exclusive();
    let photo = Photo::new("ground", 12, 9);
    WAIT.set(Some(EVERY));
    for look in [Look::Plain, Look::Blurred, Look::Faded, Look::Turned, Look::Shaded] {
        LOOK.set(look);
        let mut stand = settled(&[Part::Rounded([0., 0., 120., 90.])], 1., &photo);
        let wall = [Part::Picture(PICTURE.get(), [0., 0., 120., 90.]), Part::Pattern([0., 0., 120., 90.], false)];
        let page = |width| [&wall[..], &[Part::Moving(40., 40.), Part::Block([60., 60., width, 8.], 0., 0xff0000ff)]].concat();
        media::enlarged::tests::want(true);
        stand.change(&wall);
        let fresh = held_pictures();
        (0..10).for_each(|_| stand.repaint());
        let still = held_pictures();
        assert!(!still.is_empty() && still.iter().all(|picture| !fresh.contains(picture)), "{look:?}: {fresh:?}, {still:?}");
        stand.change(&page(20.));
        let staged = STAGED.get();
        let mut most = [0; 32];
        for step in 1..=1000 {
            stand.pass(moment(step));
            let things = cached_things();
            if step <= 20 {
                most = std::array::from_fn(|cache| most[cache].max(things[cache]));
            }
            assert!(things.iter().zip(&most).all(|(now, most)| now <= most), "{look:?}, step {step}: {things:?}, {most:?}");
        }
        assert!(most.iter().all(|&most| most < 6), "{look:?}: {most:?}");
        assert_eq!(STAGED.get(), staged, "{look:?}");
        let shown = stand.pixels();
        stand.repaint();
        assert!(stand.pixels() == shown, "{look:?}: a step shows something else than a whole frame");
        stand.change(&page(24.));
        let now = held_pictures();
        assert!(still.iter().all(|picture| now.contains(picture)), "{look:?}: the wallpaper was built again, {still:?}, {now:?}");
    }
    (LOOK.set(Look::Plain), WAIT.set(None));
}
const SPIN: &str = "4c4f4f4d040001000000000000011500020a0003500b000350000000000700";
const TWO_SPIN: &str = "4c4f4f4d040004000923323038303230666607236666336233300a746f704c656164696e670000000000041500020a0003500b00035000110004110005010a0003180b0003502c00031c00150005120005020a0003500b0003502c0003142d00030c0002000102000503030001020300000700";
const HALF_SPIN: &str = "4c4f4f4d04000300092332303830323066660a746f704c656164696e67000000000003110003110005010a00033c0b00033c001500020a0003500b0003500002000202000502160004000000000000e03f0200010200000700";
const ROUND_SPIN: &str = "4c4f4f4d04000300092332303830323066660a746f704c656164696e67000000000003110003110005010a0003500b000350001500020a0003500b00035000020003020005021300031c2a00020200010200000700";
const CORNER_SPIN: &str = "4c4f4f4d040002000a746f704c656164696e670000000000021500020a0003500b00035000020003020005010a000390030b0003c80101000100000700";
const ROWS_SPIN: &str = "4c4f4f4d04000200092332303830323066660000000101020100061500020a0003280b00032800110003110005010a00033c0b000320000100010b0003300200011000022700061403000302030403060308030a030c030e03100312031403160318031a031c031e032003220324032628010001020000010100030001030c00020a0003a0010b00037801040500000700";
const GLASS_SPIN: &str = "4c4f4f4d060005000663656e746572086d6174657269616c0672616469757305676c617373010202030000000000021500020a00033c0b00033c00020004020005010a0003780b00035057000800050403280100010000070000";
const MIXED_SPIN: &str = "4c4f4f4d04000300092332303830323066660a746f704c656164696e670000000000051500020a0003500b00035000110003110005010a00033c0b00033c001500020a0003500b0003500002000302000502160004000000000000e03f2c000314020102020001020005020200030400000700";

#[derive(Clone, Copy, Debug)]
struct Page {
    open: fn(&str, f64, u8) -> u64,
    document: &'static str,
    at: [f32; 4],
    radius: f64,
    back: u32,
    is_dark: bool,
    is_late: bool,
    is_behind: bool,
}

const PAGE: Page = Page { open: super::tests::open_page_with, document: SPIN, at: [0., 0., 1., 1.], radius: 0., back: 0, is_dark: false, is_late: false, is_behind: false };

thread_local! {
    static SPINS: Cell<Option<(u64, Page)>> = const { Cell::new(None) };
    static ADVANCED: Cell<u32> = const { Cell::new(0) };
    static SCROLL: Cell<i64> = const { Cell::new(0) };
}

extern "C" fn draw_page(_: f32, _: f32, scale: f32, time: f64) {
    STAGED.set(STAGED.get() + 1);
    loom_quad(0., 0., 120., 90., 0., 0., 0., 0., 0x1c2733ff, 0., 0);
    block(4., 4., 60., 40., 0x3390ecff);
    let Some((page, Page { at: [x, y, zoom, opacity], radius, back, is_late, .. })) = SPINS.get() else { return };
    if !is_late {
        ADVANCED.set(ADVANCED.get() + 1);
        let tick = [b"LPI0".as_slice(), &time.to_le_bytes()].concat();
        assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
    }
    let distance = SCROLL.take();
    if distance != 0 {
        scroll_page(page, scale.into(), time, distance);
    }
    loom_host_page_begin();
    let [left, top, right, bottom] = [x, y, x + 200. * zoom, y + 100. * zoom].map(|v| f64::from(v * scale));
    assert!(radius == 0. || loom_host_page_clip(left, top, right, bottom, radius, radius, radius, radius, false));
    assert!(loom_host_page_place(page, 200., 100., scale, x, y, zoom, opacity.into(), false, back, c"".into(), 0., 0., 0, 0, 0, None).success);
}

fn scroll_page(page: u64, scale: f64, time: f64, distance: i64) {
    let list = |count: u32| [vec![6], count.to_le_bytes().to_vec()].concat();
    let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
    let numbers = [200., 100., time, scale, scale].map(|n: f64| [vec![4], n.to_le_bytes().to_vec()].concat()).concat();
    let at = loom_bridge::with_page_snapshot(page, |s| s.session.instances().iter().position(|i| i.kind == loom_render::Kind::Scroll as u8)).flatten().unwrap();
    let packet = [b"LPI1".to_vec(), list(4), list(8), numbers, int(0), vec![0], int(0), list(0), list(0), list(1), list(2), int(at as i64), int(distance)].concat();
    assert_eq!(loom_bridge::loom_page_advance(page, packet.as_ptr(), packet.len()).state, 0);
}

struct PageStand(Stand);

impl PageStand {
    fn new(page: Page, scale: f32) -> Self {
        SPINS.set(Some(((page.open)(page.document, scale.into(), u8::from(page.is_dark) | if page.is_behind { 64 } else { 0 }), page)));
        Self(Stand::of(draw_page, scale))
    }

    fn change(&self, change: impl FnOnce(&mut Page)) {
        let (id, mut page) = SPINS.get().unwrap();
        change(&mut page);
        SPINS.set(Some((id, page)));
    }
}

impl Drop for PageStand {
    fn drop(&mut self) {
        forget();
        assert!(loom_bridge::loom_bridge_free(SPINS.take().unwrap().0));
    }
}

const LOOP: &str = "4c4f4f4d0600060005656d6f6a6904746578740d6672616d65733a6b3a6c6f6f7001780723666630303030010201020000000000010300037d000601080005030504190003201200050500000000070000";

fn emoji_tick(stand: &mut PageStand, tick: u32) {
    display_tick(stand, 10. + f64::from(tick) / 90.);
}

fn display_tick(stand: &mut PageStand, time: f64) { play_tick(&mut stand.0, time) }

fn play_tick(stand: &mut Stand, time: f64) {
    let before = TEST_TIME.replace(Some(time)).unwrap();
    stand.cx.advance_clock(Duration::from_secs_f64(time - before + 0.002));
    stand.cx.run_until_parked();
    stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
}

const INLINE: &str = "4c4f4f4d0600060005656d6f6a6904746578740d696e6c696e653a6b3a6c6f6f7001780723666630303030010201020000000000010300037d000601080005030504190003201200050500000000070000";

fn open_emoji(document: &str, scale: f64, flags: u8) -> u64 {
    let int = [vec![3], vec![0; 8]].concat();
    let sizes = [200., 16., 18.].map(|n: f64| [vec![4], n.to_le_bytes().to_vec()].concat()).concat();
    let text = [vec![6, 1, 0, 0, 0, 6, 8, 0, 0, 0], int.clone(), int.clone(), vec![5, 1, 0, 0, 0, b'x'], int, sizes, vec![2]].concat();
    super::tests::open_configured_page(document, 2, &super::tests::measured_config(scale, flags, text))
}

#[test]
fn inline_answers_change_only_the_texture_for_a_hundred_frames_at_rest_and_in_a_fling() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    use runtime_render::{loom_host_page_inline_media, loom_host_page_inline_reply};
    thread_local! {
        static HANDLE: Cell<u32> = const { Cell::new(0) };
        static SLOT: Cell<[f64; 4]> = const { Cell::new([0.; 4]) };
        static REQUESTS: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn answer(_: u64, _: u32, index: u32, _: u32, _: char_p::Raw, x: f64, y: f64, w: f64, h: f64, _: bool) {
        if HANDLE.get() == 0 {
            HANDLE.set(media::loom_image_create());
            upload(0);
        }
        REQUESTS.set(REQUESTS.get() + 1);
        SLOT.set([x, y, w, h]);
        loom_host_page_inline_reply(index, HANDLE.get(), x, y, w, h);
    }
    let _guard = exclusive();
    fn upload(tick: u32) {
        let pixels = [(tick % 2) as u8 * 200, 30, 220 - tick as u8, 255].repeat(16);
        assert!(media::loom_image_push_rows(HANDLE.get(), 4, 4, 16, Some(pixels.as_slice().into())));
    }
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 105., edges, 1., FlingCurve::Exponential).unwrap();
    let page = Page { document: INLINE, open: open_emoji, at: [0., 20., 1., 0.75], ..PAGE };
    loom_host_page_inline_media(Some(answer));
    for moving in [false, true] {
        HANDLE.set(0);
        let mut stand = PageStand::new(page, 1.);
        let handle = HANDLE.get();
        let start = stand.0.painted();
        let asked = REQUESTS.get();
        assert!(asked > 0);
        let [x, y, w, h] = SLOT.get();
        assert!(!loom_host_page_inline_reply(1, handle, x, y, w, h));
        assert!(!loom_host_page_inline_reply(0, handle, x, y, w + 1., h));
        assert!(!loom_host_page_inline_reply(0, handle, x + 1., y, w, h));
        for repeat in 0..3 {
            if repeat == 2 { upload(0); }
            assert!(loom_host_page_inline_reply(0, handle, x, y, w, h));
            stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
            stand.0.tick(RequestFrameOptions::default());
            assert_eq!(stand.0.painted(), start, "same image reply {repeat}");
        }
        if moving {
            let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
            assert!(release_scroll(ScrollBand {
                generation: 7, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
            }));
        }
        let mut frames = Vec::new();
        for tick in 1..=100 {
            upload(tick);
            assert!(loom_host_page_inline_reply(0, handle, x, y, w, h), "frame {tick}, moving {moving}");
            stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
            emoji_tick(&mut stand, tick);
            if moving { assert_eq!(scroll_sample(7), Some(motion.sample(10. + f64::from(tick) / 90.))); }
            frames.push(stand.0.pixels());
        }
        assert_eq!(REQUESTS.get(), asked);
        assert_eq!(stand.0.painted(), (start.0, start.1 + 100));
        assert_eq!(frames.windows(2).filter(|p| p[0] != p[1]).count(), 99, "moving {moving}, slot {:?}", SLOT.get());
        assert!(media::loom_image_push_rows(handle, 2, 2, 8, Some([255; 16].as_slice().into())));
        assert!(!loom_host_page_inline_reply(0, handle, x, y, w, h));
        drop(stand);
        HANDLE.set(0);
        let mut whole = PageStand::new(page, 1.);
        for (tick, actual) in (1..=100).zip(frames) {
            upload(tick);
            let time = 10. + f64::from(tick) / 90.;
            TEST_TIME.set(Some(time));
            if moving { whole.change(|p| p.at[1] = page.at[1] - motion.sample(time).position as f32); }
            whole.0.repaint();
            let expected = whole.0.pixels();
            assert!(actual == expected, "frame {tick}, moving {moving}, {} differing bytes", actual.iter().zip(expected).filter(|(a,b)| **a != *b).count());
        }
    }
    loom_host_page_inline_media(None);
}

#[test]
fn collecting_moving_rows_never_requests_a_second_placement() {
    let _guard = exclusive();
    extern "C" fn place(_: f32, _: f32, _: f32, _: f64) {
        STAGED.set(STAGED.get() + 1);
        block(0., 0., 20., 20., 0x206040ff);
        if !PENDING.with_borrow(|p| p.placing_rows) { return; }
        for reason in [51, 67, 71, 73, 74, 75, 108, 109, 110, 129, 130, 131, 132, 133, 139, 140, 287, 302] {
            redraw_from_host(reason);
            panes::loom_host_redraw_window(panes::current(), Default::default(), reason);
        }
    }
    let mut stand = Stand::of(place, 1.);
    let before = STAGED.get();
    for tick in 1..=100 {
        let time = 10. + f64::from(tick) / 90.;
        TEST_TIME.set(Some(time));
        stand.cx.update_window(stand.window, |_, window, cx| {
            loom_host_drawing();
            restage_at(window, cx, Some(time));
        }).unwrap();
        assert!(PENDING.with_borrow(|p| !p.placing_rows && !p.drawing && !p.feedback && !p.updates && !p.redraw && !p.redraw_alone));
    }
    assert_eq!(STAGED.get() - before, 100);
    redraw_from_host(67);
    assert!(PENDING.with_borrow(|p| p.redraw));
}

#[test]
fn newly_decoded_media_is_visible_on_the_very_next_refresh() {
    use media::frame_pictures::{answer_frames, loom_frames_never_key};
    let _guard = exclusive();
    let mut stand = PageStand::new(Page { document: LOOP, open: open_emoji, ..PAGE }, 1.);
    loom_frames_never_key(SPINS.get().unwrap().0, true, false, false);
    answer_frames(2, 10);
    stand.0.repaint();
    let before = stand.0.pixels();
    let stages = STAGED.get();
    loom_host_drawing();
    collecting_rows(true, || answer_frames(2, 10));
    assert!(PENDING.with_borrow(|p| p.redraw));
    stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
    emoji_tick(&mut stand, 1);
    let after = stand.0.pixels();
    assert_eq!(STAGED.get() - stages, 1);
    assert!(after != before);
    stand.0.repaint();
    assert!(stand.0.pixels() == after);
    loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
}

#[test]
fn a_cold_loop_takes_its_first_picture_on_the_next_turn_and_ignores_retired_answers() {
    use media::frame_pictures::*;
    let _guard = exclusive();
    let page = Page { document: LOOP, open: |doc, scale, flags| {
        let id = open_emoji(&doc.replace("6b3a6c6f6f70", "7a3a6c6f6f70"), scale, flags);
        loom_frames_never_key(id, true, false, false);
        id
    }, ..PAGE };
    let mut stand = PageStand::new(page, 1.);
    let before = stand.0.pixels();
    let start = stand.0.painted();
    let mut key = [0u8; 16];
    let ask = loom_frames_take_ask(key.as_mut_slice().into());
    assert_eq!(ask.kind, 1);
    loom_frames_opened(key[..ask.key_length as usize].into(), 16, 16, 2, 10, false);
    stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
    emoji_tick(&mut stand, 1);
    let ask = loom_frames_take_ask(key.as_mut_slice().into());
    assert_eq!((ask.kind, ask.count), (2, 2));
    let mut pixels = vec![255u8; (ask.width * ask.height * 8) as usize];
    pixels[0] = 0;
    assert!(loom_frames_deliver(ask, ask.width * 4, pixels.as_slice().into()));
    stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
    emoji_tick(&mut stand, 2);
    assert_eq!(stand.0.painted().0, start.0);
    let green = stand.0.pixels();
    assert!(before != green);
    stand.0.repaint();
    assert!(stand.0.pixels() == green);
    loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    drop(stand);
    loom_host_drawing();
    loom_frames_failed(ask.request);
    loom_frames_open_failed(b"retired".as_slice().into());
    assert!(!loom_frames_deliver(ask, ask.width * 4, pixels.as_slice().into()));
    assert!(!PENDING.with_borrow(|p| p.redraw || p.updates || p.inline));
}

#[test]
fn decoded_batches_reach_the_fling_without_reentering_the_page() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    use media::frame_pictures::{loom_frames_take_ask, loom_frames_deliver, loom_frames_opened, loom_frames_never_key};
    let _guard = exclusive();
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 105., edges, 1., FlingCurve::Exponential).unwrap();
    let answer = |slow| {
        let mut key = [0u8; 16];
        let ask = loop {
            let ask = loom_frames_take_ask(key.as_mut_slice().into());
            if ask.kind != 3 { break ask; }
        };
        match ask.kind {
            1 => loom_frames_opened(key[..ask.key_length as usize].into(), 16, 16, if slow { 90 } else { 60 }, 30, false),
            2 => {
                let mut pixels = Vec::new();
                for at in 0..ask.count {
                    let index = if slow && ask.first == 0 { 0 } else { ask.first + at * ask.step };
                    let colour = [(index * 4) as u8, 255, 0, 255];
                    pixels.extend(colour.repeat(ask.width as usize * ask.height as usize));
                }
                assert!(loom_frames_deliver(ask, ask.width * 4, pixels.as_slice().into()));
            }
            _ => (),
        }
        ask.kind == 2
    };
    let time = |tick: u32| 10.003 + f64::from(tick) / 90.;
    let prepare = |key, is_dark, slow| {
        let page = Page { document: key, open: |key, scale, flags| {
            let mode = if matches!(key, "69" | "6a" | "6b" | "6c") { "6f6e6365" } else { "6c6f6f70" };
            let id = open_emoji(&LOOP.replace("6b3a6c6f6f70", &format!("{key}3a{mode}")), scale, flags);
            loom_frames_never_key(id, true, false, false);
            id
        }, is_dark, at: [0., 20., 1., 1.], ..PAGE };
        let mut stand = PageStand::new(page, 1.);
        assert!(!answer(slow));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        display_tick(&mut stand, 10.001);
        assert!(answer(slow));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        display_tick(&mut stand, 10.002);
        if slow { stand.0.repaint(); }
        stand
    };
    for (actual, reference, dark, slow) in [
        ("61", "62", false, false), ("63", "64", true, false),
        ("65", "66", false, true), ("67", "68", true, true),
        ("69", "6a", false, true), ("6b", "6c", true, true),
    ] {
        let mut stand = prepare(actual, dark, slow);
        let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
        assert!(release_scroll(ScrollBand {
            generation: 7, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
        }));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        let start = stand.0.painted();
        let builds = ADVANCED.get();
        let mut frames = Vec::new();
        let mut deliveries = 0;
        for tick in 1..=100 {
            if (!slow || tick % 16 == 0) && answer(slow) {
                deliveries += 1;
                stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
            }
            display_tick(&mut stand, time(tick));
            frames.push(stand.0.pixels());
        }
        let end = stand.0.painted();
        assert_eq!(end, (start.0, start.1 + 100));
        assert_eq!(ADVANCED.get(), builds);
        if slow { assert!(deliveries >= 5); } else { assert_eq!(deliveries, 8); }
        assert_eq!(scroll_sample(7), Some(motion.sample(time(100))));
        loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
        drop(stand);
        let mut whole = prepare(reference, dark, slow);
        for (tick, actual) in (1..=100).zip(frames) {
            if !slow || tick % 16 == 0 { answer(slow); }
            TEST_TIME.set(Some(time(tick)));
            whole.change(|p| p.at[1] = 20. - motion.sample(time(tick)).position as f32);
            whole.0.repaint();
            let differs = actual.iter().zip(whole.0.pixels()).filter(|(a, b)| **a != *b).count();
            assert_eq!(differs, 0, "tick {tick}, reference {reference}");
        }
        loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    }
}

#[test]
fn three_copies_of_one_emoji_in_a_fling_turn_together_without_advancing_the_page() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    use media::frame_pictures::{answer_frames, loom_frames_never_key};
    let _guard = exclusive();
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 105., edges, 1., FlingCurve::Exponential).unwrap();
    let time = |tick: u32| 10.001 + f64::from(tick) / 90.;
    let prepare = |is_dark, reference| {
        let key = match (is_dark, reference) {
            (false, false) => "61", (false, true) => "62",
            (true, false) => "63", (true, true) => "64",
        };
        let page = Page {
            document: key, open: |key, scale, flags| {
                let doc = LOOP.replace("6b3a6c6f6f70", &format!("{key}3a6c6f6f70"));
                let doc = doc.replace("000601080005030504", "000603080005030504080005030504080005030504");
                let config = super::tests::text_page_config(scale, flags, "xxx", &[(0, 200., 48., 18.)]);
                super::tests::open_configured_page(&doc, 2, &config)
            },
            at: [0., 20., 1., 1.], is_dark, ..PAGE
        };
        let mut stand = PageStand::new(page, 1.);
        loom_frames_never_key(SPINS.get().unwrap().0, true, false, false);
        stand.0.repaint();
        for _ in 0..3 {
            answer_frames(2, 10);
            stand.0.repaint();
        }
        stand
    };
    for dark in [false, true] {
        let mut stand = prepare(dark, false);
        assert!(!loom_host_page_pace().is_finite());
        let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
        assert!(release_scroll(ScrollBand {
            generation: 7, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
        }));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        let start = stand.0.painted();
        let pages = ADVANCED.get();
        let mut frames = Vec::new();
        for tick in 1..=100 {
            display_tick(&mut stand, time(tick));
            frames.push(stand.0.pixels());
        }
        assert_eq!(stand.0.painted(), (start.0, start.1 + 100));
        assert_eq!(ADVANCED.get(), pages);
        assert!(frames[0] != frames[99]);
        loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
        drop(stand);
        let mut whole = prepare(dark, true);
        for (tick, actual) in (1..=100).zip(frames) {
            TEST_TIME.set(Some(time(tick)));
            whole.change(|p| p.at[1] = 20. - motion.sample(time(tick)).position as f32);
            whole.0.repaint();
            let expected = whole.0.pixels();
            let differs = actual.iter().zip(expected).filter(|(a, b)| **a != *b).count();
            assert_eq!(differs, 0, "tick {tick}, dark {dark}");
        }
        loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    }
}

#[test]
fn a_finite_picture_in_a_fling_matches_a_fresh_page_on_every_display_tick() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    use media::frame_pictures::{answer_frames, loom_frames_never_key};
    let _guard = exclusive();
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 105., edges, 1., FlingCurve::Exponential).unwrap();
    let time = |tick: u32| 10.001 + f64::from(tick) / 90.;
    let prepare = |is_dark| {
        let page = Page {
            document: LOOP, open: |doc, scale, flags| open_emoji(&doc.replace("6b3a6c6f6f70", "663a6f6e6365"), scale, flags),
            at: [0., 20., 1., 1.], is_dark, ..PAGE
        };
        let mut stand = PageStand::new(page, 1.);
        loom_frames_never_key(SPINS.get().unwrap().0, true, false, false);
        stand.0.repaint();
        for _ in 0..3 {
            answer_frames(60, 30);
            stand.0.repaint();
        }
        stand
    };
    for dark in [false, true] {
        let mut stand = prepare(dark);
        let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
        assert!(release_scroll(ScrollBand {
            generation: 7, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
        }));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        let start = stand.0.painted();
        let mut frames = Vec::new();
        for tick in 1..=100 {
            display_tick(&mut stand, time(tick));
            frames.push(stand.0.pixels());
        }
        assert_eq!(stand.0.painted(), (start.0, start.1 + 100));
        assert!(frames[0] != frames[99]);
        loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
        drop(stand);
        let mut whole = prepare(dark);
        for (tick, actual) in (1..=100).zip(frames) {
            TEST_TIME.set(Some(time(tick)));
            whole.change(|p| p.at[1] = 20. - motion.sample(time(tick)).position as f32);
            whole.0.repaint();
            let expected = whole.0.pixels();
            let differs = actual.iter().zip(expected).filter(|(a, b)| **a != *b).count();
            assert_eq!(differs, 0, "tick {tick}, dark {dark}");
        }
        loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    }
}

fn emoji_page() -> PageStand {
    let mut stand = PageStand::new(Page { document: LOOP, open: open_emoji, ..PAGE }, 1.);
    media::frame_pictures::loom_frames_never_key(SPINS.get().unwrap().0, true, false, false);
    stand.0.repaint();
    for _ in 0..3 {
        media::frame_pictures::answer_two_frames();
        stand.0.repaint();
    }
    stand
}

#[test]
fn an_offscreen_page_with_an_animated_emoji_leaves_the_window_asleep() {
    let _guard = exclusive();
    let mut stand = emoji_page();
    assert!(loom_host_page_pace().is_finite() || next_look().is_some() || next_turn().is_some());
    stand.change(|page| page.at[0] = -240.);
    stand.0.repaint();
    let start = stand.0.painted();
    for tick in 1..=90 { emoji_tick(&mut stand, tick); }
    media::frame_pictures::loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    assert_eq!(stand.0.painted(), start);
}

#[test]
fn a_resident_emoji_loop_repaints_only_its_picture() {
    let _guard = exclusive();
    let mut stand = emoji_page();
    let before = stand.0.pixels();
    let start = stand.0.painted();
    let mut changed = 0;
    for tick in 1..=90 {
        emoji_tick(&mut stand, tick);
        if tick == 12 {
            let after = stand.0.pixels();
            changed = before.chunks_exact(4).zip(after.chunks_exact(4)).filter(|(old, new)| old != new).count();
        }
    }
    media::frame_pictures::loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    assert!((1..=400).contains(&changed), "{changed} pixels, {:?} to {:?}", start, stand.0.painted());
    assert_eq!(stand.0.painted(), (start.0, start.1 + 10));
}

thread_local! {
    static HOSTED: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
}

extern "C" fn draw_hosted(_: f32, _: f32, scale: f32, time: f64) {
    let [root, list] = HOSTED.get();
    STAGED.set(STAGED.get() + 1);
    loom_quad(0., 0., 120., 90., 0., 0., 0., 0., 0x1c2733ff, 0., 0);
    let tick = [b"LPI0".as_slice(), &time.to_le_bytes()].concat();
    for page in [root, list] {
        assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
    }
    let distance = SCROLL.take();
    if distance != 0 {
        scroll_page(list, scale.into(), time, distance);
    }
    loom_host_page_begin();
    assert!(loom_host_page_child(c"list".into(), list, 0, false));
    assert!(loom_host_page_place(root, 200., 100., scale, 0., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0, None).success);
}

fn play_hosted(list: &str, check: impl FnOnce(&mut Stand)) {
    play_hosted_at(list, 10, check);
}

fn play_hosted_at(list: &str, rate: u32, check: impl FnOnce(&mut Stand)) {
    let _guard = exclusive();
    let pages = [r#"Media("list").frame(width: 200, height: 100)"#, list].map(|source| {
        use loom_compiler::{Options, Trust, libraries::Libraries};
        let options = Options { trust: Trust::App, prelude: None, libraries: &Libraries::standard(), resolver: None, source_id: None, lints: false, pixels: false };
        let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let config = super::tests::page_config(1., 0, &[]);
        let page = loom_bridge::loom_page_open(document.as_ptr(), document.len(), 2, config.as_ptr(), config.len());
        assert_eq!(page.state, 0, "{source}");
        media::frame_pictures::loom_frames_never_key(page.id, true, false, false);
        page.id
    });
    HOSTED.set(pages);
    let mut stand = Stand::of(draw_hosted, 1.);
    for _ in 0..4 {
        stand.repaint();
        media::frame_pictures::answer_frames(2, rate);
    }
    check(&mut stand);
    drop(stand);
    for page in HOSTED.take() {
        media::frame_pictures::loom_frames_never_key(page, false, false, false);
        assert!(loom_bridge::loom_bridge_free(page));
    }
}

fn scroll_hosted(stand: &mut Stand, distance: i64) {
    SCROLL.set(distance);
    for _ in 0..4 {
        stand.repaint();
        media::frame_pictures::answer_two_frames();
    }
}

fn paints_in_a_second(stand: &mut Stand, first: u32) -> (u32, u32) {
    let start = stand.painted();
    for tick in first..first + 90 { play_tick(stand, 10. + f64::from(tick) / 90.); }
    let end = stand.painted();
    (end.0 - start.0, end.1 - start.1)
}

#[test]
fn a_loop_in_a_hosted_list_repaints_only_its_picture_and_sleeps_out_of_view() {
    play_hosted(r##"ScrollView { VStack(spacing: 0, alignment: .leading) {
        Media("frames:k:loop").frame(width: 16, height: 16)
        Rect().fill("#3390ec").frame(width: 60, height: 400)
    } }.fillWidth().fillHeight()"##, |stand| {
        let before = stand.pixels();
        for tick in 1..=12 { play_tick(stand, 10. + f64::from(tick) / 90.); }
        let after = stand.pixels();
        assert_eq!(before.chunks_exact(4).zip(after.chunks_exact(4)).filter(|(old, new)| old != new).count(), 16 * 16);
        let mut tick = 13;
        for (distance, paints) in [(0, 10), (20, 0), (280, 0), (-300, 10)] {
            scroll_hosted(stand, distance);
            paints_in_a_second(stand, tick);
            paints_in_a_second(stand, tick + 90);
            assert_eq!(paints_in_a_second(stand, tick + 180), (0, paints), "after {distance}");
            tick += 270;
        }
    });
}

#[test]
fn a_hosted_list_with_still_pictures_asks_for_nothing_for_thirty_seconds() {
    play_hosted(r##"ScrollView { VStack(spacing: 0) {
        Media("frames:k:still").frame(width: 16, height: 16)
        Rect().fill("#3390ec").frame(width: 60, height: 400)
    } }.fillWidth().fillHeight()"##, |stand| {
        let before = stand.pixels();
        for second in 0..30 {
            assert_eq!(paints_in_a_second(stand, 1 + second * 90), (0, 0));
            assert_eq!((next_turn(), next_look(), PACED.get(), LINKED.get()), (None, None, None, None));
            assert!(AWAITED.get().is_none());
        }
        scroll_hosted(stand, 20);
        assert!(stand.pixels() != before);
    });
}

#[test]
fn a_late_sample_of_the_same_picture_sleeps_until_the_next_change() {
    play_hosted_at(r#"Media("frames:k:loop").frame(width: 16, height: 16)"#, 30, |stand| {
        let before = stand.painted();
        let frame = stand.pixels();
        play_tick(stand, 10. + 6. / 90.);
        assert_eq!(stand.painted(), before);
        assert_eq!(stand.pixels(), frame);
        assert_eq!(paints_in_a_second(stand, 7), (0, 30));
    });
}

#[test]
fn a_still_copy_does_not_join_an_emoji_loop() {
    play_hosted(r#"VStack(spacing: 0) {
        Media("frames:k:still").frame(width: 16, height: 16)
        Media("frames:k:loop").frame(width: 16, height: 16)
    }"#, |stand| {
        let before = stand.pixels();
        for tick in 1..=12 { play_tick(stand, 10. + f64::from(tick) / 90.); }
        let after = stand.pixels();
        assert_eq!(before.chunks_exact(4).zip(after.chunks_exact(4)).filter(|(old, new)| old != new).count(), 16 * 16);
    });
}

#[test]
fn two_badges_that_start_and_stop_together_keep_the_host_asleep() {
    for background in ["#ffffff", "#101820"] {
        let list = format!(r#"VStack(spacing: 0) {{
            Media("frames:k:once:count=2:end=first:rate=30:tint").frame(width: 16, height: 16)
            Media("frames:k:once:count=2:end=first:rate=30:tint").frame(width: 16, height: 16)
        }}.fillWidth().fillHeight().background("{background}")"#);
        let mut reference = Vec::new();
        play_hosted(&list, |stand| {
            for tick in [1, 10, 19, 28, 37, 50] {
                TEST_TIME.set(Some(10. + f64::from(tick) / 90.));
                stand.repaint();
                reference.push(stand.pixels());
            }
        });
        assert!(reference[0] != reference[1] && reference[0] == reference[4]);
        play_hosted(&list, |stand| {
            let start = stand.painted();
            let mut samples = reference.iter();
            for tick in 1..=90 {
                play_tick(stand, 10. + f64::from(tick) / 90.);
                if matches!(tick, 1 | 10 | 19 | 28 | 37 | 50) {
                    assert!(samples.next().unwrap() == &stand.pixels(), "tick {tick}");
                }
            }
            assert_eq!(stand.painted(), (start.0, start.1 + 4));
        });
    }
}

#[test]
fn a_loading_ring_over_a_photo_turns_without_building_the_page() {
    a_ring_turns_alone(r##"RadialProgress("fetching", progress: 0.3).background("#00000099").color("#ffffff")"##);
}

#[test]
fn a_ring_cut_out_of_its_disc_turns_without_building_the_page() {
    a_ring_turns_alone(r##"RadialProgress("fetching", progress: 0.3, cutout: true).background("#ffffff").color("#ffffff")"##);
    a_ring_turns_alone(r##"RadialProgress("fetching", progress: 0.3, badge: [24, 19, 22, 22]).background("#ffffff").color("#3390ec")"##);
}

fn a_ring_turns_alone(ring: &str) {
    play_hosted(&format!(r##"ScrollView {{ VStack(spacing: 0, alignment: .leading) {{
        ZStack {{
            Rect().fill("#3390ec").frame(width: 120, height: 60)
            {ring}.frame(width: 40, height: 40)
        }}
        Rect().fill("#20c040").frame(width: 60, height: 400)
    }} }}.fillWidth().fillHeight()"##), |stand| {
        for tick in 1..=6 { play_tick(stand, 10. + f64::from(tick) / 45.); }
        let start = stand.painted();
        let mut last = stand.pixels();
        for tick in 7..=51 {
            play_tick(stand, 10. + f64::from(tick) / 45.);
            let pixels = stand.pixels();
            assert!(pixels != last, "tick {tick}");
            last = pixels;
        }
        assert_eq!(stand.painted(), (start.0, start.1 + 45));
        stand.repaint();
        assert!(stand.pixels() == last);
    });
}

#[test]
fn two_copies_of_one_emoji_share_the_picture_clock() {
    play_hosted(r##"ScrollView { VStack(spacing: 0, alignment: .leading) {
        Media("frames:k:loop").frame(width: 16, height: 16)
        Media("frames:k:loop").frame(width: 16, height: 16)
        Rect().fill("#3390ec").frame(width: 60, height: 400)
    } }.fillWidth().fillHeight()"##, |stand| {
        let before = stand.pixels();
        for tick in 1..=12 { play_tick(stand, 10. + f64::from(tick) / 90.); }
        let after = stand.pixels();
        assert_eq!(before.chunks_exact(4).zip(after.chunks_exact(4)).filter(|(old, new)| old != new).count(), 2 * 16 * 16);
        assert_eq!(paints_in_a_second(stand, 13), (0, 10));
    });
}

#[test]
fn a_loop_in_a_row_prepared_below_the_view_starts_when_it_comes_in() {
    play_hosted(r##"ScrollView { List(spacing: 0) { for i in range(200) key i {
        HStack { if i == 6 { Media("frames:k:loop").frame(width: 16, height: 16) } }.frame(width: 120, height: 20).background("#333333")
    } } }.frame(width: 120, height: 90)"##, |stand| {
        let shows_loop = |stand: &mut Stand| stand.pixels().chunks_exact(4).any(|pixel| pixel[0] == 255 || pixel[1] == 255);
        for (i, (distance, paints, is_in_view)) in [(0, 0, false), (14, 0, false), (20, 10, true)].into_iter().enumerate() {
            scroll_hosted(stand, distance);
            let tick = 270 * i as u32 + 1;
            paints_in_a_second(stand, tick);
            paints_in_a_second(stand, tick + 90);
            assert_eq!(paints_in_a_second(stand, tick + 180), (0, paints), "after {distance}");
            assert_eq!(shows_loop(stand), is_in_view, "after {distance}");
        }
    });
}

#[test]
fn stationary_strips_pause_offscreen_arcs_and_particles_until_they_return() {
    use loom_render::presentation::Motion;
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    let cut = r##"RadialProgress("fetching", progress: 0.3, cutout: true).background("#3390ec").frame(width: 40, height: 40)"##;
    for page in [Page { document: ARC, ..PAGE }, Page { document: SMALL_DOTS, ..PAGE }, Page { open: open_words, document: cut, ..PAGE }] {
        let mut stand = PageStand::new(page, 1.);
        for tick in 1..=90 { emoji_tick(&mut stand, tick); }
        let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
        let hold = |position| release_scroll(ScrollBand {
            generation: 7, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=180.,
            origin: 0., motion: Motion::hold(10., position).unwrap(),
        });
        assert!(next_turn().or_else(next_look).is_some());
        assert!(hold(160.));
        assert!(scroll_sample(7).unwrap().finished);
        assert_eq!((next_turn(), next_look()), (None, None));
        assert_eq!(paints_in_a_second(&mut stand.0, 91), (0, 0));
        assert!(hold(0.));
        assert!(next_turn().or_else(next_look).is_some_and(|at| at <= 12.));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        let before = stand.0.painted();
        emoji_tick(&mut stand, 181);
        assert_eq!(stand.0.painted(), (before.0, before.1 + 1));
        let revealed = stand.0.pixels();
        assert!(next_turn().or_else(next_look).is_some_and(|at| at > 12.));
        stand.0.repaint();
        assert!(stand.0.pixels() == revealed);
    }
}

#[test]
fn a_fling_that_takes_an_emoji_out_of_view_leaves_no_clock() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    let mut stand = emoji_page();
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 550., edges, 1., FlingCurve::Android).unwrap();
    let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
    assert!(release_scroll(ScrollBand {
        generation: 7, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
    }));
    stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
    for tick in 1..=180 { emoji_tick(&mut stand, tick); }
    assert!(scroll_sample(7).is_some_and(|sample| sample.finished && sample.position > 30.));
    assert_eq!(paints_in_a_second(&mut stand.0, 181), (0, 0));
    assert_eq!((next_turn(), next_look()), (None, None));
    media::frame_pictures::loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
}

#[test]
fn a_fling_next_to_an_emoji_keeps_both_clocks_on_the_screen() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    let mut stand = emoji_page();
    let start = stand.0.painted();
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 550., edges, 1., FlingCurve::Android).unwrap();
    assert!(release_scroll(ScrollBand {
        generation: 7, items: 1..2, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
    }));
    stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
    let mut colors = Vec::new();
    for tick in 1..=36 {
        emoji_tick(&mut stand, tick);
        assert_eq!(scroll_sample(7), Some(motion.sample(10. + f64::from(tick) / 90.)));
        if tick % 9 == 3 {
            let image = stand.0.pixels();
            colors.push(image.chunks_exact(4).filter(|p| p[1] == 255 && p[0] == 0 && p[2] == 0).count());
        }
    }
    media::frame_pictures::loom_frames_never_key(SPINS.get().unwrap().0, false, false, false);
    assert!(colors.windows(2).all(|pair| pair[0] != pair[1]), "{colors:?}");
    assert_eq!(stand.0.painted().0, start.0);
}

fn page_without_turns(page: Page, scale: f32, time: f64) -> Vec<u8> {
    REFUSES.set(true);
    let mut stand = PageStand::new(page, scale);
    for time in [time - EVERY, time] {
        TEST_TIME.set(Some(time));
        stand.0.repaint();
    }
    let pixels = stand.0.pixels();
    REFUSES.set(false);
    pixels
}

#[test]
fn a_spinner_of_a_rust_page_turns_and_the_page_is_built_once() {
    let _guard = exclusive();
    let mut stand = PageStand::new(PAGE, 2.);
    let (before, built) = (stand.0.painted(), ADVANCED.get());
    let mut last = stand.0.pixels();
    for step in 1..=10 {
        stand.0.pass(moment(step));
        let pixels = stand.0.pixels();
        assert!(pixels != last, "step {step}");
        last = pixels;
    }
    let after = stand.0.painted();
    assert_eq!((after.0 - before.0, ADVANCED.get() - built), (0, 0));
    assert!((10..=11).contains(&(after.1 - before.1)), "painted {} times", after.1 - before.1);
}

#[test]
fn a_spinner_resumes_over_the_current_page_after_an_update() {
    let _guard = exclusive();
    let mut stand = PageStand::new(PAGE, 2.);
    for step in 1..=6 {
        stand.0.pass(moment(step * 2 - 1));
        if step % 2 == 0 {
            stand.change(|page| page.back = 0x024060ff + step * 0x01000000);
        }
        loom_host_redraw();
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        stand.0.pass(moment(step * 2));
        let actual = stand.0.pixels();
        stand.0.repaint();
        assert!(stand.0.pixels() == actual, "step {step}");
    }
}

#[test]
fn a_spinner_of_a_rust_page_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    let pages = [
        (PAGE, 0),
        (Page { at: [10.3, 7.7, 1., 1.], ..PAGE }, 0),
        (Page { at: [-20., 3., 1.3, 0.5], back: 0x2040_60ff, ..PAGE }, 0),
        (Page { document: TWO_SPIN, ..PAGE }, 0),
        (Page { document: HALF_SPIN, ..PAGE }, 7),
        (Page { document: ROUND_SPIN, ..PAGE }, 7),
        (Page { document: GLASS_SPIN, ..PAGE }, 0),
        (Page { document: MIXED_SPIN, ..PAGE }, 7),
        (Page { radius: 25., back: 0x2040_60ff, ..PAGE }, 0),
        (Page { document: CORNER_SPIN, ..PAGE }, 0),
        (Page { document: CORNER_SPIN, radius: 50., ..PAGE }, 0),
        (Page { document: CORNER_SPIN, radius: 50., back: 0x2040_60ff, ..PAGE }, 0),
    ];
    for (at, scale) in [1., 1.25, 1.5, 2.].into_iter().enumerate() {
        for (page, most) in pages {
            let page = Page { is_dark: at % 2 == 1, radius: page.radius * f64::from(scale), ..page };
            let mut stand = PageStand::new(page, scale);
            let before = stand.0.painted().0;
            let shown: Vec<_> = (1..=7).map(|step| {
                stand.0.pass(moment(step));
                stand.0.pixels()
            }).collect();
            let staged = stand.0.painted().0 - before;
            drop(stand);
            assert!(shown.windows(2).all(|pair| pair[0] != pair[1]), "{page:?} at {scale} turns");
            for (step, shown) in (1..).zip(&shown) {
                assert!(page_without_turns(page, scale, moment(step)) == *shown, "{page:?} at {scale}, step {step}");
            }
            assert!(if most == 0 { staged == 0 } else { (most..=most + 1).contains(&staged) }, "{page:?} at {scale} staged {staged} times");
        }
    }
}

#[test]
fn a_spinner_of_a_rust_page_keeps_its_turn_over_a_pause() {
    let _guard = exclusive();
    let mut stand = PageStand::new(PAGE, 2.);
    let steps = [1, 2, 9, 40, 41, 2000];
    let mut shown = Vec::new();
    for (at, step) in steps.into_iter().enumerate() {
        stand.0.pass(moment(step));
        shown.push(stand.0.pixels());
        if at % 2 == 1 {
            stand.change(|page| page.is_late = at % 4 == 1);
            stand.0.repaint();
            assert!(stand.0.pixels() == shown[at], "again at step {step}");
            stand.change(|page| page.at[0] = 0.5);
            stand.0.repaint();
            stand.change(|page| page.at[0] = 0.);
            stand.0.repaint();
            assert!(stand.0.pixels() == shown[at], "drawn anew at step {step}");
        }
    }
    drop(stand);
    for (step, shown) in steps.into_iter().zip(shown) {
        assert!(page_without_turns(PAGE, 2., moment(step)) == shown, "step {step}");
    }
}

#[test]
fn a_spinner_of_a_rust_page_stands_still_in_a_window_behind_another() {
    let _guard = exclusive();
    let mut stand = PageStand::new(Page { is_behind: true, ..PAGE }, 2.);
    let (shown, before) = (stand.0.pixels(), stand.0.painted());
    (1..=30).for_each(|step| stand.0.pass(moment(step)));
    assert!(stand.0.pixels() == shown);
    assert_eq!(stand.0.painted(), before);
}

#[test]
fn a_spinner_of_a_rust_page_leaves_no_pictures_behind() {
    let _guard = exclusive();
    for page in [PAGE, Page { document: GLASS_SPIN, ..PAGE }, Page { document: MIXED_SPIN, ..PAGE }] {
        let mut stand = PageStand::new(page, 1.);
        (1..=30).for_each(|step| stand.0.pass(moment(step)));
        let kept = cached_held_pictures();
        (31..=1030).for_each(|step| stand.0.pass(moment(step)));
        assert!(cached_held_pictures() <= kept, "{page:?} kept {kept}, then {}", cached_held_pictures());
    }
}

#[test]
fn spinners_in_a_list_of_a_rust_page_turn_while_it_scrolls() {
    let _guard = exclusive();
    for scale in [1., 1.5, 2.] {
        let [turned, built] = [false, true].map(|refuses| {
            REFUSES.set(refuses);
            let mut stand = PageStand::new(Page { document: ROWS_SPIN, ..PAGE }, scale);
            let shown: Vec<_> = (1..=24).map(|step| {
                let distance = [0, 0, 5, 0, 31, 0, 0, -9][step as usize % 8];
                SCROLL.set(distance);
                let before = stand.0.painted().0;
                stand.0.pass(moment(step));
                if distance != 0 {
                    stand.0.repaint();
                }
                assert!(refuses || distance != 0 || stand.0.painted().0 == before, "step {step} at {scale}");
                SCROLL.set(0);
                stand.0.pixels()
            }).collect();
            REFUSES.set(false);
            shown
        });
        for (step, (turned, built)) in (1..).zip(turned.iter().zip(&built)) {
            assert!(turned == built, "step {step} at {scale}");
        }
        assert!(turned.windows(2).all(|pair| pair[0] != pair[1]));
    }
}

const ARC: &str = "4c4f4f4d0400030007236666636330300a746f704c656164696e6700000000000220000576000077000308120005010a0003500b000350000200030a000390030b0003c8010200050201000100000700";
const TWO_ARC: &str = "4c4f4f4d04000500092332303830323066660923663666336233383007236666636330300a746f704c656164696e67000000000005110001110005010020000776000077000308120005020a0003500b0003502c00049a999999999922402d00046666666666661240001500040a0003280b0003282c0003782d00031800200005120005030a00033c0b00033c2c0003602d000358000200010200050404000102030400000700";
const HALF_ARC: &str = "4c4f4f4d040004000923323038303230666607236666636330300a746f704c656164696e67000000000004110003110005010a0003780b0003780020000576000077000308120005020a0003500b0003500002000202000503160004000000000000e03f0200010200030a000390030b0003c8010200050301020300000700";
const ROUND_ARC: &str = "4c4f4f4d040004000923323038303230666607236666636330300a746f704c656164696e67000000000004110003110005010a0003500b0003500020000576000077000310120005020a0003500b0003500002000302000503130003242a00020200010200030a000390030b0003c8010200050301020300000700";
const WIDE_ARC: &str = "4c4f4f4d04000200072366666363303000000000000120000576000077000308120005010a0003500b000350000000000700";
const ROWS_ARC: &str = "4c4f4f4d04000300092332303830323066660723666663633030000000010102000006110003110005010a0003780b0003400020000576000077000306120005020a0003280b000328000200000200011000022700060e03000302030403060308030a030c030e03100312031403160318031a28010001020000010100030001030c00020a000390030b0003c80101040500000700";
const GLASS_ARC: &str = "4c4f4f4d0600060004746578740663656e746572086d6174657269616c05676c6173730a746f704c656164696e6701010300000000000320000576000077000306120005010a00033c0b00033c00020005020005020a0003780b0003501300032857000800050401000200030a000390030b0003c801020005050101020000070000";
const PILL_ARC: &str = "4c4f4f4d06000b0004746578740663656e74657206626f72646572046c6f6f6b086d6174657269616c0672616469757306736861646f770562616b656405676c6173730a746f704c656164696e670105030405060700000000000320000576000077000304120005010a0003280b00032800020005020005020a0003580b0003585700080002050805090310011300032c01000200030a000390030b0003c8010200050a0101020000070000";

const STARS: &str = "4c4f4f4d060012000962697274685261746506636f6c6f72730d656d697373696f6e52616e676505696d616765086c69666574696d65046d6f6465057363616c650a7363616c6552616e67650573686170650574696d65730876656c6f6369747909233333393966663030092333333939666639341769636f6e2e737461747573537461725061727469636c65077375726661636506636972636c650a746f704c656164696e67010b0102030405060708090a0b00000000000219000352000800030c0604050c050d050d050c03d005050e04000000000000f83f050f04333333333333c33f047b14ae47e17a943f05100604030004555555555555d53f04555555555555e53f0302049a9999999999b93f0a0003500b00035000020003020005110a000390030b0003c8010100010000070000";
const SMALL_DOTS: &str = "4c4f4f4d06000a0009626972746852617465086c69666574696d65046d6f64650573686170650473697a650876656c6f63697479077375726661636506636972636c650a746f704c656164696e67010601020304050600000000000219000352000800030c04000000000000f83f050705080310049a9999999999b93f0a0003500b00035000020001020005090100010000070000";
const DOTS: &str = "4c4f4f4d0600090009626972746852617465086c69666574696d65046d6f64650573686170650473697a650876656c6f63697479077375726661636506636972636c65010601020304050600000000000119000352000800030c04000000000000f83f05070508031003140a0003500b00035000000000070000";

#[test]
fn the_scroll_thumb_fades_then_stops_without_advancing_the_page() {
    let _guard = exclusive();
    let document = "4c4f4f4d0400030007233333363639390a746f704c656164696e67000000000003110003110005010a0003c0010b0003d804000c00020a0003c0010b0003a00101000200010200050201010200000700";
    for scale in [1., 2.] {
        for opacity in [1., 0.5] {
            let [(turned, count), (whole, reference)] = [false, true].map(|refuses| {
                REFUSES.set(refuses);
                let mut stand = PageStand::new(Page { document, at: [7., 3., 1., opacity], ..PAGE }, scale);
                SCROLL.set(20);
                stand.0.repaint();
                stand.0.pass(11.12);
                let fading = stand.0.pixels();
                SCROLL.set(25);
                stand.0.repaint();
                let before = ADVANCED.get();
                let shown = [11.62, 12.13, 12.20, 12.27, 12.34, 12.38, 12.48].map(|time| {
                    stand.0.pass(time);
                    stand.0.pixels()
                });
                assert!(fading != shown[0]);
                let after = stand.0.painted();
                stand.0.pass(13.);
                assert_eq!(stand.0.painted(), after);
                REFUSES.set(false);
                (shown, ADVANCED.get() - before)
            });
            assert!(turned.windows(2).all(|pair| pair[0] != pair[1]));
            assert!(turned == whole);
            assert!(reference >= 6);
            assert_eq!(count, if opacity == 1. { 0 } else { reference });
        }
    }
}

#[test]
fn a_spinner_turns_alone_while_a_scroll_thumb_in_a_rounded_clip_waits_to_fade() {
    let _guard = exclusive();
    let document = r##"ZStack(alignment: .topLeading) {
        VStack(spacing: 0) {
            ScrollView { Rect().fill("#333639").frame(width: 60, height: 600) }.frame(width: 60, height: 80)
        }.cornerRadius(16).clip()
        Spinner().color("#ffffff").frame(width: 40, height: 40).offset(x: 70)
    }.fillWidth().fillHeight()"##;
    for scale in [1., 2.] {
        let [(turned, frames), (whole, reference)] = [false, true].map(|refuses| {
            REFUSES.set(refuses);
            let mut stand = PageStand::new(Page { open: open_words, document, ..PAGE }, scale);
            SCROLL.set(20);
            stand.0.repaint();
            let shown = [10.2, 10.4, 10.6, 10.8, 11.05, 11.1, 11.15, 11.2, 11.25, 11.4, 11.6, 11.8].map(|time| {
                let before = STAGED.get();
                stand.0.pass(time);
                (stand.0.pixels(), STAGED.get() - before)
            });
            REFUSES.set(false);
            let (pixels, frames): (Vec<_>, Vec<_>) = shown.into_iter().unzip();
            (pixels, frames)
        });
        assert!(turned.windows(2).all(|pair| pair[0] != pair[1]));
        assert!(turned == whole);
        assert_eq!(reference, [1; 12]);
        assert_eq!(frames, [0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 0, 0]);
    }
}

#[test]
fn an_opaque_card_over_the_emitter_stops_particle_turns_until_it_leaves() {
    thread_local! { static CARD: Cell<f32> = const { Cell::new(0.) }; }
    extern "C" fn frame(w: f32, h: f32, scale: f32, time: f64) {
        draw_page(w, h, scale, time);
        for x in [0., 40. + CARD.get()] {
            loom_quad(x, 0., 40., 80., 0., 0., 0., 0., 0x1c2733ff, 0., 0);
        }
    }
    let _guard = exclusive();
    let page = Page { document: SMALL_DOTS, ..PAGE };
    SPINS.set(Some(((page.open)(page.document, 2., 0), page)));
    let mut stand = PageStand(Stand::of(frame, 2.));
    stand.0.pass(moment(1));
    stand.0.repaint();
    let before = stand.0.painted();
    for tick in 2..40 { stand.0.pass(moment(tick)); }
    assert_eq!(stand.0.painted(), before);
    CARD.set(20.);
    stand.0.repaint();
    for tick in 40..50 { stand.0.pass(moment(tick)); }
    assert!(stand.0.painted().1 > before.1 + 2);
    SHOWN.with_borrow(|shown| {
        let scene = &shown.as_ref().unwrap().scene;
        assert!(scene.keeps_overlays());
        assert!(scene.next_turn().or(scene.next_look()).is_some());
        surface::set_visible(false);
        assert!(scene.next_turn().or(scene.next_look()).is_none());
        surface::set_visible(true);
        assert!(scene.next_turn().or(scene.next_look()).is_some());
    });
    CARD.set(0.);
}

fn star_picture(enabled: bool) {
    use media::named_pictures::{HostPicture, loom_host_page_image_source};
    use safer_ffi::prelude::char_p;
    thread_local! { static STAR: RefCell<Option<runtime_render::resources::DecodedPicture>> = const { RefCell::new(None) }; }
    extern "C" fn image(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32) -> HostPicture {
        let id = STAR.with_borrow_mut(|image| {
            if let Some(id) = image.as_ref().and_then(|picture| picture.handle().ok()) { return id; }
            image.insert(runtime_render::resources::DecodedPicture::rgba(2, 2, &[255; 16]).unwrap()).handle().unwrap()
        });
        HostPicture { id, width: 40., height: 36., ..Default::default() }
    }

    if enabled {
        loom_host_page_image_source(Some(image));
    } else {
        loom_host_page_image_source(None);
        STAR.take();
    }
}

#[test]
fn one_looping_particle_layer_only_presents_its_own_steps() {
    let _guard = exclusive();
    extern "C" fn frame(w: f32, h: f32, scale: f32, time: f64) {
        draw_page(w, h, scale, time);
        redraw_from_host(73);
        panes::loom_host_redraw_window(panes::current(), Default::default(), 108);
    }
    for document in [SMALL_DOTS, STARS] {
        star_picture(document == STARS);
        let page = Page { document, ..PAGE };
        SPINS.set(Some(((page.open)(page.document, 2., 0), page)));
        let mut stand = PageStand(Stand::of(frame, 2.));
        for tick in 1..=30 { emoji_tick(&mut stand, tick); }
        let before = stand.0.painted();
        let mut due = 0;
        for tick in 31..=300 {
            let time = 10. + f64::from(tick) / 90.;
            let expected = SHOWN.with_borrow(|shown| {
                let scene = &shown.as_ref().unwrap().scene;
                assert!(scene.keeps_overlays());
                scene.turns_by(time)
            });
            due += u32::from(expected);
            let last = stand.0.painted();
            let items = stage::painted_items();
            emoji_tick(&mut stand, tick);
            assert_eq!(stand.0.painted().1 - last.1, u32::from(expected), "tick {tick}");
            assert!(stage::painted_items() - items <= 9);
        }
        let after = stand.0.painted();
        eprintln!("host={} presented={} due={due}", after.0-before.0, after.1-before.1);
        assert!(due > 1);
        assert_eq!(after.0, before.0);
        assert_eq!(after.1 - before.1, due);
        star_picture(false);
    }
}

#[test]
fn particle_steps_leave_the_rust_page_alone_and_match_full_frames() {
    let _guard = exclusive();
    for (document, textured) in [(STARS, true), (STARS, false), (DOTS, false), (SMALL_DOTS, false)] {
        star_picture(textured);
        for scale in [1., 2.] {
            for opacity in [1., 0.5] {
                let page = Page { document, at: [7.5, 3., 1., opacity], ..PAGE };
                let mut stand = PageStand::new(page, scale);
                let initial = ADVANCED.get();
                stand.0.pass(moment(1));
                if opacity == 1. { assert_eq!(ADVANCED.get(), initial); }
                let before = ADVANCED.get();
                let steps = [2, 6, 11, 24, 39, 49];
                let shown = steps.map(|step| {
                    stand.0.pass(moment(step));
                    stand.0.pixels()
                });
                let built = ADVANCED.get() - before;
                assert!(shown.windows(2).any(|pair| pair[0] != pair[1]));
                let separate = opacity == 1.;
                if separate { assert_eq!(built, 0); } else { assert_eq!(built, steps.len() as u32); }
                let mark = if (textured || document == SMALL_DOTS) && separate {
                    SHOWS_DAMAGE.set(true);
                    stand.0.pass(moment(55));
                    Some(stand.0.pixels())
                } else { None };
                drop(stand);
                for (step, image) in steps.into_iter().zip(&shown) {
                    assert!(page_without_turns(page, scale, moment(step)) == *image, "step {step}, scale {scale}, opacity {opacity}, textured {textured}");
                }
                if let Some(mark) = mark {
                    let plain = page_without_turns(page, scale, moment(55));
                    let ([x, y, right, bottom], color) = marked(&mark, &plain, 120 * scale as usize).unwrap();
                    assert_eq!(color, GREEN);
                    assert!(right - x < 60 * scale as usize && bottom - y < 60 * scale as usize, "{x} {y} {right} {bottom}");
                }
            }
        }
        star_picture(false);
    }
}

#[test]
fn particles_share_arc_frames_without_repainting_the_page() {
    let _guard = exclusive();
    for document in [STARS, SMALL_DOTS] {
        star_picture(document == STARS);
        check_arc_frames(document);
        star_picture(false);
    }
}

fn check_arc_frames(document: &'static str) {
    thread_local! { static PARTICLES: Cell<u64> = const { Cell::new(0) }; }
    extern "C" fn frame(w: f32, h: f32, scale: f32, time: f64) {
        draw_page(w, h, scale, time);
        redraw_from_host(73);
        panes::loom_host_redraw_window(panes::current(), Default::default(), 108);
        let page = PARTICLES.get();
        let tick = [b"LPI0".as_slice(), &time.to_le_bytes()].concat();
        assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
        assert!(loom_host_page_place(page, 200., 100., scale, 70., 0., 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0, None).success);
    }
    let page = Page { document: ARC, ..PAGE };
    PARTICLES.set((page.open)(document, 2., 0));
    SPINS.set(Some(((page.open)(page.document, 2., 0), page)));
    let mut stand = PageStand(Stand::of(frame, 2.));
    for tick in 1..=180 { emoji_tick(&mut stand, tick); }
    let mut start = 12.;
    for (hz, expected) in [(90, 90), (120, 120), (60, 120)] {
        REFRESH.set(1. / f64::from(hz));
        let before = stand.0.painted();
        let mut previous = stand.0.pixels();
        let deadline = || SHOWN.with_borrow(|shown| shown.as_ref().unwrap().scene.particle_due().unwrap());
        let mut due = deadline();
        let mut turns = 0;
        let mut particles = 0;
        let mut arcs = 0;
        for tick in 1..=2 * hz {
            let jitter = if hz == 90 && tick % 3 == 1 { 0.001 } else { 0. };
            let time = start + f64::from(tick) / f64::from(hz) + jitter;
            let arc_due = SHOWN.with_borrow(|shown| {
                let scene = &shown.as_ref().unwrap().scene;
                assert!(scene.keeps_overlays());
                scene.next_look().is_some_and(|due| due <= time)
            });
            let painted = stage::painted_items();
            let last = stand.0.painted();
            display_tick(&mut stand, time);
            assert_eq!(stand.0.painted().1 - last.1, u32::from(arc_due), "{hz} Hz tick {tick}");
            if deadline() != due {
                assert!(arc_due && due <= time && deadline() > time);
                turns += 1;
                due = deadline();
            }
            assert!(stage::painted_items() - painted <= 10);
            if arc_due {
                let current = stand.0.pixels();
                let mut rows = current.chunks_exact(240 * 4).zip(previous.chunks_exact(240 * 4));
                arcs += u32::from(rows.clone().any(|(a, b)| a[..120 * 4] != b[..120 * 4]));
                particles += u32::from(rows.any(|(a, b)| a[120 * 4..] != b[120 * 4..]));
                previous = current;
            }
        }
        assert_eq!(stand.0.painted(), (before.0, before.1 + expected));
        assert!(arcs >= expected - 2, "{hz} Hz drew {arcs} arcs");
        assert!((58..=61).contains(&turns), "{hz} Hz advanced particles {turns} times");
        assert!(particles > 0 && particles <= turns);
        if document == STARS { assert!((58..=61).contains(&particles), "{hz} Hz drew {particles} stars"); }
        start += 2.;
    }
    let before = stand.0.painted().1;
    stand.change(|page| page.at[0] = 9.);
    stand.0.cx.update_window(stand.0.window, |_, window, cx| restage(window, cx)).unwrap();
    display_tick(&mut stand, start + 0.001);
    assert_eq!(stand.0.painted().1, before + 1);
    drop(stand);
    assert!(loom_bridge::loom_bridge_free(PARTICLES.take()));
}

const ARC_STEPS: [u32; 8] = [2, 3, 20, 31, 62, 63, 64, 90];

fn arc_pages() -> [(Page, bool); 11] {
    let arc = Page { document: ARC, ..PAGE };
    [
        (arc, true),
        (Page { at: [10.3, 7.7, 1., 1.], ..arc }, true),
        (Page { at: [5., 3., 1.3, 0.5], back: 0x2040_60ff, ..arc }, true),
        (Page { document: TWO_ARC, ..arc }, true),
        (Page { document: HALF_ARC, ..arc }, false),
        (Page { document: ROUND_ARC, ..arc }, false),
        (Page { document: GLASS_ARC, ..arc }, true),
        (Page { document: PILL_ARC, ..arc }, true),
        (Page { radius: 25., back: 0x2040_60ff, ..arc }, true),
        (Page { document: WIDE_ARC, at: [-40., -55., 1., 1.], ..arc }, true),
        (Page { document: ROWS_ARC, ..arc }, true),
    ]
}

#[test]
fn an_arc_of_a_rust_page_runs_and_the_page_is_built_once() {
    let _guard = exclusive();
    let mut stand = PageStand::new(Page { document: ARC, ..PAGE }, 2.);
    stand.0.pass(moment(1));
    let before = (stand.0.painted().0, ADVANCED.get());
    let shown: Vec<_> = (2..=140).map(|step| {
        stand.0.pass(moment(step));
        stand.0.pixels()
    }).collect();
    assert!(shown.windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!((stand.0.painted().0, ADVANCED.get()), before);
}

#[test]
fn an_arc_of_a_rust_page_shows_what_a_whole_frame_shows() {
    let _guard = exclusive();
    for (at, scale) in [1., 1.25, 1.5, 2.].into_iter().enumerate() {
        for (page, is_alone) in arc_pages() {
            let page = Page { is_dark: at % 2 == 1, radius: page.radius * f64::from(scale), ..page };
            let mut stand = PageStand::new(page, scale);
            stand.0.pass(moment(1));
            let before = stand.0.painted().0;
            let shown = ARC_STEPS.map(|step| {
                stand.0.pass(moment(step));
                stand.0.pixels()
            });
            let staged = stand.0.painted().0 - before;
            drop(stand);
            for (step, shown) in ARC_STEPS.into_iter().zip(&shown) {
                assert!(page_without_turns(page, scale, moment(step)) == *shown, "{page:?} at {scale}, step {step}");
            }
            assert!(page.document == WIDE_ARC || shown.windows(2).all(|pair| pair[0] != pair[1]), "{page:?} at {scale} runs");
            assert!(if is_alone { staged == 0 } else { staged as usize >= ARC_STEPS.len() - 1 }, "{page:?} at {scale} staged {staged} times");
        }
    }
}

#[test]
fn an_arc_of_a_rust_page_keeps_its_place_over_a_pause_and_when_the_page_moves() {
    let _guard = exclusive();
    let arc = Page { document: ARC, ..PAGE };
    let mut stand = PageStand::new(arc, 2.);
    let steps = [2, 9, 31, 40, 70, 2010];
    for (at, step) in steps.into_iter().enumerate() {
        stand.0.pass(moment(step));
        let shown = stand.0.pixels();
        for is_late in [at % 2 == 0, at % 2 == 1] {
            stand.change(|page| (page.is_late, page.at[0]) = (is_late, 0.5));
            stand.0.repaint();
            assert!(stand.0.pixels() != shown, "moved at step {step}");
            stand.change(|page| page.at[0] = 0.);
            stand.0.repaint();
            assert!(stand.0.pixels() == shown, "back at step {step}");
        }
    }
}

#[test]
fn an_arc_of_a_rust_page_stands_still_in_a_window_behind_another() {
    let _guard = exclusive();
    let mut stand = PageStand::new(Page { document: ARC, is_behind: true, ..PAGE }, 2.);
    let (shown, before) = (stand.0.pixels(), stand.0.painted());
    (1..=30).for_each(|step| stand.0.pass(moment(step)));
    assert!(stand.0.pixels() == shown);
    assert_eq!(stand.0.painted(), before);
}

#[test]
fn an_arc_of_a_rust_page_stops_requesting_turns_while_the_surface_is_hidden() {
    let _guard = exclusive();
    let mut stand = PageStand::new(Page { document: ARC, ..PAGE }, 2.);
    stand.0.pass(moment(1));
    let scheduled = || SHOWN.with_borrow(|shown| {
        let scene = &shown.as_ref().unwrap().scene;
        scene.next_turn().or(scene.next_look())
    });
    let due = scheduled().unwrap();
    surface::set_visible(false);
    let hidden = scheduled();
    surface::set_visible(true);
    assert_eq!(hidden, None);
    assert_eq!(scheduled(), Some(due));
}

#[test]
fn an_arc_of_a_rust_page_sleeps_under_adjacent_cards_and_resumes_in_time() {
    let _guard = exclusive();
    thread_local! { static GAP: Cell<f32> = const { Cell::new(0.) }; }
    extern "C" fn frame(w: f32, h: f32, scale: f32, time: f64) {
        draw_page(w, h, scale, time);
        for (x, width) in [(0., 20. - GAP.get()), (20. + GAP.get(), 60.)] {
            loom_quad(x, 0., width, 80., 0., 0., 0., 0., 0x203040ff, 0., 0);
        }
    }
    for (scale, is_dark) in [(1., false), (1.5, true), (2., false), (2., true)] {
        GAP.set(0.);
        let page = Page { document: ARC, is_dark, ..PAGE };
        SPINS.set(Some(((page.open)(ARC, scale, u8::from(is_dark)), page)));
        let mut stand = PageStand(Stand::of(frame, scale as f32));
        stand.0.pass(moment(1));
        let covered = stand.0.pixels();
        let before = stand.0.painted();
        for step in 2..=101 { stand.0.pass(moment(step)); }
        assert!(stand.0.pixels() == covered);
        assert_eq!(stand.0.painted(), before);
        GAP.set(18.);
        stand.0.repaint();
        let revealed = stand.0.pixels();
        stand.0.pass(moment(102));
        let next = stand.0.pixels();
        assert!(next != revealed);
        stand.0.repaint();
        assert!(stand.0.pixels() == next);
    }
}

#[test]
fn an_arc_of_a_rust_page_leaves_no_pictures_behind() {
    let _guard = exclusive();
    for document in [ARC, GLASS_ARC, PILL_ARC, TWO_ARC] {
        let mut stand = PageStand::new(Page { document, ..PAGE }, 1.);
        (1..=130).for_each(|step| stand.0.pass(moment(step)));
        let kept = cached_held_pictures();
        (131..=1130).for_each(|step| stand.0.pass(moment(step)));
        assert!(cached_held_pictures() <= kept, "{document} kept {kept}, then {}", cached_held_pictures());
    }
}

#[test]
fn arcs_in_a_list_of_a_rust_page_run_while_it_scrolls() {
    let _guard = exclusive();
    for scale in [1., 1.5, 2.] {
        let [alone, built] = [false, true].map(|refuses| {
            REFUSES.set(refuses);
            let mut stand = PageStand::new(Page { document: ROWS_ARC, ..PAGE }, scale);
            let shown: Vec<_> = (1..=24).map(|step| {
                SCROLL.set([0, 0, 5, 0, 31, 0, 0, -9][step as usize % 8]);
                stand.0.pass(moment(step));
                stand.0.repaint();
                stand.0.pixels()
            }).collect();
            REFUSES.set(false);
            shown
        });
        assert!((0..24).all(|at| alone[at] == built[at]), "at {scale}");
        assert!(alone.windows(2).all(|pair| pair[0] != pair[1]));
    }
}

#[test]
fn narrowing_window_before_restage_does_not_stage_old_width() {
    let _guard = exclusive();
    thread_local! { static SEEN: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) }; }
    extern "C" fn record(w: f32, h: f32, _: f32, _: f64) {
        SEEN.with_borrow_mut(|v| v.push(w));
        loom_quad(0., 0., w, h, 0., 0., 0., 0., 0xffffffff, 0., 0);
        loom_quad(w - 20., 10., 20., 20., 0., 0., 0., 0., 0xff0000ff, 0., 0);
    }
    SEEN.with_borrow_mut(Vec::clear);
    let mut stand = Stand::of(record, 1.);
    assert_eq!(SEEN.with_borrow(|v| v.last().copied()), Some(120.));
    SEEN.with_borrow_mut(Vec::clear);
    stand.cx.platform().window(stand.window).unwrap().simulate_resize(size(px(80.), px(90.)));
    loom_host_redraw();
    stand.cx.update_window(stand.window, |_, window, cx| {
        settle(window, cx);
        STAGING.set(false);
        advance(window, cx);
        window.draw(cx).clear(cx);
    }).unwrap();
    let seen = SEEN.with_borrow(Vec::clone);
    assert_eq!(seen, vec![80.]);
    let pixels = stand.pixels();
    let at = (20 * 80 + 70) * 4;
    assert_eq!(&pixels[at..at + 4], &[0, 0, 255, 255]);
}

const CLOCK: &str = "4c4f4f4d06000c000468616e6401780179056375727665086475726174696f6e0672657065617408726f746174696f6e0573696e63650574696d6573066c696e6561720a746f704c656164696e6702020203060405060708090000000000030400071d0005010a0003160b0003162c0004000000000000e03f2d0004000000000000f83f5500080004000000000000e03f04000000000000e03f48000801050a030c020602030003d0050302060203000302000400071d0005010a0003180b0003182c0003002d0003025500080004000000000000e03f04000000000000e03f48000801050a0302020602030003d0050302060203000302000200050200050b0a00031c0b00031c2c000400000000002044402d00040000000000403440020001020000070000";
const SENDING: Page = Page { document: CLOCK, open: open_clock::<2>, ..PAGE };

fn open_clock<const TRUST: u32>(document: &str, scale: f64, flags: u8) -> u64 {
    let int = |n: i64| [vec![3], n.to_le_bytes().to_vec()].concat();
    let hand = [vec![6, 1, 0, 0, 0, 6, 4, 0, 0, 0], int(1), vec![5, 4, 0, 0, 0], b"hand".to_vec(), int(24), int(24)].concat();
    super::tests::open_configured_page(document, TRUST, &super::tests::measured_config(scale, flags, hand))
}

struct HandImage;

impl HandImage {
    fn install() -> Self {
        Self::with_background::<0>()
    }

    fn solid() -> Self {
        Self::with_background::<255>()
    }

    fn with_background<const BYTE: u8>() -> Self {
        extern "C" fn image<const BG: u8>(
            _: safer_ffi::prelude::char_p::Raw, _: safer_ffi::prelude::char_p::Raw,
            _: f64, _: f64, _: f64, _: u32,
        ) -> media::named_pictures::HostPicture {
            let mut pixels = [BG; 24 * 24 * 4];
            for y in 2..14 {
                let left = (y * 24 + 11) * 4;
                pixels[left..left + 8].fill(255);
            }
            let made = media::loom_image_derive(pixels.as_slice().into(), 24);
            media::named_pictures::HostPicture { id: made.id, ticket: made.ticket, width: 24., height: 24., ..Default::default() }
        }
        media::named_pictures::loom_host_page_image_source(Some(image::<BYTE>));
        Self
    }
}

impl Drop for HandImage {
    fn drop(&mut self) {
        REFUSES.set(false);
        media::named_pictures::loom_host_page_image_source(None);
    }
}

#[test]
fn both_hands_of_the_sending_clock_turn_without_advancing_the_page() {
    let _guard = exclusive();
    let _image = HandImage::install();
    let page = Page { at: [3.25, 1., 1., 1.], ..SENDING };
    let mut stand = PageStand::new(page, 2.);
    stand.0.pass(10.125);
    let before = (STAGED.get(), ADVANCED.get());
    let times = [10.25, 10.501, 10.9599, 11., 11.0401, 11.125, 12.125, 17.125];
    let frames = times.map(|t| {
        stand.0.pass(t);
        stand.0.pixels()
    });
    let calls = (STAGED.get() - before.0, ADVANCED.get() - before.1);
    drop(stand);
    assert!(frames[0] != frames[1], "the fast hand");
    assert!(frames[5] != frames[6], "the slow hand");
    assert!(frames[5] == frames[7], "the common period");
    for (time, shown) in times.into_iter().zip(frames) {
        assert!(page_without_turns(page, 2., time) == shown, "pair at {time}");
    }
    assert_eq!(calls, (0, 0), "page frames and advances");
}

#[test]
fn the_sending_clock_keeps_time_when_a_repaint_moves_and_resizes_the_page() {
    let _guard = exclusive();
    let _image = HandImage::install();
    let mut stand = PageStand::new(SENDING, 2.);
    stand.0.pass(10.125);
    let moments = [(10.25, 1.25), (10.501, 1.5), (10.9999, 1.25), (11., 1.5), (11.0001, 1.), (11.125, 1.25), (12., 1.3), (12.125, 0.7)];
    let frames = moments.map(|(time, zoom)| {
        let page = Page { at: [3.25, 1., zoom, 1.], ..SENDING };
        stand.change(|p| { p.is_late = true; p.at = page.at; });
        TEST_TIME.set(Some(time));
        stand.0.repaint();
        (page, stand.0.pixels())
    });
    drop(stand);
    for ((time, zoom), (page, shown)) in moments.into_iter().zip(frames) {
        assert!(page_without_turns(page, 2., time) == shown, "zoom {zoom} at {time}");
    }
}

#[test]
fn the_sending_clock_stays_quiet_with_reduced_motion_or_a_hidden_page() {
    let _guard = exclusive();
    let _image = HandImage::install();
    let reduced = Page { open: |d, s, flags| open_clock::<2>(d, s, flags | 4), ..SENDING };
    for page in [reduced, Page { is_behind: true, ..SENDING }] {
        let mut stand = PageStand::new(page, 1.);
        let shown = stand.0.pixels();
        let before = stand.0.painted();
        for step in 1..=30 {
            stand.0.pass(moment(step));
        }
        assert!(stand.0.pixels() == shown);
        assert_eq!(stand.0.painted(), before);
    }
}

#[test]
fn the_sending_clock_uncovers_the_background_as_a_picture_turns() {
    let _guard = exclusive();
    let _image = HandImage::solid();
    let page = Page {
        document: "4c4f4f4d06000b000468616e6401780179056375727665086475726174696f6e0672657065617408726f746174696f6e0573696e63650574696d6573066c696e65617202020203060405060708090000000000010400051d0005010a0003300b0003305500080004000000000000e03f04000000000000e03f48000801050a0302020602030003d005030206020300030200000000070000",
        at: [-65., -17.5, 1.25, 1.],
        ..SENDING
    };
    let mut stand = PageStand::new(page, 1.);
    stand.0.pass(10.125);
    stand.change(|p| p.is_late = true);
    TEST_TIME.set(Some(11.));
    stand.0.repaint();
    assert!(stand.0.pixels().iter().all(|&b| b == 255));
    stand.change(|p| p.is_late = false);
    stand.0.pass(11.125);
    let shown = stand.0.pixels();
    drop(stand);
    assert_ne!(&shown[..4], &[255; 4]);
    assert!(shown == page_without_turns(page, 1., 11.125));
}

#[test]
fn a_user_picture_still_obeys_the_limit_on_repeats() {
    let _guard = exclusive();
    let _image = HandImage::install();
    let mut stand = PageStand::new(Page { open: open_clock::<0>, ..SENDING }, 1.);
    stand.0.pass(moment(1));
    let before = ADVANCED.get();
    for step in 2..12 {
        stand.0.pass(moment(step));
    }
    assert!(ADVANCED.get() > before);
}

const BARS: &str = "4c4f4f4d06000d000665617365496e067363616c65590574696d6573086475726174696f6e067265706561740b6175746f726576657273650563757276650573696e63650723666666666666017801790a746f704c656164696e6701020a0b0000000301020105000316020100030a060206000c0003020003080b020003000003020b020200000200020005010004000000000000e03f0c07020304050607080003110007110005090a0003060b0003065500080004000000000000e03f03022c01012d000326480102001000022700060404ae47e17a14aed73f048fc2f5285c8fd23f04713d0ad7a370dd3f041f85eb51b81ed53f28010001000200030200050c0a0003500b0003500101020000070000";
const DISC_BARS: &str = "4c4f4f4d06000e000665617365496e067363616c65590574696d6573086475726174696f6e067265706561740b6175746f726576657273650563757276650573696e63650723666666666666017801790a746f704c656164696e67072331653462366501020a0b0000000301020105000316020100030a060206000c0003020003080b020003000003020b020200000200020005010004000000000000e03f0c07020304050607080003110007110005090a0003060b0003065500080004000000000000e03f03022c01012d000326480102001000022700060404ae47e17a14aed73f048fc2f5285c8fd23f04713d0ad7a370dd3f041f85eb51b81ed53f28010001000200060200050c0a0003500b0003501100050d130003282a00020101020000070000";
const ROUND_BARS: &str = "4c4f4f4d06000d000665617365496e067363616c65590574696d6573086475726174696f6e067265706561740b6175746f726576657273650563757276650573696e63650723666666666666017801790a746f704c656164696e6701020a0b0000000301020105000316020100030a060206000c0003020003080b020003000003020b020200000200020005010004000000000000e03f0c0702030405060708000311000811000509130004000000000000f83f0a0003060b0003065500080004000000000000e03f03022c01012d000326480102001000022700060404ae47e17a14aed73f048fc2f5285c8fd23f04713d0ad7a370dd3f041f85eb51b81ed53f28010001000200030200050c0a0003500b0003500101020000070000";
const THROWN_BARS: &str = "4c4f4f4d06000c00067363616c65590574696d6573086475726174696f6e067265706561740b6175746f726576657273650563757276650573696e63650723666666666666017801790a746f704c656164696e670102090a0000000301020105000316020100030a06020600100003020003080b020003000003020b020200000200020004333333333333d33f000400000000000004400004333333333333e33f000400000000000004400b040004000000000000e03f0c07010203040506070003110007110005080a0003060b0003065500080004000000000000e03f03022c01012d000326480102001000022700060404ae47e17a14aed73f048fc2f5285c8fd23f04713d0ad7a370dd3f041f85eb51b81ed53f28010001000200030200050b0a0003500b0003500101020000070000";
const SONG: Page = Page { document: BARS, open: open_clock::<2>, back: 0x203040ff, ..PAGE };

#[test]
fn the_bars_of_a_playing_song_move_without_advancing_the_page() {
    let _guard = exclusive();
    let times = [10.125, 10.25, 10.37, 10.501, 10.74, 11., 11.0401, 12.3, 17.125];
    let plain = [(1., 0.), (1.25, 0.), (1.5, 0.), (2., 0.), (1., 2.), (1.25, 2.), (2., 2.)].map(|(scale, radius)| (BARS, scale, radius));
    let disc = [1., 1.25, 1.5, 2.].map(|scale| (DISC_BARS, scale, 0.));
    for (document, scale, radius) in plain.into_iter().chain(disc) {
        let page = Page { document, at: [3.25, 1.5, 1., 1.], radius, ..SONG };
        let mut stand = PageStand::new(page, scale);
        stand.0.pass(10.05);
        let before = (STAGED.get(), ADVANCED.get());
        let frames = times.map(|t| {
            stand.0.pass(t);
            stand.0.pixels()
        });
        let calls = (STAGED.get() - before.0, ADVANCED.get() - before.1);
        drop(stand);
        assert!(frames.windows(2).all(|pair| pair[0] != pair[1]), "the bars move at {scale}");
        for (time, shown) in times.into_iter().zip(frames) {
            assert!(page_without_turns(page, scale, time) == shown, "{scale} {radius} at {time}");
        }
        assert_eq!(calls, (0, 0), "page frames and advances at {scale} {radius}");
    }
}

#[test]
fn the_bars_of_a_playing_song_keep_time_when_a_repaint_moves_the_page() {
    let _guard = exclusive();
    let mut stand = PageStand::new(SONG, 2.);
    stand.0.pass(10.125);
    let moments = [(10.25, 1.25), (10.501, 1.5), (11., 1.), (11.125, 1.3), (12.125, 0.7)];
    let frames = moments.map(|(time, zoom)| {
        let page = Page { at: [3.25, 1., zoom, 1.], ..SONG };
        stand.change(|p| { p.is_late = true; p.at = page.at; });
        TEST_TIME.set(Some(time));
        stand.0.repaint();
        (page, stand.0.pixels())
    });
    drop(stand);
    for ((time, zoom), (page, shown)) in moments.into_iter().zip(frames) {
        assert!(page_without_turns(page, 2., time) == shown, "zoom {zoom} at {time}");
    }
}

#[test]
fn the_bars_of_a_playing_song_rest_behind_a_card() {
    let _guard = exclusive();
    extern "C" fn covered(w: f32, h: f32, scale: f32, time: f64) {
        draw_page(w, h, scale, time);
        block(4., 0., 32., 34., 0x808080ff);
    }
    SPINS.set(Some(((SONG.open)(BARS, 1., 0), SONG)));
    let mut stand = PageStand(Stand::of(covered, 1.));
    stand.0.pass(moment(0));
    let shown = stand.0.pixels();
    let before = stand.0.painted();
    for step in 1..=30 {
        stand.0.pass(moment(step));
    }
    assert!(stand.0.pixels() == shown);
    assert_eq!(stand.0.painted(), before);
}

#[test]
fn the_bars_of_a_playing_song_keep_their_corners_and_are_cut_by_the_page() {
    let _guard = exclusive();
    for (document, radius) in [(ROUND_BARS, 0.), (BARS, 40.)] {
        for scale in [1., 1.5, 2.] {
            let page = Page { document, radius, ..SONG };
            let mut stand = PageStand::new(page, scale);
            stand.0.pass(10.05);
            let times = [10.125, 10.48, 11.2];
            let frames = times.map(|t| {
                stand.0.pass(t);
                stand.0.pixels()
            });
            drop(stand);
            assert!(frames.windows(2).all(|pair| pair[0] != pair[1]));
            for (time, shown) in times.into_iter().zip(frames) {
                assert!(page_without_turns(page, scale, time) == shown, "{scale} {radius} at {time}");
            }
        }
    }
}

#[test]
fn the_bars_of_a_playing_song_move_when_they_come_out_from_behind_a_card() {
    let _guard = exclusive();
    extern "C" fn covered<const TOP: u32>(w: f32, h: f32, scale: f32, time: f64) {
        draw_page(w, h, scale, time);
        block(-8., TOP as f32, 80., 60., 0x808080ff);
    }
    for (document, covered) in [(BARS, covered::<15> as extern "C" fn(f32, f32, f32, f64)), (THROWN_BARS, covered::<9>)] {
        let page = Page { document, ..SONG };
        SPINS.set(Some(((page.open)(document, 1., 0), page)));
        let mut stand = PageStand(Stand::of(covered, 1.));
        stand.0.pass(moment(0));
        let shown = stand.0.pixels();
        assert!((1..=60).any(|step| {
            stand.0.pass(moment(step));
            stand.0.pixels() != shown
        }));
    }
}

const TYPING: &str = "4c4f4f4d06000c00092332303830323066660723333463373539056375727665086475726174696f6e076f70616369747906726570656174057363616c650574696d6573066c696e656172092333346337353963300a746f704c656164696e670106030405060708000000000006110003110005010a00031c0b00033c00120006110005020a00030a0b00030a6900040000000000000440670004000000000000254048000800050904666666666666e63f060604000000000000f23f0418265305a392e83f04000000000000e83f04000000000000e83f0418265305a392e83f0486c954c1a8a4f13f020606030204b30c71ac8bdbe63f04666666666666e63f04666666666666e63f04b30c71ac8bdbe63f04e8d9acfa5c6def3f06060300047e8cb96b09f9d83f047ffb3a70ce88da3f04c139234a7b83e33f045f984c158c4ae43f0302001200061100050a0a00030a0b00030a6900040000000000002140670004000000000000254048000800050904666666666666e63f060804000000000000ee3f04b30c71ac8bdbf13f04d3bce3141dc9f13f04be9f1a2fdd24e83f04000000000000e83f04000000000000e83f049be61da7e848e83f040c93a9825149ed3f02060804333333333333eb3f044b598638d6c5ef3f047fd93d7958a8ef3f0432e6ae25e483e63f04666666666666e63f04666666666666e63f041b0de02d90a0e63f041b0de02d90a0ea3f06080300047e8cb96b09f9c83f047f6abc749318cc3f04c139234a7b83e33f045f984c158c4ae43f04e09c11a5bdc1e93f0461545227a089ea3f030200120006110005020a00030a0b00030a6900040000000000002d40670004000000000000254048000800050904666666666666e63f060604000000000000e83f04f46c567daeb6f13f0421b0726891edf13f04598638d6c56de83f04000000000000e83f04000000000000e83f02060604666666666666e63f04b459f5b9da8aef3f043480b74082e2ef3f04e78c28ed0dbee63f04666666666666e63f04666666666666e63f06060300047e8cb96b09f9d83f047ffb3a70ce88da3f04e09c11a5bdc1e93f0461545227a089ea3f0302000200030200050b0a0003340b000328030102030200010200050b020004050000070000";
const FAINT_TYPING: &str = "4c4f4f4d06000c00092332303830323066660723333463373539056375727665086475726174696f6e076f70616369747906726570656174057363616c650574696d6573066c696e656172092333346337353963300a746f704c656164696e670106030405060708000000000006110003110005010a00031c0b00033c00120006110005020a00030a0b00030a6900040000000000000440670004000000000000254048000800050904666666666666e63f060604000000000000f23f0418265305a392e83f04000000000000e83f04000000000000e83f0418265305a392e83f0486c954c1a8a4f13f020606030204b30c71ac8bdbe63f04666666666666e63f04666666666666e63f04b30c71ac8bdbe63f04e8d9acfa5c6def3f06060300047e8cb96b09f9d83f047ffb3a70ce88da3f04c139234a7b83e33f045f984c158c4ae43f0302001200061100050a0a00030a0b00030a6900040000000000002140670004000000000000254048000800050904666666666666e63f060804000000000000ee3f04b30c71ac8bdbf13f04d3bce3141dc9f13f04be9f1a2fdd24e83f04000000000000e83f04000000000000e83f049be61da7e848e83f040c93a9825149ed3f02060804333333333333eb3f044b598638d6c5ef3f047fd93d7958a8ef3f0432e6ae25e483e63f04666666666666e63f04666666666666e63f041b0de02d90a0e63f041b0de02d90a0ea3f06080300047e8cb96b09f9c83f047f6abc749318cc3f04c139234a7b83e33f045f984c158c4ae43f04e09c11a5bdc1e93f0461545227a089ea3f030200120006110005020a00030a0b00030a6900040000000000002d40670004000000000000254048000800050904666666666666e63f060604000000000000e83f04f46c567daeb6f13f0421b0726891edf13f04598638d6c56de83f04000000000000e83f04000000000000e83f02060604666666666666e63f04b459f5b9da8aef3f043480b74082e2ef3f04e78c28ed0dbee63f04666666666666e63f04666666666666e63f06060300047e8cb96b09f9d83f047ffb3a70ce88da3f04e09c11a5bdc1e93f0461545227a089ea3f0302000200040200050b0a0003340b000328160004000000000000e03f030102030200010200050b020004050000070000";

#[test]
fn typing_dots_move_without_advancing_the_page() {
    let _guard = exclusive();
    let times = [10.36, 10.44, 10.53, 10.58, 10.69, 10.81, 14.05, 17.43];
    let looks = [1., 1.25, 1.5, 2.].into_iter().flat_map(|scale| [0., 2.].map(|radius| (TYPING, scale, radius)));
    for (document, scale, radius) in looks.chain([(FAINT_TYPING, 1., 0.), (FAINT_TYPING, 2., 2.), (TYPING, 1.5, 40.)]) {
        let page = Page { document, at: [3.25, 1.5, 1., 1.], radius, ..SONG };
        let mut stand = PageStand::new(page, scale);
        stand.0.pass(10.32);
        let before = (STAGED.get(), ADVANCED.get());
        let frames = times.map(|t| {
            stand.0.pass(t);
            stand.0.pixels()
        });
        let calls = (STAGED.get() - before.0, ADVANCED.get() - before.1);
        drop(stand);
        assert!(frames.windows(2).all(|pair| pair[0] != pair[1]), "the dots move at {scale}");
        for (time, shown) in times.into_iter().zip(frames) {
            assert!(page_without_turns(page, scale, time) == shown, "{scale} {radius} at {time}");
        }
        assert_eq!(calls == (0, 0), document == TYPING && radius < 40., "{calls:?} page frames and advances at {scale} {radius}");
    }
}

#[test]
fn typing_dots_keep_time_when_a_repaint_moves_the_page() {
    let _guard = exclusive();
    let page = Page { document: TYPING, ..SONG };
    let mut stand = PageStand::new(page, 2.);
    stand.0.pass(10.11);
    let moments = [(10.19, 1.25), (10.32, 1.5), (10.44, 1.), (10.58, 1.3), (14.05, 0.7)];
    let frames = moments.map(|(time, zoom)| {
        let page = Page { at: [3.25, 1., zoom, 1.], ..page };
        stand.change(|p| { p.is_late = true; p.at = page.at; });
        TEST_TIME.set(Some(time));
        stand.0.repaint();
        (page, stand.0.pixels())
    });
    drop(stand);
    for ((time, zoom), (page, shown)) in moments.into_iter().zip(frames) {
        assert!(page_without_turns(page, 2., time) == shown, "zoom {zoom} at {time}");
    }
}

#[test]
fn typing_dots_rest_with_reduced_motion_and_in_a_window_behind_another() {
    let _guard = exclusive();
    let page = Page { document: TYPING, ..SONG };
    for page in [Page { open: |d, s, flags| open_clock::<2>(d, s, flags | 4), ..page }, Page { is_behind: true, ..page }] {
        let mut stand = PageStand::new(page, 1.);
        let (shown, before) = (stand.0.pixels(), stand.0.painted());
        (1..=30).for_each(|step| stand.0.pass(moment(step)));
        assert!(stand.0.pixels() == shown);
        assert_eq!(stand.0.painted(), before);
    }
}

#[test]
fn a_fast_fling_prepares_only_new_lines() {
    let _guard = exclusive();
    let list = |start: usize, slide: f32| {
        let mut parts = Vec::new();
        for row in 0..10 {
            for column in 0..4 {
                let at = (start + row) * 4 + column;
                let ink = 0x208090ff + (at as u32) * 0x10000;
                parts.push(Part::Text(at % WORDS.len(), [6. + column as f32 * 26., slide + row as f32 * 8., 0.6], 1., ink));
            }
        }
        parts
    };
    PARTS.set(list(0, 10.));
    let mut stand = Stand::new(Content::Parts, 2.);
    stand.change(&list(0, 11.));
    let ready = text::prepared_lines();
    let visible = list(4, 10.);
    stand.change(&visible);
    let built = text::prepared_lines() - ready;
    let shown = stand.pixels();
    drop(stand);
    assert!(shown == whole(&visible, 2.));
    assert_eq!(built, 16);
}

#[test]
fn one_release_presents_the_same_pixels_without_staging_another_page() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    let edges = Edges { furthest: 100., length: 66., bounces_at_start: true, bounces_at_end: true };
    let motion = Motion::fling(10., 0., 190., edges, 2., FlingCurve::Android).unwrap();
    let times = [10. + 1. / 120., 10. + 2. / 120., 10. + 3. / 120., 10.125, motion.end_time()];
    let parts = |shift: f32, clips| {
        let mut parts = vec![Part::Block([0., 0., 120., 90.], 0., 0x0a162aff)];
        if clips { parts.push(Part::ClipOpen([0., 8., 120., 66.])); }
        for row in 0..6 {
            let y = row as f32 * 15.;
            parts.push(Part::Block([3., (y + 1.) - shift, 12., 12.], 6., COLORS[row % COLORS.len()]));
            parts.push(Part::Text(row, [17., (y + 11.) - shift, 1.], 1., 0));
        }
        if clips { parts.push(Part::ClipClose); }
        parts.push(Part::Frost([0., 6., 120., 12.], 0., 1.));
        parts
    };
    for scale in [1., 1.5, 2.] {
        let fresh = times.map(|time| whole(&parts(motion.sample(time).position as f32, true), scale));
        PARTS.set(parts(0., false));
        let mut stand = Stand::new(Content::Parts, scale);
        let band = |generation, last| ScrollBand {
            generation, items: 3..15, viewport: rect(0., 8., 120., 66.), prepared: 0. ..=last, origin: 0., motion,
        };
        assert!(!release_scroll(band(4, 5.)));
        assert!(release_scroll(band(5, 16.)));
        assert!(scroll_sample(4).is_none());
        stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
        let (pages, frames) = stand.painted();
        let layouts = PAGE_LAYOUTS.get();
        for (i, (time, pixels)) in times.into_iter().zip(fresh).enumerate() {
            let before = TEST_TIME.replace(Some(time)).unwrap();
            stand.cx.advance_clock(Duration::from_secs_f64(time - before));
            stand.cx.run_until_parked();
            stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
            assert_eq!(scroll_sample(5), Some(motion.sample(time)), "at {time}, next {:?}", next_look());
            assert_eq!(stand.painted(), (pages, frames + i as u32 + 1), "at {time}");
            assert!(stand.pixels() == pixels, "at {time} scale {scale}");
        }
        assert_eq!(PAGE_LAYOUTS.get() - layouts, 1);
        assert_eq!(next_look(), None);
        stand.pass(motion.end_time() + 0.05);
        assert_eq!(stand.painted(), (pages, frames + times.len() as u32));
    }
}

#[test]
fn software_backdrops_do_not_reuse_pixels_from_before_a_scroll() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Frost { Above, Apart, Behind, None }
    let edges = Edges { furthest: 100., length: 66., bounces_at_start: true, bounces_at_end: true };
    let motion = Motion::fling(10., 0., 190., edges, 2., FlingCurve::Android).unwrap();
    let times = [10. + 1. / 120., 10. + 2. / 120., 10. + 3. / 120., 10.125, motion.end_time()];
    let width = 100.;
    let viewport = [0., 8., width, 66.];
    let parts = |shift: f32, clips, frost| {
        let mut parts = vec![Part::Block([0., 0., 120., 90.], 0., 0x0a162aff)];
        let header = Part::Frost([0., 6., width, 12.], 0., 1.);
        if frost == Frost::Behind { parts.push(header); }
        if clips { parts.push(Part::ClipOpen(viewport)); }
        for row in 0..6 {
            let y = row as f32 * 15. - shift;
            parts.push(Part::Block([3., y + 1., 12., 12.], 6., COLORS[row % COLORS.len()]));
            parts.push(Part::Text(2 + row % 2, [17., y + 11., 1.], 1., 0));
        }
        if clips { parts.push(Part::ClipClose); }
        match frost {
            Frost::Above => parts.push(header),
            Frost::Apart => parts.push(Part::Frost([104., 6., 16., 12.], 0., 1.)),
            Frost::Behind | Frost::None => {}
        }
        parts
    };
    let cpu = || Ok(Some(Box::new(gpui_renderer_cpu::CpuHeadlessRenderer::new()) as Box<dyn gpui::PlatformHeadlessRenderer>));
    let open = |parts| {
        CONTENT.set(Content::Parts);
        PARTS.set(parts);
    };
    for scale in [1., 1.5, 2.] {
        for frost in [Frost::Above, Frost::Apart, Frost::Behind, Frost::None] {
            let fresh = if frost == Frost::Above {
                // Compare the scroll's normal restages with a separate host
                // which builds a whole frame from the same starting scene.
                // A cold first render need not have the same glyph caches.
                open(parts(0., false, frost));
                let mut whole = Stand::using(draw, scale, cpu);
                times.map(|time| {
                    TEST_TIME.set(Some(time));
                    PARTS.set(parts(motion.sample(time).position as f32, true, frost));
                    whole.repaint();
                    whole.pixels()
                })
            } else {
                times.map(|time| {
                    open(parts(motion.sample(time).position as f32, true, frost));
                    Stand::using(draw, scale, cpu).pixels()
                })
            };
            assert!(fresh.windows(2).any(|pair| pair[0] != pair[1]));
            if frost == Frost::Above {
                let stride = (120. * scale) as usize * 4;
                let from = (6. * scale).round() as usize * stride;
                let to = (18. * scale).round() as usize * stride;
                assert!(fresh[0][from..to] != fresh[4][from..to], "the backdrop samples moving rows at {scale}");
            }
            open(parts(0., false, frost));
            let mut stand = Stand::using(draw, scale, cpu);
            assert!(!glass::loom_glass_supported());
            let first = 3 + usize::from(frost == Frost::Behind);
            let band = ScrollBand {
                generation: 5, items: first..first + 12, viewport: rect(viewport[0], viewport[1], viewport[2], viewport[3]),
                prepared: 0. ..=16., origin: 0., motion,
            };
            let retained = release_scroll(band);
            assert_eq!(retained, frost != Frost::Above, "{frost:?} at {scale}");
            stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
            let before = stand.painted().0;
            for (time, pixels) in times.into_iter().zip(fresh) {
                if retained {
                    play_tick(&mut stand, time);
                    assert_eq!(scroll_sample(5), Some(motion.sample(time)));
                } else {
                    // The rejected band follows the normal scroll path, which
                    // redraws the rows and samples the software backdrop anew.
                    TEST_TIME.set(Some(time));
                    stand.change(&parts(motion.sample(time).position as f32, true, frost));
                    assert!(scroll_sample(5).is_none());
                }
                assert!(stand.pixels() == pixels, "{frost:?} at {time} scale {scale}");
            }
            assert_eq!(stand.painted().0 - before, if retained { 0 } else { times.len() as u32 });
        }
    }
}

#[test]
fn a_replacement_strip_reuses_the_lines_of_its_moving_rows() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    let edges = Edges { furthest: 120., length: 66., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 240., edges, 2., FlingCurve::Android).unwrap();
    let parts = |offset: f32, clipped: bool| {
        let mut parts = vec![Part::Block([0., 0., 120., 90.], 0., 0x0a162aff)];
        if clipped { parts.push(Part::ClipOpen([0., 8., 120., 66.])); }
        for row in 0..8 {
            parts.push(Part::Text(row % WORDS.len(), [7., 17. + row as f32 * 13. - offset, 1.], 1., 0));
        }
        if clipped { parts.push(Part::ClipClose); }
        parts
    };
    let times = [10.011, 10.022, 10.055];
    let expected = times.map(|time| whole(&parts(motion.sample(time).position as f32, true), 2.));
    PARTS.set(parts(0., false));
    let mut stand = Stand::new(Content::Parts, 2.);
    assert!(release_scroll(ScrollBand {
        generation: 5, items: 3..11, viewport: rect(0., 8., 120., 66.), prepared: 0. ..=60., origin: 0., motion,
    }));
    for (i, time) in times.into_iter().enumerate() {
        let mut shown = SHOWN.with_borrow(Option::clone).unwrap();
        shown.steps = Some(stand.cx.update(|cx| Rc::new(Steps::refill(&shown.scene, shown.steps.as_deref(), shown.scale, cx))));
        SHOWN.set(Some(shown));
        let before = text::prepared_lines();
        stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
        let last = TEST_TIME.replace(Some(time)).unwrap();
        stand.cx.advance_clock(Duration::from_secs_f64(time - last));
        stand.cx.run_until_parked();
        stand.tick(RequestFrameOptions { bypass_inactive_throttling: true, ..Default::default() });
        assert_eq!(scroll_sample(5), Some(motion.sample(time)));
        assert!(stand.pixels() == expected[i], "step {i}");
        if i > 0 { assert_eq!(text::prepared_lines(), before); }
    }
}

#[test]
fn a_scrolling_backdrop_samples_the_new_background_inside_the_viewport() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    let parts = |y: f32| [
        Part::Block([0., 0., 120., 90.], 0., 0x0a162aff),
        Part::Block([0., 30., 120., 15.], 0., 0xff3b30ff),
        Part::Frost([10., y, 90., 35.], 7., 0.75),
    ];
    let edges = Edges { furthest: 100., length: 48., bounces_at_start: false, bounces_at_end: false };
    for (y, speed) in [(24., 240.), (38., -240.)] {
        let motion = Motion::fling(10., 50., speed, edges, 2., FlingCurve::Android).unwrap();
        let [background, stripe, frost] = parts(y - (motion.sample(10.06).position - 50.) as f32);
        let expected = whole(&[background, stripe, Part::ClipOpen([0., 20., 120., 48.]), frost, Part::ClipClose], 2.);
        PARTS.set(parts(y).to_vec());
        let mut stand = Stand::new(Content::Parts, 2.);
        let before = stand.pixels();
        assert!(release_scroll(ScrollBand {
            generation: 8, items: 4..5, viewport: rect(0., 20., 120., 48.), prepared: 0. ..=100., origin: 50., motion,
        }));
        stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
        let (pages, frames) = stand.painted();
        stand.pass(10.06);
        assert_eq!(scroll_sample(8), Some(motion.sample(10.06)));
        assert_eq!(stand.painted(), (pages, frames + 1));
        assert!(before != expected);
        assert!(stand.pixels() == expected);
    }
}

#[test]
fn independent_parts_keep_playing_inside_and_outside_a_scroll() {
    use loom_render::presentation::Motion;
    let _guard = exclusive();
    WAIT.set(Some(0.));
    let expected = whole_at(&[
        Part::Block([0., 0., 120., 90.], 0., 0x0a162aff),
        Part::Block([70., 37., 14., 8.], 6., 0xff3b30ff),
        Part::Moving(5., 5.), Part::Moving(5., 70.),
    ], 2., 10.1);
    PARTS.set(vec![
        Part::Block([0., 0., 120., 90.], 0., 0x0a162aff),
        Part::Flash, Part::Moving(5., 5.), Part::Moving(5., 70.),
    ]);
    let mut stand = Stand::new(Content::Parts, 2.);
    assert!(release_scroll(ScrollBand {
        generation: 8, items: 3..4, viewport: rect(0., 20., 120., 48.),
        prepared: 0. ..=10., origin: 0., motion: Motion::hold(10., 5.).unwrap(),
    }));
    let pages = stand.painted().0;
    stand.pass(10.1);
    assert_eq!(stand.painted().0, pages);
    assert!(stand.pixels() == expected);
    WAIT.set(None);
}

#[test]
fn a_line_beyond_the_scroll_clip_is_ready_before_it_appears() {
    let _guard = exclusive();
    let rows: Vec<_> = (0..15).map(|row| (row % WORDS.len(), 10.3 + row as f32 * 0.5, 1., 0)).collect();
    PARTS.set(list(&rows, 14.));
    let mut stand = Stand::new(Content::Parts, 2.);
    stand.change(&list(&rows, 13.));
    stand.cx.run_until_parked();
    let ready = text::prepared_lines();
    let visible = list(&rows, -14.);
    stand.change(&visible);
    let built = text::prepared_lines() - ready;
    let shown = stand.pixels();
    drop(stand);
    assert!(shown == whole(&visible, 2.));
    assert_eq!(built, 0);
}

#[test]
fn the_log_names_why_a_frame_came_and_what_it_cost() {
    let _guard = exclusive();
    let logged = |stand: &mut Stand, time| {
        frame_log::system::open(true);
        stand.pass(time);
        frame_log::system::lines()
    };
    assert_eq!(logged(&mut Stand::new(Content::Steady, 1.), 10.02), ["Swift q=P retry=0", "[P] m=0 a=0 r=3 e=0 p=0 d=-1"]);
    let mut stand = Stand::new(Content::Bare, 1.);
    assert_eq!(logged(&mut stand, moment(1)), ["[T] m=0 a=0 r=0 e=0 p=0 d=8"]);
    assert_eq!(logged(&mut stand, moment(2)), ["[T] m=0 a=0 r=0 e=0 p=0 d=5"]);
    WAIT.set(Some(EVERY));
    assert_eq!(logged(&mut Stand::new(Content::Bare, 1.), moment(1)), ["[T] m=0 a=0 r=1 e=0 p=0 d=4"]);
    WAIT.set(None);

    let mut stand = Stand::new(Content::Steady, 1.);
    frame_log::system::open(true);
    loom_host_redraw();
    loom_host_wake(0.);
    stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
    stand.pass(10.02);
    assert_eq!(frame_log::system::lines(), ["Swift q=RWP retry=0", "[RWP] m=0 a=0 r=3 e=0 p=0 d=-1"]);

    stand.repaint();
    assert_eq!(frame_log::system::lines(), ["Swift q=N retry=0", "[N] m=0 a=0 r=3 e=0 p=0 d=3"]);
    frame_log::system::open(false);
    stand.repaint();
    assert!(frame_log::system::lines().is_empty());
}

#[test]
fn a_reason_stays_with_its_window_and_ends_with_the_log() {
    let _guard = exclusive();
    let line = || {
        frame_log::shown(None);
        frame_log::system::lines().concat()
    };
    let mut other = frame_log::Frame::default();
    frame_log::system::open(true);
    frame_log::asked(Why::Redraw);
    frame_log::swap(&mut other);
    frame_log::asked(Why::Picture);
    assert!(line().starts_with("[I] "));
    frame_log::swap(&mut other);
    assert!(line().starts_with("[R] "));

    frame_log::asked(Why::Wake);
    frame_log::system::open(false);
    assert_eq!(line(), "");
    frame_log::system::open(true);
    frame_log::asked(Why::Link);
    forget();
    assert!(line().starts_with("[] "));
    frame_log::system::open(false);
}

mod inline_tests;
mod navigation_tests;

#[test]
fn icons_paths_and_groups_move_with_a_transparent_strip() {
    use loom_render::presentation::Motion;
    let _guard = exclusive();
    let parts = |y: f32| vec![
        Part::Block([0., 0., 120., 90.], 0., 0x0a162aff),
        Part::Line([16., y, 6., 9.], 0xabcdefff),
        Part::Gradient([26., y, 8., 10.], 30., 0xff0000ff, 0xff00ffff, None),
        Part::Turned([39., y, 10., 12.], 20., 0xff0000ff),
        Part::Mixed([54., y, 9., 15.], 0xff8000ff),
        Part::GroupOpen([72., y, 10., 10.]),
        Part::Block([72., y, 10., 10.], 2., 0x34c759ff),
        Part::GroupClose(0.75),
    ];
    let edges = loom_render::motion::Edges { furthest: 100., length: 66., bounces_at_start: false, bounces_at_end: false };
    let motion = Motion::fling(10., 0., 190., edges, 2., loom_render::presentation::FlingCurve::Android).unwrap();
    let expected = whole(&parts(28. - motion.sample(10.04).position as f32), 2.);
    PARTS.set(parts(28.));
    let mut stand = Stand::new(Content::Parts, 2.);
    assert!(release_scroll(ScrollBand {
        generation: 9, items: 3..10, viewport: rect(0., 8., 120., 66.),
        prepared: 0. ..=30., origin: 0., motion,
    }));
    let pages = stand.painted().0;
    stand.cx.update_window(stand.window, |_, window, cx| settle(window, cx)).unwrap();
    stand.pass(10.04);
    assert_eq!(stand.painted().0, pages);
    assert_eq!(scroll_sample(9), Some(motion.sample(10.04)));
    assert!(stand.pixels() == expected);
}

const HIDDEN_WORDS: &str = r#"Text(spans: [["text": "private", "spoiler": true]]).frame(width: 100, height: 20)"#;

const HIDDEN_PHOTO: &str = r##"ZStack { Rect().fill("#e05050").frame(width: 24, height: 20) }
    .fill("#204060").frame(width: 100, height: 60).cornerRadius(12).clip().particles(style: "spoiler", revealed: false)"##;

const HIDDEN_ROWS: &str = r##"VStack(spacing: 0) {
    for row in [1, 2] key row {
        Rect().fill("#204060").frame(width: 100, height: 40).particles(style: "spoiler", revealed: false).transition("|fade/1/linear")
    }
}.cornerRadius(12).clip()"##;

fn open_words(document: &str, scale: f64, flags: u8) -> u64 {
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    let bytes = loom_compiler::compile(document, &options).unwrap().document.encoded().unwrap();
    let measurements: Vec<_> = (0..4).flat_map(|at| [100., 200.].map(|width| (at, width, 80., 20.))).collect();
    let renders_frames = 4096;
    let config = super::tests::text_page_config(scale, i64::from(flags) | renders_frames, "private", &measurements);
    let page = loom_bridge::loom_page_open(bytes.as_ptr(), bytes.len(), 2, config.as_ptr(), config.len());
    assert_eq!(page.state, 0);
    page.id
}

#[test]
fn moving_dust_in_the_scene_matches_redrawing_the_page() {
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    for (document, is_dark, at) in [HIDDEN_WORDS, HIDDEN_PHOTO, HIDDEN_ROWS].into_iter()
        .flat_map(|document| [(document, false, [0., 0., 1., 1.]), (document, true, [7., 11., 1., 1.])])
    {
        let page = Page { open: open_words, document, is_dark, at, ..PAGE };
        let mut stand = PageStand::new(page, 2.);
        let id = SPINS.get().unwrap().0;
        let before = (STAGED.get(), ADVANCED.get());
        assert!(loom_bridge::page_wait(id, 10., true).unwrap().is_infinite());
        assert!((loom_bridge::page_wait(id, 10., false).unwrap() - 1. / 30.).abs() < 1e-9);
        let mut frames = vec![stand.0.pixels()];
        for tick in 1..=100 {
            emoji_tick(&mut stand, tick);
            frames.push(stand.0.pixels());
        }
        assert_eq!((STAGED.get(), ADVANCED.get()), before);
        assert_eq!(frames.windows(2).filter(|pair| pair[0] != pair[1]).count(), 33);
        drop(stand);
        REFUSES.set(true);
        let mut reference = PageStand::new(page, 2.);
        let before = STAGED.get();
        for (tick, frame) in frames.iter().enumerate() {
            if tick > 0 { emoji_tick(&mut reference, tick as u32); }
            assert!(*frame == reference.0.pixels(), "{tick}, {is_dark}, {document}");
        }
        REFUSES.set(false);
        assert_eq!(STAGED.get() - before, 33);
    }
}

#[test]
fn moving_dust_of_words_and_photos_leaves_the_page_alone_and_sleeps_when_hidden() {
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    let document = r#"VStack(spacing: 0) {
        Text(spans: [["text": "private", "spoiler": true]]).frame(width: 100, height: 20)
        Rect().frame(width: 100, height: 20).particles(style: "spoiler", revealed: false)
    }"#;
    for is_behind in [false, true] {
        let mut stand = PageStand::new(Page { open: open_words, document, is_behind, ..PAGE }, 2.);
        let id = SPINS.get().unwrap().0;
        assert!(loom_bridge::page_wait(id, 10., true).unwrap().is_infinite());
        let (before, first) = (STAGED.get(), stand.0.pixels());
        for tick in 1..=30 { emoji_tick(&mut stand, tick); }
        assert_eq!(STAGED.get(), before);
        assert_eq!(stand.0.pixels() == first, is_behind);
    }
}

const SHIMMERS: [&str; 7] = [
    r##"Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 40).frame(width: 90, height: 40)"##,
    r##"VStack(spacing: 6) {
        Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ffffff"], within: [90, 46], band: 60).frame(width: 90, height: 20).cornerRadius(6)
        Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ffffff"], within: [90, 46], at: [10, 26], band: 60).frame(width: 60, height: 20).cornerRadius(6)
    }"##,
    r##"Rect().gradient(type: "shimmer", colors: ["#00000000", "#ffffff", "#3390ec"], vertical: true, static: true).frame(width: 70, height: 50)"##,
    r##"ZStack {
        Rect().fill("#20a040").frame(width: 90, height: 40)
        Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 40).frame(width: 80, height: 30).blend("multiply")
    }"##,
    r##"VStack(spacing: 0) {
        for row in [1, 2] key row {
            HStack(spacing: 6) {
                Rect().cornerRadius(4).gradient(type: "shimmer", colors: ["#74839133", "#ff0000", "clear"], band: 40).frame(width: 24, height: 24)
                Rect().cornerRadius(4).gradient(type: "shimmer", colors: ["#74839133", "#ff0000", "clear"], band: 40).frame(width: 40, height: 12)
            }.padding(8).background("#ffffff").transition("|fade/1/linear")
        }
    }.cornerRadius(12).clip()"##,
    r##"ZStack { Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 60).frame(width: 81, height: 47) }.cornerRadius(20).clip()"##,
    r##"ZStack(alignment: .topLeading) {
        ZStack { Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 60).frame(width: 81, height: 47) }.cornerRadius(12).clip().transition("|fade/1/linear")
    }.frame(width: 70, height: 47).cornerRadius(20).clip()"##,
];

#[test]
fn a_shimmer_moves_without_the_page_and_matches_full_frames() {
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    for document in SHIMMERS {
        for scale in [1., 2.] {
            for opacity in [1., 0.5] {
                let page = Page { open: open_words, document, at: [7.5, 3., 1., opacity], ..PAGE };
                let mut stand = PageStand::new(page, scale);
                stand.0.pass(moment(1));
                let before = (STAGED.get(), ADVANCED.get());
                let steps = [2, 6, 11, 24, 39, 49, 80, 120];
                let shown = steps.map(|step| {
                    stand.0.pass(moment(step));
                    stand.0.pixels()
                });
                assert!(shown.windows(2).any(|pair| pair[0] != pair[1]));
                let is_mixed = document.contains("blend");
                assert_eq!((STAGED.get(), ADVANCED.get()) == before, opacity == 1. && !is_mixed, "{document}");
                drop(stand);
                for (step, image) in steps.into_iter().zip(&shown) {
                    assert!(page_without_turns(page, scale, moment(step)) == *image, "step {step}, scale {scale}, opacity {opacity}, {document}");
                }
            }
        }
    }
}

#[test]
fn round_shimmers_in_a_round_list_match_full_frames_while_it_scrolls() {
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    let document = r##"ScrollView {
        VStack(spacing: 6) {
            for row in range(0, 12) key row {
                ZStack { Rect().gradient(type: "shimmer", colors: ["#dddddd", "#ff0000"], band: 40).frame(width: 90, height: 30) }.cornerRadius(10).clip().transition("|fade/1/linear")
            }
        }
    }.frame(width: 100, height: 80).cornerRadius(20).clip()"##;
    for scale in [1., 1.5, 2.] {
        let [alone, built] = [false, true].map(|refuses| {
            REFUSES.set(refuses);
            let mut stand = PageStand::new(Page { open: open_words, document, at: [7.3, 3.6, 1., 1.], ..PAGE }, scale);
            let shown: Vec<_> = (1..=24).map(|step| {
                let distance = [0, 0, 5, 0, 31, 0, 0, -9][step as usize % 8];
                SCROLL.set(distance);
                let before = STAGED.get();
                stand.0.pass(moment(step));
                if distance != 0 { stand.0.repaint(); }
                assert!(refuses || distance != 0 || STAGED.get() == before, "step {step} at {scale}");
                stand.0.pixels()
            }).collect();
            REFUSES.set(false);
            shown
        });
        for at in 0..24 { assert!(alone[at] == built[at], "picture {at} at {scale}"); }
        assert!(alone.windows(2).any(|pair| pair[0] != pair[1]));
    }
}

#[test]
fn a_shimmer_draws_nothing_while_it_rests_or_the_window_is_hidden() {
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    let page = Page { open: open_words, document: SHIMMERS[2], ..PAGE };
    let mut stand = PageStand::new(page, 2.);
    let before = (STAGED.get(), stand.0.painted());
    let mut waits = Vec::new();
    for tick in 1..=270 {
        emoji_tick(&mut stand, tick);
        SHOWN.with_borrow(|shown| {
            let scene = &shown.as_ref().unwrap().scene;
            let next = || scene.next_turn().or(scene.next_look());
            waits.push(next().unwrap() - (10. + f64::from(tick) / 90.));
            surface::set_visible(false);
            assert!(next().is_none());
            surface::set_visible(true);
        });
    }
    let presented = stand.0.painted().1 - before.1.1;
    assert_eq!(STAGED.get(), before.0);
    assert!(waits.iter().any(|wait| *wait > 0.9));
    assert!((1..=60).contains(&presented), "{presented}");
}

const PLAYED_ALONE: [&str; 8] = [
    r##"ZStack(alignment: .topLeading) {
        for arc in [["M4 13 C4 13 4 13 4 13", "M8.6 11.5 C9 12.5 9 13.5 8.6 14.5"], ["M13.5 10 C14.2 12 14.2 14 13.5 16", "M18 8.4 C19 11.4 19 14.6 18 17.6"]] key arc[0] {
            Path(arc[1]).contentMode("original").border("#ff4040", 3).lineCap("round").frame(width: 26, height: 20)
                .keyframes(path: arc, opacity: [0, 0.3, 0.9, 0.5], duration: 0.7, repeat: true, curve: "linear")
        }
    }.frame(width: 26, height: 20)"##,
    r##"ZStack(alignment: .topLeading) {
        Rect().fill("#ff4040").opacity(0.3).frame(width: 13, height: 5)
        Rect().fill("#ff4040").cornerRadius(2).frame(width: 13, height: 5).margin(leading: -13)
            .keyframes(x: [0, 25.7524], duration: 1.75, repeat: true, curve: "linear")
    }.frame(width: 13, height: 5).background("#ffffff").cornerRadius(2).clip()"##,
    r##"ZStack(alignment: .topLeading) {
        for bar in [[5, 6, 2, 10, 2, 6], [9, 2, 10, 2, 6, 2], [13, 6, 2, 10, 2, 6]] key bar[0] {
            Rect().fill("#ff4040").cornerRadius(1).frame(width: 2, height: 4).margin(leading: bar[0], top: 8).anchor(.center)
                .keyframes(height: [bar[1], bar[2], bar[3], bar[4], bar[5]], duration: 1.6, repeat: true, curve: "easeOut")
        }
    }.frame(width: 20, height: 20).background("#ffffff").cornerRadius(10)"##,
    r##"Circle().fill("#ff4040").frame(width: 14, height: 14).keyframes(x: [0, 30, 4], opacity: [1, 0.4, 0.8], duration: 1.1, repeat: true)"##,
    r##"Rect().fill("#ff404080").frame(width: 30, height: 12).keyframes(y: [0, 17.3], duration: 0.6, repeat: true, autoreverse: true)"##,
    r##"ZStack(alignment: .topLeading) {
        Rect().fill("#ff4040").frame(width: 30, height: 30).keyframes(x: [-20, 60], duration: 1.4, repeat: true)
    }.frame(width: 70, height: 40).background("#ffffff").cornerRadius(18).clip().transition("|fade/1/linear")"##,
    r##"ZStack(alignment: .topLeading) {
        Path("M4 4 L22 12").contentMode("original").border("#ff4040", 3).frame(width: 26, height: 20)
            .keyframes(path: ["M4 4 L22 12", "M4 16 L30 2"], opacity: [0.0015, 0.0015, 0.9, 0.5], duration: 0.7, repeat: true, curve: "linear")
        ZStack(alignment: .topLeading) {
            Path("M0 0 L40 20").contentMode("original").border("#40ff40", 9).frame(width: 40, height: 20)
        }.frame(width: 40, height: 20).margin(leading: 40, top: 40).background("#ffffff").cornerRadius(10).clip()
    }.frame(width: 90, height: 70).transition("|fade/1/linear")"##,
    r##"ZStack(alignment: .topLeading) {
        Rect().fill("#ff4040").frame(width: 30, height: 12).keyframes(x: [0, 30, 4], opacity: [0.0015, 0.0015, 0.9, 0.5], duration: 0.7, repeat: true, curve: "linear")
        ZStack { Rect().fill("#40ff40").frame(width: 40, height: 20) }.frame(width: 40, height: 20).margin(leading: 40, top: 40)
            .mask { Circle().fill("#ffffff").frame(width: 30, height: 30) }
    }.frame(width: 90, height: 70)"##,
];

#[test]
fn a_mark_moves_without_the_page_and_matches_full_frames() {
    let _guard = exclusive();
    for document in PLAYED_ALONE {
        for (scale, at) in [(1., [7.5, 3., 1., 1.]), (2., [7.5, 3., 1., 1.]), (2., [0., 0., 1., 0.5])] {
            let page = Page { open: open_words, document, at, ..PAGE };
            let play = |refuses| {
                REFUSES.set(refuses);
                let mut stand = PageStand::new(page, scale);
                stand.0.pass(moment(1));
                let before = (STAGED.get(), ADVANCED.get());
                let shown = [2, 6, 11, 24, 39, 49, 80, 120].map(|step| {
                    stand.0.pass(moment(step));
                    stand.0.pixels()
                });
                REFUSES.set(false);
                (shown, (STAGED.get(), ADVANCED.get()) != before)
            };
            let ((shown, is_staged), (whole, _)) = (play(false), play(true));
            assert!(shown.windows(2).filter(|pair| pair[0] != pair[1]).count() > 5, "{document}");
            assert!(shown == whole, "scale {scale}, {at:?}, {document}");
            assert_eq!(is_staged, at[3] != 1., "scale {scale}, {document}");
        }
    }
}

#[test]
fn a_mark_keeps_its_place_when_the_window_is_built_around_its_page() {
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    for document in PLAYED_ALONE.into_iter().chain([SHIMMERS[0]]) {
        let mut stand = PageStand::new(Page { open: open_words, document, at: [7.5, 3., 1., 1.], ..PAGE }, 2.);
        stand.0.pass(moment(1));
        stand.change(|page| page.is_late = true);
        for step in [5, 17, 40, 41] {
            stand.0.pass(moment(step));
            let (shown, before) = (stand.0.pixels(), (STAGED.get(), ADVANCED.get()));
            stand.0.repaint();
            assert_eq!((STAGED.get(), ADVANCED.get()), (before.0 + 1, before.1));
            assert!(stand.0.pixels() == shown, "step {step}, {document}");
        }
    }
}

#[test]
fn a_fling_carries_hidden_words_and_their_clock_without_staging_the_page() {
    use loom_render::{motion::Edges, presentation::{FlingCurve, Motion}};
    let _guard = exclusive();
    crate::desktop::text::tests::install_bundled();
    let edges = Edges { furthest: 300., length: 90., bounces_at_start: false, bounces_at_end: false };
    let time = |tick: u32| 10. + f64::from(tick) / 90.;
    for (is_dark, scale) in [(false, 1.), (true, 2.)] {
        let page = Page { open: open_words, document: HIDDEN_WORDS, is_dark, at: [7., 11., 1., 1.], ..PAGE };
        let mut stand = PageStand::new(page, scale);
        let last = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.len() as usize);
        let motion = Motion::fling(10., 0., 105., edges, scale.into(), FlingCurve::Exponential).unwrap();
        assert!(last > 2, "no row items {last}");
        assert!(release_scroll(ScrollBand {
            generation: 8, items: 2..last, viewport: rect(0., 0., 120., 90.), prepared: 0. ..=300., origin: 0., motion,
        }));
        stand.0.cx.update_window(stand.0.window, |_, window, cx| settle(window, cx)).unwrap();
        let scene = SHOWN.with_borrow(|s| s.as_ref().unwrap().scene.step(100.).unwrap());
        let mut at = 100.;
        assert_eq!(scene.next_turn(), Some(at + 1. / 30.));
        for _ in 0..3 { at += 1. / 90.; }
        assert_eq!(scene.step(at).unwrap().next_turn(), Some(at + 1. / 30.));
        let before = stand.0.painted();
        let frames: Vec<_> = (1..=100).map(|tick| {
            display_tick(&mut stand, time(tick));
            stand.0.pixels()
        }).collect();
        assert_eq!(stand.0.painted(), (before.0, before.1 + 100));
        assert!(frames[0] != frames[99]);
        drop(stand);
        REFUSES.set(true);
        let mut reference = PageStand::new(page, scale);
        for (tick, actual) in (1..=100).zip(frames) {
            TEST_TIME.set(Some(time(tick)));
            reference.change(|p| p.at[1] = page.at[1] - motion.sample(time(tick)).position as f32);
            reference.0.repaint();
            let mismatch = actual.iter().zip(reference.0.pixels()).filter(|(a, b)| **a != *b).count();
            assert_eq!(mismatch, 0, "{tick}, {is_dark}");
        }
        REFUSES.set(false);
    }
}

fn open_wallpaper(document: &str, scale: f64, _: u8) -> u64 {
    extern "C" fn measure(_: u64, kind: u32, request: u64, _: usize) {
        if kind == 1 {
            let reply = [b"LPI1\x06\x02\0\0\0".to_vec(), [200_i64, 100].map(|side| [vec![3], side.to_le_bytes().to_vec()].concat()).concat()].concat();
            loom_bridge::loom_page_answer(request, reply.as_ptr(), reply.len());
        }
    }
    let int = |value: i64| [vec![3], value.to_le_bytes().to_vec()].concat();
    let num = |value: f64| [vec![4], value.to_le_bytes().to_vec()].concat();
    let list = |items: &[Vec<u8>]| [vec![6], (items.len() as u32).to_le_bytes().to_vec(), items.concat()].concat();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    let bytes = loom_compiler::compile(document, &options).unwrap().document.encoded().unwrap();
    let colors = [[0.5, 0.6, 0.5, 1.], [1., 0.9, 0.7, 1.], [0.2, 0.4, 0.3, 1.], [0.9, 0.8, 0.4, 1.]].map(|color| list(&color.map(num)));
    let paper = list(&[int(2), int(0), int(90), int(60), int(40), int(50), list(&colors)]);
    let surface = list(&[int(200), int(100), num(10.), num(scale), int(1), int(4096 | 512), vec![0], int(1)]);
    let config = [b"LPI1".to_vec(), list(&[surface, list(&[]), list(&[]), vec![7, 0, 0, 0, 0], paper])].concat();
    let page = loom_bridge::loom_page_open_hosted(bytes.as_ptr(), bytes.len(), 2, config.as_ptr(), config.len(), 1, Some(measure)).answer;
    assert_eq!((page.state, page.reason), (0, 0));
    page.id
}

#[test]
fn a_wallpaper_keeps_its_pictures_over_a_frame_in_which_its_page_rests() {
    let _guard = exclusive();
    let document = r##"ZStack(alignment: .topLeading) {
        Rect().gradient(type: "wallpaper").fillWidth().fillHeight()
        ScrollView { Rect().fill("#333639").frame(width: 60, height: 600) }.frame(width: 60, height: 80)
    }.fillWidth().fillHeight()"##;
    star_picture(true);
    for scale in [1., 2.] {
        let mut stand = PageStand::new(Page { open: open_wallpaper, document, ..PAGE }, scale);
        let mut scroll = |distance| {
            SCROLL.set(distance);
            stand.0.repaint();
            SHOWN.with_borrow(|shown| shown.as_ref().unwrap().scene.pictures())
        };
        let first = scroll(5);
        assert!(!first.is_empty());
        for round in 0..3 {
            assert_eq!(scroll(0), first, "round {round}");
            assert_eq!(scroll(5), first, "round {round}");
        }
    }
    star_picture(false);
}
