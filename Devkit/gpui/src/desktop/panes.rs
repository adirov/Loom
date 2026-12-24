use super::{access, drops, field, group, held_keys, media, pinch, place, pointer, shader, stage, surface, window};
use gpui::{AnyWindowHandle, App, Window};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    mem::take,
};

#[derive(Default)]
struct Kept {
    access: access::Kept,
    drops: drops::Kept,
    field: field::Kept,
    group: group::Kept,
    held_keys: held_keys::Kept,
    pinch: pinch::Kept,
    place: place::Kept,
    pixels: media::PixelCache,
    pointer: pointer::Pointer,
    shader: shader::Store,
    stage: stage::Stage,
    surface: surface::Kept,
    window: window::Kept,
}

impl Kept {
    fn swap(&mut self) {
        access::swap(&mut self.access);
        drops::swap(&mut self.drops);
        field::swap(&mut self.field);
        group::swap(&mut self.group);
        held_keys::swap(&mut self.held_keys);
        pinch::swap(&mut self.pinch);
        place::swap(&mut self.place);
        media::swap(&mut self.pixels);
        pointer::swap(&mut self.pointer);
        shader::swap(&mut self.shader);
        stage::swap(&mut self.stage);
        surface::swap(&mut self.surface);
        window::swap(&mut self.window);
    }
}

struct Pane {
    id: u32,
    window: AnyWindowHandle,
    active: bool,
    visible: bool,
    shielded: bool,
}

pub struct Asked {
    pub id: u32,
    pub title: String,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy)]
struct Hooks {
    shown: extern "C" fn(u32),
    closed: extern "C" fn(u32),
}

thread_local! {
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static CURRENT: Cell<u32> = const { Cell::new(0) };
    static FRONT: Cell<u32> = const { Cell::new(0) };
    static OPEN: RefCell<Vec<Pane>> = const { RefCell::new(Vec::new()) };
    static KEPT: RefCell<HashMap<u32, Kept>> = RefCell::default();
    static ASKED: RefCell<Vec<Asked>> = const { RefCell::new(Vec::new()) };
    static OPENING: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static CLOSING: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

pub fn current() -> u32 {
    CURRENT.get()
}

pub fn is_open(id: u32) -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == id))
}

pub fn free() -> u32 {
    OPEN.with_borrow(|open| open.iter().map(|pane| pane.id + 1).max().unwrap_or(0))
}

pub fn windows() -> Vec<AnyWindowHandle> {
    OPEN.with_borrow(|open| open.iter().map(|pane| pane.window).collect())
}

pub fn opened(id: u32, window: &Window) {
    #[cfg(target_os = "windows")]
    super::window_handle::opened(id, window);
    OPENING.with_borrow_mut(|opening| opening.retain(|opening| *opening != id));
    let pane = Pane { id, window: window.window_handle(), active: false, visible: true, shielded: false };
    let first = OPEN.with_borrow_mut(|open| {
        open.push(pane);
        open.len() == 1
    });
    if first {
        FRONT.set(id);
        if CURRENT.replace(id) != id {
            shown(id);
        }
    } else {
        select(id);
    }
}

pub fn closed(id: u32) {
    #[cfg(target_os = "windows")]
    super::window_handle::closed(id);
    let (shielded, next) = OPEN.with_borrow_mut(|open| {
        let Some(at) = open.iter().position(|pane| pane.id == id) else { return (false, None) };
        let shielded = open.remove(at).shielded;
        (shielded, open.iter().find(|pane| pane.id == FRONT.get()).or(open.last()).map(|pane| pane.id))
    });
    if let Some(next) = next {
        if FRONT.get() == id {
            FRONT.set(next);
        }
        if CURRENT.get() == id {
            select(next);
        }
        drop(KEPT.with_borrow_mut(|kept| kept.remove(&id)));
        if shielded {
            window::loom_host_shield(OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == CURRENT.get() && pane.shielded)));
            window::loom_host_signal();
        }
        gone(id);
    }
}

pub fn failed(id: u32) {
    OPENING.with_borrow_mut(|opening| opening.retain(|opening| *opening != id));
    CLOSING.with_borrow_mut(|closing| closing.retain(|closing| *closing != id));
    if !is_open(id) {
        gone(id);
    }
}

fn gone(id: u32) {
    if let Some(hooks) = HOOKS.get() {
        (hooks.closed)(id);
    }
}

fn shown(id: u32) {
    if let Some(hooks) = HOOKS.get() {
        (hooks.shown)(id);
    }
}

