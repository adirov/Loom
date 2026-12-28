use super::{panes, window};
#[cfg(target_os = "windows")]
use super::processes;
#[cfg(target_os = "linux")]
use super::place;
use gpui::{App, Window};
#[cfg(target_os = "linux")]
use gpui::{Bounds, DevicePixels, Pixels};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
#[cfg(target_os = "windows")]
use winsafe::{HMONITOR, HWND, HwndPlace, POINT, RECT, SIZE, WINDOWPLACEMENT, co, prelude::*};

#[cfg(target_os = "linux")]
mod x11;

pub const MAIN: u32 = 0;
const PATIENCE: Duration = Duration::from_secs(3);
const LOGIN_PATIENCE: Duration = Duration::from_secs(10);

enum Way {
    #[cfg(target_os = "linux")]
    X11(x11::Withdrawn),
    #[cfg(target_os = "linux")]
    Minimized,
    #[cfg(any(target_os = "linux", target_os = "windows", test))]
    Unmapped,
    #[cfg(target_os = "windows")]
    Handle(u64),
    #[cfg(any(test, target_os = "macos"))]
    #[cfg_attr(not(test), allow(dead_code))]
    Test,
}

thread_local! {
    static WANTED: Cell<bool> = const { Cell::new(false) };
    static HIDES: Cell<bool> = const { Cell::new(false) };
    static HELD: Cell<bool> = const { Cell::new(false) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static TURN: Cell<u64> = const { Cell::new(0) };
    static WAITS: Cell<Option<u64>> = const { Cell::new(None) };
    static QUITS: Cell<bool> = const { Cell::new(false) };
    static STARTS_HIDDEN: Cell<bool> = const { Cell::new(false) };
    static FRESH: Cell<bool> = const { Cell::new(false) };
    static HIDDEN: RefCell<Option<Way>> = const { RefCell::new(None) };
}

static ICON: AtomicBool = AtomicBool::new(false);

#[ffi_export]
pub fn loom_host_stay_in_tray(wanted: bool) {
    WANTED.set(wanted);
    window::loom_host_signal();
}

#[ffi_export]
pub fn loom_host_start_hidden(wanted: bool) {
    STARTS_HIDDEN.set(wanted);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    X11,
    Wayland,
    Windows,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Unshown,
    Minimized,
    Shown,
}

fn kind_of(compositor: &str) -> Kind {
    match compositor {
        _ if cfg!(target_os = "windows") => Kind::Windows,
        "X11" => Kind::X11,
        "Wayland" => Kind::Wayland,
        _ => Kind::Other,
    }
}

fn start(kind: Kind, minimize: bool) -> Start {
    match kind {
        Kind::X11 | Kind::Windows => Start::Unshown,
        Kind::Wayland if minimize => Start::Minimized,
        Kind::Wayland | Kind::Other => Start::Shown,
    }
}

pub fn opens_main_unshown(compositor: &str) -> bool {
    STARTS_HIDDEN.get() && start(kind_of(compositor), false) == Start::Unshown
}

pub fn began(window: &Window, cx: &App) {
    begin(kind_of(cx.compositor_name()), window);
}

fn begin(kind: Kind, window: &Window) {
    if !STARTS_HIDDEN.take() {
        return;
    }
    let way = match start(kind, window.window_controls().minimize) {
        #[cfg(any(target_os = "linux", target_os = "windows", test))]
        Start::Unshown => Some(Way::Unmapped),
        #[cfg(target_os = "linux")]
        Start::Minimized => {
            window.minimize_window();
            Some(Way::Minimized)
        }
        _ => None,
    };
    FRESH.set(way.is_some());
    HIDDEN.replace(way);
    window::loom_host_signal();
}

#[ffi_export]
pub fn loom_host_hide_in_tray() -> bool {
    let hides = may_hide() && !is_hidden() && !QUITS.get();
    if hides {
        HIDES.set(true);
        window::loom_host_signal();
    }
    hides
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn icon_shown(shown: bool) {
    if ICON.swap(shown, Ordering::Relaxed) != shown {
        window::loom_host_signal();
    }
}

fn has_icon() -> bool {
    ICON.load(Ordering::Relaxed)
}

fn may_hide() -> bool {
    WANTED.get() && (has_icon() || panes::has_others(MAIN))
}

fn stays() -> bool {
    may_hide() && (has_icon() || HELD.get())
}

fn is_hidden() -> bool {
    HIDDEN.with_borrow(Option::is_some)
}

pub fn hides_current() -> bool {
    is_hidden() && panes::current() == MAIN
}

pub fn quits() {
    QUITS.set(true);
}

pub fn takes_close(pane: u32, window: &Window) -> bool {
    if pane != MAIN || !may_hide() || is_hidden() || QUITS.get() {
        return false;
    }
    let way = hide(window);
    HIDDEN.replace(way);
    HELD.set(!has_icon());
    is_hidden()
}

#[cfg(target_os = "linux")]
fn frame(window: &Window) -> Bounds<Pixels> {
    window.window_bounds().get_bounds()
}

fn hide(window: &Window) -> Option<Way> {
    #[cfg(test)]
    if HasWindowHandle::window_handle(window).is_err() {
        return Some(Way::Test);
    }
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xcb(handle) => x11::withdraw(handle.window.get(), frame(window)).map(Way::X11),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(handle) => x11::withdraw(handle.window as u32, frame(window)).map(Way::X11),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Wayland(_) if window.window_controls().minimize => {
            window.minimize_window();
            Some(Way::Minimized)
        }
        #[cfg(target_os = "windows")]
        RawWindowHandle::Win32(handle) => {
            let handle = handle.hwnd.get() as u64;
            processes::find(handle)?.ShowWindowAsync(co::SW::HIDE).ok().map(|()| Way::Handle(handle))
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn restored(frame: Bounds<Pixels>, window: &Window, cx: &App) -> Bounds<DevicePixels> {
    place::on_screen(frame, cx).to_device_pixels(window.scale_factor() / window.content_scale())
}

#[cfg(target_os = "windows")]
fn is_out_of_reach(window: &HWND, place: &WINDOWPLACEMENT) -> bool {
    const GRIP: i32 = 80;
    let frame = if window.IsIconic() { Ok(place.rcNormalPosition) } else { window.GetWindowRect() };
    frame.is_ok_and(|frame| {
        let inner = RECT { left: frame.left + GRIP, top: frame.top + GRIP, right: frame.right - GRIP, bottom: frame.bottom - GRIP };
        HMONITOR::MonitorFromRect(inner, co::MONITOR::DEFAULTTONULL) == HMONITOR::NULL
    })
}

#[cfg(target_os = "windows")]
fn return_to_a_monitor(window: &HWND) {
    const FAR: i32 = 30_000;
    let mut place = WINDOWPLACEMENT::default();
    if window.GetWindowPlacement(&mut place).is_err() || !is_out_of_reach(window, &place) {
        return;
    }
    let normal = place.rcNormalPosition;
    let _ = window.SetWindowPos(HwndPlace::None, POINT::with(FAR, normal.top), SIZE::default(), co::SWP::NOSIZE | co::SWP::NOZORDER | co::SWP::NOACTIVATE);
    place.rcNormalPosition = RECT { left: FAR, right: FAR + normal.right - normal.left, ..normal };
    let _ = window.SetWindowPlacement(&place);
}

fn show(window: &Window, cx: &App, asked: bool) {
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let _ = cx;
    let Some(way) = HIDDEN.take() else { return if asked { activate(window) } };
    let comes = match &way {
        #[cfg(target_os = "linux")]
        Way::X11(withdrawn) => withdrawn.map(restored(withdrawn.frame, window, cx)),
        #[cfg(target_os = "linux")]
        Way::Minimized => {
            window.activate_window();
            true
        }
        #[cfg(target_os = "windows")]
        Way::Handle(handle) => processes::find(*handle).is_some_and(|window| {
            let way = match (window.IsIconic(), asked) {
                (true, true) => co::SW::RESTORE,
                (true, false) => co::SW::SHOWNOACTIVATE,
                (false, true) => co::SW::SHOW,
                (false, false) => co::SW::SHOWNA,
            };
            let handle = *handle;
            cx.spawn(async move |_| processes::find(handle).iter().for_each(return_to_a_monitor)).detach();
            window.ShowWindowAsync(way).is_ok()
        }),
        #[cfg(any(target_os = "linux", target_os = "windows", test))]
        Way::Unmapped => {
            if !asked {
                window.activate_window();
            }
            true
        }
        #[cfg(any(test, target_os = "macos"))]
        Way::Test => true,
    };
    if !comes {
        HIDDEN.set(Some(way));
    } else if asked {
        activate(window);
    }
}

pub fn seen(pane: u32, window: &Window) {
    #[cfg(target_os = "linux")]
    if pane == MAIN && window.is_window_active() {
        HIDDEN.with_borrow_mut(|way| way.take_if(|way| matches!(way, Way::Minimized)));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (pane, window);
}

pub fn closed(pane: u32) {
    if pane == MAIN {
        HIDDEN.take();
    } else if HELD.get() {
        window::loom_host_signal();
    }
}

pub fn comes_back(of_main: bool) -> bool {
    ASKED.set(of_main && (is_hidden() || panes::current() != MAIN && panes::loom_window_hidden(MAIN)));
    ASKED.get()
}

pub fn settle(cx: &mut App) {
    if HIDES.take()
        && let Some(main) = panes::handle(MAIN)
    {
        let _ = main.update(cx, |_, window, _| takes_close(MAIN, window));
    }
    if has_icon() {
        HELD.set(false);
    }
    let asked = ASKED.take();
    if QUITS.get() || !asked && (!is_hidden() || stays()) {
        return WAITS.set(None);
    }
    if asked || !WANTED.get() {
        return come(cx, asked);
    }
    if HELD.get() {
        window::loom_host_quit();
        return window::loom_host_signal();
    }
    if WAITS.get().is_some() {
        return;
    }
    let turn = TURN.get() + 1;
    TURN.set(turn);
    WAITS.set(Some(turn));
    cx.spawn(async move |cx| {
        cx.background_executor().timer(if FRESH.get() { LOGIN_PATIENCE } else { PATIENCE }).await;
        cx.update(|cx| {
            if WAITS.get() == Some(turn) && !stays() {
                come(cx, false);
            }
        });
    })
    .detach();
}

fn come(cx: &mut App, asked: bool) {
    WAITS.set(None);
    FRESH.set(false);
    if let Some(handle) = panes::handle(MAIN) {
        let _ = handle.update(cx, |_, window, cx| show(window, cx, asked));
    }
}

fn activate(window: &Window) {
    #[cfg(target_os = "linux")]
    super::activation::activate(window);
    #[cfg(not(target_os = "linux"))]
    window.activate_window();
}

#[cfg(all(test, feature = "capture"))]
mod tests;
