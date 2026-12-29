use super::{panes, place, window, wm};
use gpui::{App, Bounds, Pixels, Point, ResizeEdge, Task, Window, point, px};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    future::{Future, ready},
    time::Duration,
};

const STEP: Duration = Duration::from_millis(10);
const MOST_STEPS: usize = 10;
const TAKEN: Point<Pixels> = point(px(-1.), px(-1.));

struct Hold {
    pane: u32,
    carries: bool,
    start: Option<Bounds<Pixels>>,
    awaits_place: bool,
    at: Point<Pixels>,
    release: Option<Task<()>>,
}

thread_local! {
    static HOLD: RefCell<Option<Hold>> = const { RefCell::new(None) };
    static IS_TOLD: Cell<bool> = const { Cell::new(false) };
    static CHANGED: Cell<Option<extern "C" fn(bool, bool)>> = const { Cell::new(None) };
}

pub fn start(window: &mut Window, cx: &mut App) {
    hold(true, window, cx);
    window.start_window_move();
}

pub fn resize(edge: ResizeEdge, window: &mut Window, cx: &mut App) {
    if wm::settles(panes::current()) {
        hold(false, window, cx);
    }
    window.start_window_resize(edge);
}

pub fn changed(window: &mut Window, cx: &mut App) {
    let pane = panes::current();
    let is_free = HOLD.with_borrow(Option::is_none);
    if is_free && wm::settles(pane) && wm::has_new_size(pane, window) && wm::is_held(window) {
        hold(false, window, cx);
    }
}

fn hold(carries: bool, window: &mut Window, cx: &mut App) {
    if HOLD.with_borrow(|hold| hold.as_ref().is_some_and(|hold| hold.pane != panes::current())) {
        end(false, window, cx);
    }
    let start = carries.then(|| window.bounds());
    let release = wm::release(window, cx).map(|release| end_after(release, start, window, cx));
    let start = start.filter(|_| release.is_some());
    drop(HOLD.replace(Some(Hold { pane: panes::current(), carries, start, awaits_place: false, at: window.mouse_position(), release })));
    tell(true, !carries);
}

fn end_after(release: impl Future<Output = ()> + 'static, start: Option<Bounds<Pixels>>, window: &Window, cx: &App) -> Task<()> {
    window.spawn(cx, async move |cx| {
        release.await;
        for _ in 0..start.map_or(0, |_| MOST_STEPS) {
            if !cx.update(|window, _| start == Some(window.bounds())).unwrap_or(false) {
                break;
            }
            cx.background_executor().timer(STEP).await;
        }
        let _ = cx.update(|window, cx| {
            panes::enter(window);
            end(false, window, cx);
        });
    })
}

fn waits_for_its_place(window: &Window, cx: &App) -> bool {
    HOLD.with_borrow_mut(|hold| {
        let Some(hold) = hold.as_mut().filter(|hold| hold.pane == panes::current() && hold.start == Some(window.bounds())) else { return false };
        if !std::mem::replace(&mut hold.awaits_place, true) {
            hold.release = Some(end_after(ready(()), hold.start, window, cx));
        }
        true
    })
}

fn tell(is_held: bool, is_pulled: bool) {
    if let Some(changed) = CHANGED.get() {
        changed(is_held, is_pulled);
    }
}

fn let_go(hold: Option<Hold>, is_heard: bool, window: &mut Window, cx: &mut App) {
    let Some(hold) = hold else { return };
    place::report(window, cx);
    tell(false, !hold.carries);
    if hold.carries && !is_heard {
        window::release_press(hold.at, window, cx);
    }
}

fn end(is_heard: bool, window: &mut Window, cx: &mut App) {
    let Some(hold) = HOLD.take() else { return };
    let is_here = hold.pane == panes::current();
    IS_TOLD.set(hold.carries && !(is_heard && is_here));
    if is_here {
        return let_go(Some(hold), is_heard, window, cx);
    }
    cx.defer(move |cx| {
        let mut hold = Some(hold);
        for handle in panes::windows() {
            let _ = handle.update(cx, |_, window, cx| {
                panes::enter(window);
                let_go(hold.take_if(|hold| hold.pane == panes::current()), false, window, cx);
            });
        }
    });
}

pub fn moved(is_held: bool, window: &mut Window, cx: &mut App) -> bool {
    if !is_held && !waits_for_its_place(window, cx) {
        end(false, window, cx);
    }
    HOLD.with_borrow(|hold| hold.as_ref().is_some_and(|hold| hold.carries))
}