fn select(id: u32) {
    let old = CURRENT.get();
    if old == id || !is_open(id) {
        return;
    }
    let mut kept = KEPT.with_borrow_mut(|kept| kept.remove(&id)).unwrap_or_default();
    kept.swap();
    KEPT.with_borrow_mut(|all| all.insert(old, kept));
    CURRENT.set(id);
    shown(id);
}

pub fn enter(window: &Window) {
    let handle = window.window_handle();
    let id = OPEN.with_borrow(|open| match open.as_slice() {
        [] | [_] => None,
        open => open.iter().find(|pane| pane.window == handle).map(|pane| pane.id),
    });
    if let Some(id) = id {
        select(id);
    }
}

pub fn enter_front() {
    select(FRONT.get());
}

pub fn report(window: &Window) -> (bool, bool) {
    let (handle, active, visible) = (window.window_handle(), window.is_window_active(), window.is_visible());
    OPEN.with_borrow_mut(|open| {
        if let Some(pane) = open.iter_mut().find(|pane| pane.window == handle) {
            (pane.active, pane.visible) = (active, visible);
            if active {
                FRONT.set(pane.id);
            }
        }
        (open.iter().any(|pane| pane.active), open.iter().any(|pane| pane.visible))
    })
}

#[ffi_export]
pub fn loom_window_hidden(id: u32) -> bool {
    OPEN.with_borrow(|open| open.iter().any(|pane| pane.id == id && !pane.visible))
}

pub fn shield(wanted: bool) -> bool {
    OPEN.with_borrow_mut(|open| {
        if let Some(pane) = open.iter_mut().find(|pane| pane.id == CURRENT.get()) {
            pane.shielded = wanted;
        }
        wanted || open.iter().any(|pane| pane.shielded)
    })
}

pub fn share_requests() {
    KEPT.with_borrow_mut(|kept| kept.values_mut().for_each(|kept| window::share(&mut kept.window)));
}

pub fn settle_others(cx: &mut App) {
    let waiting = KEPT.with_borrow(|kept| kept.iter().filter(|(_, kept)| kept.window.waits()).map(|(id, _)| *id).collect::<Vec<_>>());
    for id in waiting {
        let Some(handle) = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == id).map(|pane| pane.window)) else { continue };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| window::settle(window, cx));
        });
    }
}

pub fn asked() -> Vec<Asked> {
    let asked = ASKED.with_borrow_mut(take);
    OPENING.with_borrow_mut(|opening| opening.extend(asked.iter().map(|asked| asked.id)));
    asked
}

pub fn close_asked(cx: &mut App) {
    for id in CLOSING.with_borrow_mut(take) {
        let handle = OPEN.with_borrow(|open| open.iter().find(|pane| pane.id == id).map(|pane| pane.window));
        if let Some(handle) = handle {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        } else if OPENING.with_borrow(|opening| opening.contains(&id)) {
            CLOSING.with_borrow_mut(|closing| closing.push(id));
        } else if ASKED.with_borrow_mut(|asked| asked.iter().position(|asked| asked.id == id).map(|at| asked.remove(at))).is_some() {
            gone(id);
        }
    }
}

#[ffi_export]
pub fn loom_host_on_window(shown: extern "C" fn(u32), closed: extern "C" fn(u32)) {
    HOOKS.set(Some(Hooks { shown, closed }));
}

#[ffi_export]
pub fn loom_host_open_window(id: u32, title: char_p::Ref<'_>, width: f32, height: f32) {
    ASKED.with_borrow_mut(|asked| asked.push(Asked { id, title: title.to_str().to_owned(), width, height }));
    window::loom_host_signal();
}

#[ffi_export]
pub fn loom_host_close_window(id: u32) {
    CLOSING.with_borrow_mut(|closing| closing.push(id));
    window::loom_host_signal();
}

