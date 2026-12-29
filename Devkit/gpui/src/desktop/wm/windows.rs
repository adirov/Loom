use super::LoomHostLimits;
use futures::future::LocalBoxFuture;
use gpui::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Duration;
use winsafe::{GetAsyncKeyState, HWND, HwndPlace, POINT, SIZE, co};

const STEP: Duration = Duration::from_millis(50);

fn is_pressed() -> bool {
    [co::VK::LBUTTON, co::VK::RBUTTON].into_iter().any(GetAsyncKeyState)
}

pub fn is_held(_: &Window) -> bool {
    is_pressed()
}

pub fn release(_: &Window, cx: &App) -> Option<LocalBoxFuture<'static, ()>> {
    let executor = cx.background_executor().clone();
    Some(Box::pin(async move {
        while is_pressed() {
            executor.timer(STEP).await;
        }
    }))
}

fn system_window(window: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
    super::super::processes::find(handle.hwnd.get() as u64)
}

pub fn keep_on_top(window: &Window, on_top: bool) {
    let place = HwndPlace::Place(if on_top { co::HWND_PLACE::TOPMOST } else { co::HWND_PLACE::NOTOPMOST });
    if let Some(window) = system_window(window) {
        let _ = window.SetWindowPos(place, POINT::default(), SIZE::default(), co::SWP::NOMOVE | co::SWP::NOSIZE | co::SWP::NOACTIVATE);
    }
}

pub fn drop_border(window: &Window) {
    if let Some(window) = system_window(window) {
        window.set_style(window.style() & !co::WS::MAXIMIZEBOX);
    }
}

pub fn limit(_: &Window, _: LoomHostLimits, _: LoomHostLimits, _: f32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn only_a_window_without_a_border_is_not_maximized_by_the_system() {
        use crate::desktop::{panes, window, wm};
        use std::cell::RefCell;
        thread_local! { static SEEN: RefCell<Vec<(u32, bool, bool)>> = const { RefCell::new(Vec::new()) }; }
        gpui_platform::application().run(|cx| {
            cx.spawn(async move |cx| {
                wm::loom_host_bare_window(52);
                for id in [51, 52] {
                    panes::loom_host_open_window(id, c"Film".try_into().unwrap(), 400., 300.);
                    cx.update(window::open_asked);
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                }
                cx.update(|cx| {
                    panes::each_open(cx, |id, window| {
                        let style = system_window(window).unwrap().style();
                        SEEN.with_borrow_mut(|seen| seen.push((id, style.has(co::WS::MAXIMIZEBOX), style.has(co::WS::SIZEBOX))));
                    });
                    cx.quit();
                });
            })
            .detach();
        });
        let mut seen = SEEN.take();
        seen.sort();
        assert_eq!(seen, [(51, true, true), (52, false, true)]);
    }

    #[test]
    fn a_question_about_the_button_does_not_wait() {
        let start = Instant::now();
        for _ in 0..20 {
            is_pressed();
        }
        assert!(start.elapsed() < STEP, "{:?}", start.elapsed());
    }
}