pub fn pressed(window: &mut Window, cx: &mut App) {
    end(false, window, cx);
    IS_TOLD.set(false);
}

pub fn released(position: Point<Pixels>, window: &mut Window, cx: &mut App) -> bool {
    let is_ours = HOLD.with_borrow(|hold| hold.as_ref().is_some_and(|hold| hold.pane == panes::current()));
    let is_taken = position == TAKEN / window.content_scale();
    if is_ours && is_taken {
        return true;
    }
    end(true, window, cx);
    let is_told = IS_TOLD.take();
    let cancels = cfg!(target_os = "windows") && is_taken && !is_told;
    if cancels {
        window::cancel_press();
        window::settle(window, cx);
    }
    is_told || cancels
}

pub fn closed(id: u32) {
    drop(HOLD.with_borrow_mut(|hold| hold.take_if(|hold| hold.pane == id)));
}

#[ffi_export]
pub fn loom_host_on_hold(changed: extern "C" fn(bool, bool)) {
    CHANGED.set(Some(changed));
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use crate::desktop::{drag_out, media::tests::exclusive, window::screen_view, wm::LoomHostLimits};
    use futures::channel::oneshot;
    use gpui::{AnyWindowHandle, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, TestAppContext, VisualTestContext, size};

    const LEFT: Option<MouseButton> = Some(MouseButton::Left);
    const NOTHING: [u32; 0] = [];
    const HOLDS: u32 = 10;
    const LETS_GO: u32 = 11;
    const PULLS: u32 = 20;
    const ENDS_THE_PULL: u32 = 21;
    const OF_THE_SECOND: u32 = 100;
    const ENDS_A_TAKEN_PRESS: u32 = if cfg!(target_os = "windows") { 4 } else { 2 };

    thread_local! {
        static HEARD: RefCell<Vec<u32>> = RefCell::default();
        static RELEASED: Cell<(f32, f32)> = Cell::default();
        static IS_ORDINARY: Cell<bool> = Cell::default();
    }

    fn hear(kind: u32) {
        HEARD.with_borrow_mut(|heard| heard.push(kind + OF_THE_SECOND * panes::current()));
    }

    extern "C" fn mouse(kind: u32, x: f32, y: f32, _: u32, clicks: u32, _: u32) {
        hear(kind);
        if kind == 2 {
            RELEASED.set((x, y));
        }
        if kind == 1 && x < 200. {
            if IS_ORDINARY.get() { place::loom_host_move_window(clicks) } else { place::loom_host_drag_window() }
        }
    }

    extern "C" fn held(is_held: bool, is_pulled: bool) {
        hear(match (is_held, is_pulled) {
            (true, false) => HOLDS,
            (false, false) => LETS_GO,
            (true, true) => PULLS,
            (false, true) => ENDS_THE_PULL,
        });
    }

    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}

    fn at(x: f32) -> gpui::Point<gpui::Pixels> {
        point(px(x), px(100.))
    }

    fn wait(cx: &mut VisualTestContext) {
        cx.advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }

    fn next_release() -> oneshot::Sender<()> {
        let (release, released) = oneshot::channel();
        wm::tests::RELEASE.set(Some(released));
        release
    }

    fn with_window(check: impl FnOnce(&mut VisualTestContext, oneshot::Sender<()>)) {
        with_window_of(480., check);
    }

    fn with_window_of(width: f32, check: impl FnOnce(&mut VisualTestContext, oneshot::Sender<()>)) {
        let _guard = exclusive();
        window::install_hooks(frame, mouse, scroll, key);
        loom_host_on_hold(held);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(width), px(320.)), screen_view);
        let mut cx = VisualTestContext::from_window(handle.into(), &cx);
        cx.run_until_parked();
        let release = next_release();
        check(&mut cx, release);
        panes::closed(0);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        wm::tests::HELD.set(None);
        CHANGED.set(None);
        HEARD.take();
    }

    fn carried(check: impl FnOnce(&mut VisualTestContext, oneshot::Sender<()>)) {
        with_window(|cx, release| {
            cx.simulate_mouse_down(at(100.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [1, HOLDS]);
            check(cx, release);
        });
    }

    #[test]
    fn a_window_thinner_than_a_point_is_drawn() {
        wm::loom_host_bare_window(0);
        with_window_of(0.9, |_cx, _release| ());
    }

    #[test]
    fn the_app_hears_the_release_when_the_window_is_no_longer_carried() {
        carried(|cx, _release| {
            for x in [120., 160.] {
                cx.simulate_mouse_move(at(x), LEFT, Modifiers::default());
                wait(cx);
            }
            assert_eq!(HEARD.take(), NOTHING);
            cx.simulate_mouse_move(at(160.), None, Modifiers::default());
            cx.simulate_mouse_move(at(160.), None, Modifiers::default());
            assert_eq!(HEARD.take(), NOTHING);
            wait(cx);
            assert_eq!(HEARD.take(), [LETS_GO, 2]);
            cx.simulate_mouse_up(at(160.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), NOTHING);
            assert!(!drag_out::loom_host_drag_file(c"/tmp/a.png".into()));
            cx.simulate_mouse_move(at(170.), None, Modifiers::default());
            assert_eq!(HEARD.take(), [0]);
        });
    }

    #[test]
    fn a_pointer_that_rests_after_the_move_is_released_once() {
        carried(|cx, release| {
            wait(cx);
            assert_eq!(HEARD.take(), NOTHING);
            release.send(()).unwrap();
            wait(cx);
            assert_eq!(HEARD.take(), [LETS_GO, 2]);
            cx.simulate_mouse_up(at(100.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), NOTHING);
        });
    }

    #[test]
    fn the_app_hears_the_release_after_the_new_place_of_the_window() {
        for is_told_by_the_pointer in [false, true] {
            carried(|cx, release| {
                if is_told_by_the_pointer {
                    cx.simulate_mouse_move(at(100.), None, Modifiers::default());
                } else {
                    release.send(()).unwrap();
                    cx.run_until_parked();
                }
                assert_eq!(HEARD.take(), NOTHING);
                cx.simulate_resize(size(px(500.), px(320.)));
                cx.advance_clock(STEP);
                cx.run_until_parked();
                assert_eq!(HEARD.take(), [LETS_GO, 2]);
            });
        }
    }

    #[test]
    fn a_click_that_the_system_leaves_to_the_app_is_heard_once() {
        carried(|cx, release| {
            cx.simulate_mouse_up(at(100.), MouseButton::Left, Modifiers::default());
            assert!(release.send(()).is_err());
            cx.run_until_parked();
            assert_eq!(HEARD.take(), [LETS_GO, 2]);
        });
    }

    #[test]
    fn a_new_press_ends_the_move_before_it() {
        carried(|cx, _release| {
            let _next = next_release();
            cx.simulate_mouse_down(at(100.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [LETS_GO, 2, 1, HOLDS]);
        });
    }

    #[test]
    fn a_pulled_edge_is_held_until_the_button_goes_up() {
        wm::loom_host_limit_window(0, LoomHostLimits { most_width: 600., ..Default::default() });
        with_window(|cx, release| {
            cx.update(|window, cx| resize(ResizeEdge::Right, window, cx));
            for width in [500., 540.] {
                cx.simulate_resize(size(px(width), px(320.)));
                wait(cx);
            }
            assert_eq!(HEARD.take(), [PULLS]);
            release.send(()).unwrap();
            cx.run_until_parked();
            assert_eq!(HEARD.take(), [ENDS_THE_PULL]);
        });
    }

    #[test]
    fn a_border_of_the_system_is_held_only_with_limits_and_a_pressed_button() {
        with_window(|cx, release| {
            let resize = |width: f32| {
                cx.simulate_resize(size(px(width), px(320.)));
                cx.run_until_parked();
                HEARD.take()
            };
            wm::tests::HELD.set(Some(true));
            assert_eq!(resize(500.), NOTHING);
            wm::loom_host_limit_window(0, LoomHostLimits { least_width: 300., ..Default::default() });
            assert_eq!(resize(505.), NOTHING);
            wm::loom_host_limit_window(0, LoomHostLimits { ratio_width: 16., ratio_height: 9., ..Default::default() });
            wm::tests::HELD.set(Some(false));
            assert_eq!(resize(510.), NOTHING);
            wm::tests::HELD.set(Some(true));
            assert_eq!(resize(520.), [PULLS]);
            assert_eq!(resize(530.), NOTHING);
            release.send(()).unwrap();
            assert_eq!(resize(530.), [ENDS_THE_PULL]);
            assert_eq!(resize(530.), NOTHING);
        });
    }

    #[test]
    fn a_window_that_closes_is_no_longer_held() {
        carried(|cx, release| {
            closed(1);
            assert!(!release.is_canceled());
            closed(0);
            cx.run_until_parked();
            assert!(release.is_canceled());
            assert_eq!(HEARD.take(), NOTHING);
        });
    }

    fn dispatch(window: AnyWindowHandle, event: gpui::PlatformInput, cx: &mut VisualTestContext) {
        window.update(cx, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
        cx.run_until_parked();
    }

    #[test]
    fn a_press_on_the_edge_of_a_bare_window_pulls_it_until_the_pointer_has_no_button() {
        wm::loom_host_bare_window(0);
        with_window(|cx, _release| {
            for x in [1., 479.] {
                let _next = next_release();
                cx.simulate_mouse_down(at(x), MouseButton::Left, Modifiers::default());
                assert_eq!(HEARD.take(), [PULLS, 5]);
                cx.simulate_mouse_move(at(x), None, Modifiers::default());
                assert_eq!(HEARD.take()[..1], [ENDS_THE_PULL]);
            }
        });
    }

    fn taken_by_the_system(cx: &mut VisualTestContext) {
        cx.simulate_mouse_up(point(px(-1.), px(-1.)), MouseButton::Left, Modifiers::default());
        cx.simulate_event(MouseExitEvent { position: at(479.), pressed_button: None, modifiers: Modifiers::default() });
    }

    #[test]
    fn a_pull_lasts_when_the_system_takes_the_pointer() {
        wm::loom_host_bare_window(0);
        with_window(|cx, _release| {
            cx.simulate_mouse_down(at(479.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [PULLS, 5]);
            taken_by_the_system(cx);
            assert_eq!(HEARD.take(), [3]);
            cx.simulate_mouse_move(at(470.), None, Modifiers::default());
            assert_eq!(HEARD.take(), [ENDS_THE_PULL, 0]);
        });
    }

    #[test]
    fn a_move_lasts_when_the_system_takes_the_pointer() {
        for is_told_by_the_pointer in [false, true] {
            carried(|cx, release| {
                taken_by_the_system(cx);
                wait(cx);
                assert_eq!(HEARD.take(), [3]);
                cx.simulate_resize(size(px(500.), px(320.)));
                if is_told_by_the_pointer {
                    cx.simulate_mouse_move(at(100.), None, Modifiers::default());
                    assert_eq!(HEARD.take(), [LETS_GO, 2, 0]);
                } else {
                    release.send(()).unwrap();
                    cx.run_until_parked();
                    assert_eq!(HEARD.take(), [LETS_GO, 2]);
                }
                assert_eq!(RELEASED.get(), (100., 100.));
            });
        }
    }

    #[test]
    fn a_press_that_the_system_takes_is_cancelled_on_windows() {
        with_window(|cx, _release| {
            for _ in 0..2 {
                cx.simulate_mouse_down(at(300.), MouseButton::Left, Modifiers::default());
                cx.simulate_mouse_move(at(320.), LEFT, Modifiers::default());
                assert_eq!(HEARD.take(), [1, 0]);
                taken_by_the_system(cx);
                assert_eq!(HEARD.take(), [ENDS_A_TAKEN_PRESS, 3]);
                cx.simulate_mouse_move(at(320.), None, Modifiers::default());
                assert_eq!(HEARD.take(), [0]);
            }
            cx.simulate_mouse_down(at(300.), MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(at(-1.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [1, 2]);
            assert_eq!(RELEASED.get(), (-1., 100.));
        });
    }

    #[test]
    fn a_double_click_carries_a_window_that_the_app_drags() {
        with_window(|cx, _release| {
            let press = MouseDownEvent { position: at(100.), button: MouseButton::Left, click_count: 2, ..Default::default() };
            cx.simulate_event(press);
            assert_eq!(HEARD.take(), [1, HOLDS]);
        });
    }

    #[test]
    fn an_ordinary_window_is_moved_and_resized_without_a_hold() {
        IS_ORDINARY.set(true);
        wm::loom_host_limit_window(0, LoomHostLimits { least_width: 300., least_height: 200., ..Default::default() });
        with_window(|cx, release| {
            wm::tests::HELD.set(Some(true));
            cx.simulate_mouse_down(at(100.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [1]);
            taken_by_the_system(cx);
            assert_eq!(HEARD.take(), [ENDS_A_TAKEN_PRESS, 3]);
            if !cfg!(target_os = "windows") {
                assert_eq!(RELEASED.get(), (-1., -1.));
            }
            cx.simulate_mouse_down(at(100.), MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_move(at(120.), LEFT, Modifiers::default());
            cx.simulate_mouse_move(at(120.), None, Modifiers::default());
            assert_eq!(HEARD.take(), [1, 0, 4, 0]);
            cx.update(|window, cx| resize(ResizeEdge::Right, window, cx));
            cx.simulate_resize(size(px(500.), px(320.)));
            wait(cx);
            assert_eq!(HEARD.take(), NOTHING);
            assert!(!release.is_canceled());
            assert!(HOLD.with_borrow(Option::is_none));
        });
        IS_ORDINARY.set(false);
    }

    fn with_two(check: impl FnOnce(&mut VisualTestContext, AnyWindowHandle)) {
        carried(|cx, _release| {
            let second = cx.cx.open_window(size(px(480.), px(320.)), screen_view).into();
            cx.run_until_parked();
            HEARD.take();
            check(cx, second);
            panes::closed(1);
            second.update(cx, |_, window, _| window.remove_window()).unwrap();
        });
    }

    #[test]
    fn a_release_over_another_window_ends_the_move_of_the_first() {
        with_two(|cx, second| {
            let event = MouseMoveEvent { position: at(300.), ..Default::default() };
            dispatch(second, gpui::PlatformInput::MouseMove(event), cx);
            assert_eq!(HEARD.take(), [OF_THE_SECOND, LETS_GO, 2]);
            let event = MouseUpEvent { position: at(300.), button: MouseButton::Left, click_count: 1, ..Default::default() };
            dispatch(second, gpui::PlatformInput::MouseUp(event), cx);
            assert_eq!(HEARD.take(), NOTHING);
        });
    }

    #[test]
    fn a_window_sized_during_a_press_in_another_leaves_the_release_to_it() {
        with_window(|cx, _release| {
            let second: AnyWindowHandle = cx.cx.open_window(size(px(480.), px(320.)), screen_view).into();
            wm::loom_host_limit_window(1, LoomHostLimits { most_width: 600., ..Default::default() });
            cx.run_until_parked();
            cx.simulate_mouse_down(at(300.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [1]);
            wm::tests::HELD.set(Some(true));
            VisualTestContext::from_window(second, cx).simulate_resize(size(px(500.), px(320.)));
            assert_eq!(HEARD.take(), [OF_THE_SECOND + PULLS]);
            cx.simulate_mouse_up(at(300.), MouseButton::Left, Modifiers::default());
            assert_eq!(HEARD.take(), [2, OF_THE_SECOND + ENDS_THE_PULL]);
            panes::closed(1);
            second.update(cx, |_, window, _| window.remove_window()).unwrap();
        });
    }

    #[test]
    fn a_release_heard_by_another_window_is_told_once() {
        with_two(|cx, second| {
            let event = MouseUpEvent { position: at(300.), button: MouseButton::Left, click_count: 1, ..Default::default() };
            dispatch(second, gpui::PlatformInput::MouseUp(event), cx);
            assert_eq!(HEARD.take(), [LETS_GO, 2]);
        });
    }

    #[test]
    fn a_window_that_the_app_drags_ends_the_move_of_another() {
        with_two(|cx, second| {
            let _next = next_release();
            second.update(cx, |_, window, cx| {
                panes::enter(window);
                start(window, cx);
            })
            .unwrap();
            cx.run_until_parked();
            assert_eq!(HEARD.take(), [OF_THE_SECOND + HOLDS, LETS_GO, 2]);
        });
    }

    #[test]
    fn a_hold_lasts_at_every_scale_of_the_interface() {
        for percent in (50..=200).step_by(5) {
            for carries in [true, false] {
                wm::loom_host_limit_window(0, LoomHostLimits { most_width: 600., ..Default::default() });
                with_window(|cx, _release| {
                    cx.update(|window, cx| window.set_content_scale(percent as f32 / 100., cx));
                    cx.run_until_parked();
                    if carries {
                        cx.simulate_mouse_down(at(60.), MouseButton::Left, Modifiers::default());
                    } else {
                        cx.update(|window, cx| resize(ResizeEdge::Right, window, cx));
                    }
                    HEARD.take();
                    taken_by_the_system(cx);
                    assert_eq!(HEARD.take(), [3], "{percent} % {carries}");
                });
            }
        }
    }
}
