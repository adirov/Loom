use super::{panes, pointer, window};
use gpui::{AnyWindowHandle, MouseButton, MouseDownEvent, Pixels, Point, Window};
use safer_ffi::prelude::*;
use std::cell::Cell;

const REST: f32 = 6.;
const PACE: f32 = 30.;
const FASTEST: f32 = 7200.;
const HOLD: f64 = 0.22;
const UP_AND_DOWN: u32 = 19;
const UP: u32 = 20;
const DOWN: u32 = 21;

#[derive(Clone, Copy)]
pub(super) struct Press {
    window: AnyWindowHandle,
    at: Point<Pixels>,
    since: f64,
    seen: f64,
    cursor: u32,
}

thread_local! {
    pub(super) static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
    static SCROLLS: Cell<Option<extern "C" fn(f32, f32) -> bool>> = const { Cell::new(None) };
}

fn speed(way: f32) -> f32 {
    ((way.abs() - REST).max(0.) * PACE).min(FASTEST).copysign(way)
}

fn cursor(speed: f32) -> u32 {
    if speed == 0. {
        UP_AND_DOWN
    } else if speed < 0. {
        UP
    } else {
        DOWN
    }
}

pub fn is_on() -> bool {
    PRESS.get().is_some()
}

pub fn pressed(e: &MouseDownEvent, window: &mut Window) {
    let wanted = cfg!(target_os = "windows") && e.button == MouseButton::Middle;
    if wanted && SCROLLS.get().is_some_and(|scrolls| scrolls(e.position.x.into(), e.position.y.into())) {
        let time = window::now();
        PRESS.set(Some(Press { window: window.window_handle(), at: e.position, since: time, seen: time, cursor: UP_AND_DOWN }));
        pointer::loom_cursor_hold(UP_AND_DOWN);
        follow(time, window);
    }
}

pub fn released(button: MouseButton) {
    if button == MouseButton::Middle && PRESS.get().is_some_and(|press| window::now() - press.since >= HOLD) {
        stop();
    }
}

pub fn stop() -> bool {
    let was_on = PRESS.take().is_some();
    if was_on {
        pointer::loom_cursor_release();
    }
    was_on
}

fn follow(since: f64, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        panes::enter(window);
        let Some(press) = PRESS.get().filter(|press| press.since == since && press.window == window.window_handle()) else { return };
        let time = window::now();
        let speed = speed((window.mouse_position().y - press.at.y).into());
        let way = speed * (time - press.seen) as f32;
        let cursor = cursor(speed);
        PRESS.set(Some(Press { seen: time, cursor, ..press }));
        if cursor != press.cursor {
            pointer::loom_cursor_hold(cursor);
        }
        if way != 0. {
            window::turn_wheel(press.at, -way);
            window::settle(window, cx);
        }
        follow(since, window);
    });
}