#[ffi_export]
pub fn loom_host_select_window(id: u32) -> u32 {
    let old = CURRENT.get();
    select(id);
    old
}

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use gpui::{
        AppContext, InputHandler, KeyDownEvent, KeyUpEvent, Keystroke, MouseMoveEvent, PlatformInput, TestAppContext, VisualTestContext, point, px, size,
    };

    #[derive(Debug, PartialEq)]
    enum Got {
        Frame(u32, f32),
        Move(u32, f32),
        Key(u32),
        Text(u32, u32),
        Up(u32),
        Shown(u32),
        Closed(u32),
    }

    thread_local! {
        static GOT: RefCell<Vec<Got>> = RefCell::default();
        static ASKS: Cell<Option<u32>> = const { Cell::new(None) };
    }

    fn got(value: Got) {
        GOT.with_borrow_mut(|got| got.push(value));
    }

    extern "C" fn frame(width: f32, _: f32, _: f32, _: f64) {
        got(Got::Frame(current(), width));
    }
    extern "C" fn mouse(_: u32, x: f32, _: f32, _: u32, _: u32, _: u32) {
        got(Got::Move(current(), x));
        if let Some(id) = ASKS.take() {
            let old = loom_host_select_window(id);
            window::loom_host_redraw();
            loom_host_select_window(old);
        }
    }
    extern "C" fn scroll(_: f32, _: f32, _: f32, _: f32, _: bool) {}
    extern "C" fn key(_: u32, _: u32, _: u32) {
        got(Got::Key(current()));
    }
    extern "C" fn edited(_: u32, session: u32, _: u32, _: u32, _: char_p::Raw, _: u32, _: u32) {
        got(Got::Text(current(), session));
    }
    extern "C" fn released(_: char_p::Raw) {
        got(Got::Up(current()));
    }
    extern "C" fn place(_: u32, _: u32, _: u32) -> field::LoomHostRect {
        field::LoomHostRect::default()
    }
    extern "C" fn index(_: u32, _: f32, _: f32) -> u32 {
        u32::MAX
    }
    extern "C" fn shown(id: u32) {
        got(Got::Shown(id));
    }
    extern "C" fn closed(id: u32) {
        got(Got::Closed(id));
    }

    fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn two(test: impl FnOnce(&mut TestAppContext, AnyWindowHandle, AnyWindowHandle)) {
        let _guard = media::tests::exclusive();
        surface::recycle();
        window::install_hooks(frame, mouse, scroll, key);
        field::loom_host_text_input(edited, place, index);
        loom_host_on_window(shown, closed);
        let mut cx = TestAppContext::builder().with_text_system(gpui_platform::current_text_system()).build();
        let first = cx.open_window(size(px(480.), px(320.)), window::screen_view).into();
        let second = cx.open_window(size(px(300.), px(200.)), window::screen_view).into();
        draw(&mut cx, first);
        draw(&mut cx, second);
        GOT.take();
        test(&mut cx, first, second);
        drop(cx);
        HOOKS.set(None);
        GOT.take();
        assert_eq!(surface::live(), 0);
        assert!(windows().is_empty() && KEPT.with_borrow(HashMap::is_empty));
    }

    fn moves(cx: &mut TestAppContext, window: AnyWindowHandle, x: f32) {
        let event = MouseMoveEvent { position: point(px(x), px(10.)), pressed_button: None, modifiers: Default::default() };
        cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(event), cx)).unwrap();
    }

    fn types(cx: &mut TestAppContext, window: AnyWindowHandle) {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse("w->w").unwrap(), cx);
        })
        .unwrap();
    }

    #[test]
    fn events_and_frames_belong_to_their_window() {
        two(|cx, first, second| {
            moves(cx, first, 7.);
            moves(cx, second, 9.);
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Move(0, 7.), Got::Shown(1), Got::Move(1, 9.)]);
            draw(cx, first);
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Frame(0, 480.)]);
            assert_eq!(surface::snapshot().width, 480.);
            draw(cx, second);
            assert_eq!(GOT.take(), [Got::Shown(1), Got::Frame(1, 300.)]);
            assert_eq!(surface::snapshot().width, 300.);
        });
    }

    #[test]
    fn only_an_open_window_out_of_sight_is_hidden() {
        two(|cx, first, _| {
            assert_eq!([0, 1, 2].map(|id| loom_window_hidden(id)), [false; 3]);
            OPEN.with_borrow_mut(|open| open[1].visible = false);
            assert_eq!([0, 1, 2].map(|id| loom_window_hidden(id)), [false, true, false]);
            cx.update_window(first, |_, window, _| report(window)).unwrap();
            assert_eq!([0, 1, 2].map(|id| loom_window_hidden(id)), [false, true, false]);
        });
    }

    #[test]
    fn a_photo_does_not_shrink_under_a_window_that_still_shows_it() {
        use media::tests::{Photo, is_reading, kept, leave, paint_scaled, wait_until};
        two(|cx, _, second| {
            let photo = Photo::new("two-windows", 800, 600);
            let id = photo.open();
            loom_host_select_window(0);
            wait_until(|| paint_scaled(id, 100., 1.));
            assert_eq!(kept(id), Some((100, 75)));
            loom_host_select_window(1);
            assert!(paint_scaled(id, 350., 2.));
            wait_until(|| kept(id) == Some((800, 600)));
            loom_host_select_window(0);
            assert!(paint_scaled(id, 100., 1.));
            leave();
            assert!(!is_reading(id));
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            loom_host_select_window(0);
            leave();
            assert!(is_reading(id));
            wait_until(|| !is_reading(id));
            assert_eq!(kept(id), Some((100, 75)));
            media::reset();
        });
    }

    #[test]
    fn text_goes_to_the_field_of_its_window() {
        two(|cx, first, second| {
            loom_host_select_window(0);
            field::loom_host_field(4, c"abc".into(), false, 0, 0, u32::MAX, u32::MAX, 0., 0., 1., 16.);
            cx.update_window(first, |_, window, cx| window::settle(window, cx)).unwrap();
            draw(cx, first);
            draw(cx, second);
            assert!(!field::active());
            GOT.take();
            types(cx, second);
            types(cx, first);
            let texts = GOT.take().into_iter().filter(|got| matches!(got, Got::Text(..))).collect::<Vec<_>>();
            assert_eq!(texts, [Got::Text(1, 0), Got::Text(0, 4)]);
            assert!(field::active());
        });
    }

    #[test]
    fn a_held_key_is_released_in_its_window() {
        two(|cx, first, second| {
            held_keys::loom_host_on_key_up(released);
            let keystroke = Keystroke::parse("w->w").unwrap();
            let down = KeyDownEvent { keystroke: keystroke.clone(), is_held: false, prefer_character_input: false };
            let up = KeyUpEvent { keystroke };
            let mut send = |window: AnyWindowHandle, event| cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx)).unwrap();
            send(first, PlatformInput::KeyDown(down));
            GOT.take();
            send(second, PlatformInput::KeyUp(up.clone()));
            assert_eq!(GOT.take(), [Got::Shown(1)]);
            send(first, PlatformInput::KeyUp(up));
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Up(0)]);
        });
    }

    #[test]
    fn a_field_is_asked_in_its_window_after_another_one_drew() {
        two(|cx, first, second| {
            loom_host_select_window(0);
            field::loom_host_field(4, c"abc".into(), false, 1, 2, 0, 1, 0., 0., 1., 16.);
            cx.update_window(first, |_, window, cx| window::settle(window, cx)).unwrap();
            let asks: [fn(&mut field::Session, &mut Window, &mut App) -> bool; 7] = [
                |field, window, cx| field.accepts_text_input(window, cx),
                |field, window, cx| field.selected_text_range(false, window, cx).is_some_and(|found| found.range == (1..2)),
                |field, window, cx| field.marked_text_range(window, cx) == Some(0..1),
                |field, window, cx| field.text_for_range(0..2, &mut None, window, cx).as_deref() == Some("ab"),
                |field, window, cx| field.text_length_utf16(window, cx) == Some(3),
                |field, window, cx| field.bounds_for_range(0..1, window, cx).is_none() && current() == 0,
                |field, window, cx| field.character_index_for_point(point(px(1.), px(1.)), window, cx).is_none() && current() == 0,
            ];
            for (index, ask) in asks.into_iter().enumerate() {
                draw(cx, second);
                assert_eq!(current(), 1);
                assert!(cx.update_window(first, |_, window, cx| ask(&mut field::Session(4), window, cx)).unwrap(), "{index}");
            }
        });
    }

    #[test]
    fn a_window_closed_before_it_opens_is_reported_and_stays_closed() {
        two(|cx, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100.);
            loom_host_close_window(7);
            cx.update(|cx| {
                close_asked(cx);
                window::open_asked(cx);
            });
            cx.run_until_parked();
            assert_eq!(GOT.take(), [Got::Closed(7)]);
            assert_eq!(windows().len(), 2);
        });
    }

    #[test]
    fn a_window_closed_while_it_opens_closes_once_it_is_open() {
        two(|cx, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100.);
            asked();
            loom_host_close_window(7);
            cx.update(close_asked);
            assert!(GOT.take().is_empty());
            let late: AnyWindowHandle = cx.open_window(size(px(200.), px(100.)), |window, cx| window::pane_view(7, window, cx)).into();
            assert!(is_open(7));
            cx.update(close_asked);
            cx.run_until_parked();
            assert!(GOT.take().contains(&Got::Closed(7)));
            assert!(!is_open(7) && !windows().contains(&late));
        });
    }

    #[test]
    fn a_window_closed_right_after_it_was_asked_for_leaves_nothing() {
        two(|cx, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100.);
            cx.update(window::open_asked);
            loom_host_close_window(7);
            cx.update(close_asked);
            cx.run_until_parked();
            assert_eq!(GOT.take().iter().filter(|got| **got == Got::Closed(7)).count(), 1);
            assert_eq!(windows().len(), 2);
            assert!(OPENING.with_borrow(Vec::is_empty) && CLOSING.with_borrow(Vec::is_empty));
        });
    }

    #[test]
    fn a_window_that_fails_to_open_is_reported() {
        two(|_, _, _| {
            loom_host_open_window(7, c"Late".into(), 200., 100.);
            asked();
            loom_host_close_window(7);
            failed(7);
            assert_eq!(GOT.take(), [Got::Closed(7)]);
            assert!(OPENING.with_borrow(Vec::is_empty) && CLOSING.with_borrow(Vec::is_empty));
        });
    }

    #[test]
    fn a_request_for_another_window_is_settled_there() {
        two(|cx, first, second| {
            ASKS.set(Some(1));
            moves(cx, first, 7.);
            cx.run_until_parked();
            assert!(KEPT.with_borrow(|kept| kept.values().all(|kept| !kept.window.waits())));
            assert_eq!(current(), 1);
            cx.update_window(second, |_, window, cx| window.run_next_frame_callbacks(cx)).unwrap();
            assert!(GOT.take().contains(&Got::Frame(1, 300.)));
        });
    }

    #[test]
    fn closing_a_window_leaves_the_other_as_it_was() {
        two(|cx, first, second| {
            moves(cx, second, 9.);
            GOT.take();
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert_eq!(GOT.take(), [Got::Shown(0), Got::Closed(1)]);
            assert_eq!((surface::live(), current(), is_open(1)), (1, 0, false));
            assert_eq!(surface::snapshot().width, 480.);
            draw(cx, first);
            assert_eq!(GOT.take(), [Got::Frame(0, 480.)]);
        });
    }

    #[test]
    fn the_first_window_can_close_before_the_second() {
        two(|cx, first, second| {
            moves(cx, first, 9.);
            GOT.take();
            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert_eq!(GOT.take(), [Got::Shown(1), Got::Closed(0)]);
            draw(cx, second);
            assert_eq!(GOT.take(), [Got::Frame(1, 300.)]);
        });
    }

    #[test]
    fn one_protected_window_shields_the_program_until_it_closes() {
        two(|cx, _, second| {
            loom_host_select_window(1);
            assert!(shield(true));
            loom_host_select_window(0);
            assert!(shield(false));
            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(!shield(false));
        });
    }

    #[test]
    fn one_accessible_window_stays_active_while_both_draw() {
        #[cfg(target_os = "windows")]
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[cfg(target_os = "windows")]
        static CHANGES: AtomicUsize = AtomicUsize::new(0);

        #[cfg(target_os = "windows")]
        extern "C" fn on_change() {
            CHANGES.fetch_add(1, Ordering::SeqCst);
        }

        two(|cx, first, second| {
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            {
                CHANGES.store(0, Ordering::SeqCst);
                assert!(super::super::assistive::loom_assistive_observe(on_change));
            }
            let first_view = VisualTestContext::from_window(first, cx);
            first_view.simulate_accessibility_activation();

            draw(cx, first);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            draw(cx, second);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            draw(cx, first);
            draw(cx, second);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            cx.update_window(second, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            {
                assert_eq!(CHANGES.load(Ordering::SeqCst), 2);
                super::super::assistive::loom_assistive_stop();
            }
        });
        assert!(!access::is_active());
    }

    #[test]
    fn closing_the_only_accessible_window_clears_activity_while_another_stays_open() {
        #[cfg(target_os = "windows")]
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[cfg(target_os = "windows")]
        static CHANGES: AtomicUsize = AtomicUsize::new(0);

        #[cfg(target_os = "windows")]
        extern "C" fn on_change() {
            CHANGES.fetch_add(1, Ordering::SeqCst);
        }

        two(|cx, first, second| {
            #[cfg(target_os = "windows")]
            {
                CHANGES.store(0, Ordering::SeqCst);
                assert!(super::super::assistive::loom_assistive_observe(on_change));
            }
            let first_view = VisualTestContext::from_window(first, cx);
            first_view.simulate_accessibility_activation();

            draw(cx, first);
            draw(cx, second);
            assert!(access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 1);

            cx.update_window(first, |_, window, _| window.remove_window()).unwrap();
            cx.run_until_parked();
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            assert_eq!(CHANGES.load(Ordering::SeqCst), 2);

            draw(cx, second);
            assert!(!access::is_active());
            #[cfg(target_os = "windows")]
            {
                assert_eq!(CHANGES.load(Ordering::SeqCst), 2);
                super::super::assistive::loom_assistive_stop();
            }
        });
        assert!(!access::is_active());
    }
}
