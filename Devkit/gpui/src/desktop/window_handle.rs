use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use safer_ffi::prelude::*;
use std::{cell::{Cell, RefCell}, collections::HashMap};
use winsafe::{HWND, prelude::*};

thread_local! {
    static CHANGED: Cell<Option<extern "C" fn(u64)>> = const { Cell::new(None) };
    static ENDING: Cell<Option<extern "C" fn()>> = const { Cell::new(None) };
    static HANDLES: RefCell<HashMap<u32, u64>> = RefCell::default();
}

pub fn watch(cx: &mut App) {
    cx.on_app_quit(|_| {
        if let Some(ending) = ENDING.get() {
            ending();
        }
        async {}
    })
    .detach();
}

fn handle(window: &Window) -> Option<u64> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as u64),
        _ => None,
    }
}

pub fn report(window: &Window) {
    super::taskbar::changed(false);
    if let Some(changed) = CHANGED.get()
        && let Some(handle) = handle(window)
    {
        changed(handle);
    }
}

pub fn opened(id: u32, window: &Window) {
    if let Some(handle) = handle(window) {
        HANDLES.with_borrow_mut(|handles| handles.insert(id, handle));
    }
}

pub fn closed(id: u32) {
    HANDLES.with_borrow_mut(|handles| handles.remove(&id));
    super::taskbar::changed(false);
}

pub fn is_open(window: u64) -> bool {
    HANDLES.with_borrow(|handles| handles.values().any(|handle| *handle == window))
}

#[ffi_export]
pub fn loom_window_handle(id: u32) -> u64 {
    HANDLES.with_borrow(|handles| handles.get(&id).copied().unwrap_or(0))
}

#[ffi_export]
pub fn loom_window_in_front() -> bool {
    HWND::GetForegroundWindow().is_some_and(|window| is_open(window.ptr() as u64))
}

#[ffi_export]
pub fn loom_window_observe(changed: extern "C" fn(u64), ending: extern "C" fn()) {
    CHANGED.set(Some(changed));
    ENDING.set(Some(ending));
}

#[cfg(test)]
mod tests {
    use super::{super::window::screen, *};
    use gpui::WindowOptions;
    use winsafe::{EnumThreadWindows, GetCurrentThreadId};

    thread_local! {
        static SEEN: Cell<u64> = const { Cell::new(0) };
        static FOUND: Cell<Option<bool>> = const { Cell::new(None) };
        static ENDED: Cell<u32> = const { Cell::new(0) };
    }

    #[test]
    fn a_window_reports_its_handle_and_the_end_on_its_own_thread() {
        extern "C" fn seen(handle: u64) {
            SEEN.set(handle);
        }
        extern "C" fn ended() {
            ENDED.update(|ended| ended + 1);
        }
        loom_window_observe(seen, ended);
        gpui_platform::application().run(|cx| {
            watch(cx);
            let options = WindowOptions { show: false, focus: false, ..Default::default() };
            let window = cx.open_window(options, screen);
            cx.spawn(async move |cx| {
                if window.await.is_ok() {
                    EnumThreadWindows(GetCurrentThreadId(), |window| {
                        if window.ptr() as u64 == SEEN.get() {
                            FOUND.set(Some(window.IsWindowVisible()));
                        }
                        true
                    })
                    .ok();
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        assert_eq!((FOUND.get(), ENDED.get()), (Some(false), 1));
    }
}