#[ffi_export]
pub fn loom_host_on_wheel_press(scrolls: extern "C" fn(f32, f32) -> bool) {
    SCROLLS.set(Some(scrolls));
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use crate::desktop::media;
    use gpui::{AppContext, CursorStyle, Modifiers, MouseMoveEvent, MouseUpEvent, PlatformInput, TestAppContext, point, px, size};
    use std::cell::RefCell;

    thread_local! {
        static TURNED: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
        static MOVED: Cell<u32> = const { Cell::new(0) };
    }

    extern "C" fn frame(_: f32, _: f32, _: f32, _: f64) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {}
    extern "C" fn mouse(kind: u32, _: f32, _: f32, _: u32, _: u32, _: u32) {
        MOVED.set(MOVED.get() + u32::from(kind == 0));
    }
    extern "C" fn scroll(x: f32, y: f32, dx: f32, dy: f32, precise: bool) {
        assert_eq!((x, y, dx, precise), (50., 100., 0., false));
        TURNED.with_borrow_mut(|turned| turned.push(dy));
    }
    extern "C" fn scrolls(_: f32, y: f32) -> bool {
        y >= 40.
    }

    #[test]
    fn the_speed_grows_with_the_way_from_the_press() {
        assert_eq!([0., 6., -6., 7., -16., 9000.].map(speed), [0., 0., 0., 30., -300., 7200.]);
    }

    #[test]
    fn the_cursor_shows_where_the_page_goes() {
        assert_eq!([0., 30., -300.].map(|speed| pointer::style(cursor(speed))), [CursorStyle::ScrollUpDown, CursorStyle::ScrollDown, CursorStyle::ScrollUp]);
    }

    #[test]
    fn a_pressed_wheel_scrolls_until_the_next_press_or_the_release_of_a_long_one() {
        let _guard = media::tests::exclusive();
        window::install_hooks(frame, mouse, scroll, key);
        loom_host_on_wheel_press(scrolls);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let handle = cx.open_window(size(px(480.), px(320.)), window::screen_view).into();
        cx.update_window(handle, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        cx.run_until_parked();
        let send = |cx: &mut TestAppContext, time: f64, event: PlatformInput| {
            window::set_test_time(Some(time));
            cx.update_window(handle, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
        };
        let press = |button, y: f32| {
            PlatformInput::MouseDown(MouseDownEvent { button, position: point(px(50.), px(y)), modifiers: Modifiers::default(), click_count: 1, first_mouse: false })
        };
        let release = |button, y: f32| PlatformInput::MouseUp(MouseUpEvent { button, position: point(px(50.), px(y)), modifiers: Modifiers::default(), click_count: 1 });
        let to = |y: f32| PlatformInput::MouseMove(MouseMoveEvent { position: point(px(50.), px(y)), pressed_button: None, modifiers: Modifiers::default() });
        let pass = |cx: &mut TestAppContext, time: f64| {
            window::set_test_time(Some(time));
            cx.update_window(handle, |_, window, cx| window.run_next_frame_callbacks(cx)).unwrap();
            TURNED.take().into_iter().map(f32::round).collect::<Vec<_>>()
        };

        let shown = || PRESS.get().unwrap().cursor;

        send(&mut cx, 1., press(MouseButton::Middle, 20.));
        assert!(!is_on());

        send(&mut cx, 1., press(MouseButton::Middle, 100.));
        send(&mut cx, 1.1, release(MouseButton::Middle, 100.));
        assert!(pass(&mut cx, 1.1).is_empty());
        assert_eq!(shown(), UP_AND_DOWN);
        MOVED.set(0);
        send(&mut cx, 1.1, to(116.));
        assert_eq!(pass(&mut cx, 1.2), [-30.]);
        assert_eq!(shown(), DOWN);
        send(&mut cx, 1.2, to(64.));
        assert_eq!(pass(&mut cx, 1.3), [90.]);
        assert_eq!(shown(), UP);
        assert_eq!(MOVED.get(), 0);
        send(&mut cx, 1.3, press(MouseButton::Left, 64.));
        assert!(!is_on());
        assert!(pass(&mut cx, 1.4).is_empty());

        send(&mut cx, 2., press(MouseButton::Middle, 100.));
        send(&mut cx, 2.1, to(116.));
        assert_eq!(pass(&mut cx, 2.3), [-90.]);
        send(&mut cx, 2.4, release(MouseButton::Middle, 116.));
        assert!(!is_on());
        assert!(pass(&mut cx, 2.5).is_empty());

        let other = cx.open_window(size(px(320.), px(240.)), window::screen_view).into();
        cx.update_window(other, |_, window, cx| window.draw(cx).clear(cx)).unwrap();
        cx.run_until_parked();
        send(&mut cx, 3., press(MouseButton::Middle, 100.));
        send(&mut cx, 3.1, release(MouseButton::Middle, 100.));
        assert!(is_on());
        MOVED.set(0);
        cx.update_window(other, |_, window, cx| window.dispatch_event(to(80.), cx)).unwrap();
        assert_eq!(MOVED.get(), 1);
        assert!(!is_on());
        send(&mut cx, 3.1, to(116.));
        assert_eq!(pass(&mut cx, 3.2), [-60.]);
        cx.update_window(handle, |_, window, _| window.remove_window()).unwrap();
        cx.run_until_parked();
        assert!(!is_on());

        window::set_test_time(None);
        SCROLLS.set(None);
        window::forget();
    }
}
