use super::{audio::lock, badge, notify_icon};
use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
};
use gpui::App;
use safer_ffi::prelude::*;
use std::{
    cell::RefCell,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use winsafe::{CoCreateInstance, EnumThreadWindows, FLASHWINFO, FlashWindowEx, GetCurrentThreadId, HWND, HrResult, ITaskbarList3, IUnknown, co, prelude::*};

const RETRY: Duration = Duration::from_secs(1);
const ATTEMPTS: u32 = 5;
static CHANGES: Mutex<Option<mpsc::UnboundedSender<bool>>> = Mutex::new(None);
static NEWEST: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Taskbar {
    text: String,
    description: String,
    seen: Vec<usize>,
    attempts: u32,
}

impl Taskbar {
    fn changed(&mut self, recreated: bool, seen: &[usize]) -> bool {
        if recreated {
            self.seen.clear();
        }
        self.needs_attempt(seen.to_vec())
    }

    fn needs_attempt(&mut self, seen: Vec<usize>) -> bool {
        if self.text.is_empty() {
            return false;
        }
        if seen.is_empty() {
            self.seen.clear();
            self.attempts = 0;
            return false;
        }
        if self.seen != seen {
            self.seen = seen;
            self.attempts = ATTEMPTS;
        }
        let needed = self.attempts > 0;
        self.attempts = self.attempts.saturating_sub(1);
        needed
    }
}

thread_local! {
    static TASKBAR: RefCell<Taskbar> = RefCell::new(Taskbar::default());
}

fn has_button(window: &HWND) -> bool {
    window.IsWindowVisible() && !window.GetWindow(co::GW::OWNER).is_ok_and(|owner| owner != HWND::NULL) && !window.style_ex().has(co::WS_EX::TOOLWINDOW)
}

fn windows() -> Vec<HWND> {
    let mut windows = Vec::new();
    EnumThreadWindows(GetCurrentThreadId(), |window| {
        if has_button(&window) {
            windows.push(window);
        }
        true
    })
    .ok();
    windows
}

fn seen(windows: &[HWND]) -> Vec<usize> {
    let mut buttons: Vec<_> = windows.iter().map(|window| window.ptr() as usize).collect();
    buttons.sort_unstable();
    buttons
}

fn show(windows: &[HWND], text: &str, description: &str) -> HrResult<()> {
    let taskbar = CoCreateInstance::<ITaskbarList3>(&co::CLSID::TaskbarList, None::<&IUnknown>, co::CLSCTX::INPROC_SERVER)?;
    taskbar.HrInit()?;
    for window in windows {
        let side = notify_icon::icon_side(window.GetDpiForWindow());
        let icon = badge::draw(text, side).and_then(|image| notify_icon::icon_from(notify_icon::pixels(&image, side)?, side));
        taskbar.SetOverlayIcon(window, icon.as_deref(), description)?;
    }
    Ok(())
}

async fn shown(windows: Vec<HWND>, text: String, description: String) -> bool {
    let (done, answer) = oneshot::channel();
    let number = NEWEST.load(Ordering::Relaxed);
    let asked = notify_icon::on_tray(move |_| _ = done.send(NEWEST.load(Ordering::Relaxed) == number && show(&windows, &text, &description).is_ok()));
    asked && answer.await == Ok(true)
}

pub(super) fn changed(recreated: bool) {
    if (recreated || TASKBAR.with_borrow(|taskbar| !taskbar.text.is_empty()))
        && let Some(send) = lock(&CHANGES).as_ref()
    {
        let _ = send.unbounded_send(recreated);
    }
}

pub fn watch(cx: &mut App) {
    let (send, mut changes) = mpsc::unbounded();
    *lock(&CHANGES) = Some(send);
    cx.spawn(async move |cx| {
        while let Some(recreated) = changes.next().await {
            if TASKBAR.with_borrow(|taskbar| taskbar.text.is_empty()) {
                continue;
            }
            let buttons = seen(&windows());
            let mut needed = TASKBAR.with_borrow_mut(|taskbar| taskbar.changed(recreated, &buttons));
            while needed {
                cx.background_executor().timer(RETRY).await;
                let windows = windows();
                if seen(&windows) != buttons || notify_icon::shell_window().is_none() {
                    break;
                }
                let (text, description) = TASKBAR.with_borrow(|taskbar| (taskbar.text.clone(), taskbar.description.clone()));
                if text.is_empty() || shown(windows, text, description).await {
                    TASKBAR.with_borrow_mut(|taskbar| taskbar.attempts = 0);
                    break;
                }
                needed = TASKBAR.with_borrow_mut(|taskbar| taskbar.needs_attempt(buttons.clone()));
            }
        }
    })
    .detach();
}

#[ffi_export]
pub fn loom_taskbar_badge(text: char_p::Ref<'_>, description: char_p::Ref<'_>) -> bool {
    let (text, description) = (text.to_str().to_owned(), description.to_str().to_owned());
    if !text.is_empty() {
        notify_icon::ensure_host();
    }
    let windows = windows();
    TASKBAR.set(Taskbar { text: text.clone(), description: description.clone(), seen: seen(&windows), attempts: 0 });
    let number = NEWEST.fetch_add(1, Ordering::Relaxed) + 1;
    !windows.is_empty()
        && notify_icon::on_tray(move |_| {
            if NEWEST.load(Ordering::Relaxed) == number && show(&windows, &text, &description).is_err() && !text.is_empty() {
                changed(true);
            }
        })
}

#[ffi_export]
pub fn loom_taskbar_flash(times: u32) {
    let windows = windows();
    let foreground = HWND::GetForegroundWindow();
    if windows.iter().any(|window| foreground.as_ref() == Some(window)) {
        return;
    }
    if let Some(window) = windows.into_iter().next() {
        let mut flash = FLASHWINFO::default();
        flash.hwnd = window;
        flash.dwFlags = if times == 0 { co::FLASHW::ALL | co::FLASHW::TIMERNOFG } else { co::FLASHW::ALL };
        flash.uCount = if times == 0 { u32::MAX } else { times };
        FlashWindowEx(&flash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify_icon::{loom_notify_icon_add, tests};
    use std::{sync::mpsc::channel, thread, time::Instant};
    use winsafe::gui::{WindowMain, WindowMainOpts};

    #[test]
    fn badges_wait_for_a_busy_taskbar_without_their_caller_and_only_the_newest_is_sent() {
        const WAIT: Duration = Duration::from_secs(5);
        tests::with_taskbar(1, Duration::from_millis(700), |asks| {
            let (send, mut refused) = mpsc::unbounded();
            *lock(&CHANGES) = Some(send);
            let (ready, wait) = channel();
            let app = thread::spawn(move || {
                let _desktop = tests::enter_hidden_desktop();
                let window = WindowMain::new(WindowMainOpts { class_name: "LoomBadgeTest", title: "", ..Default::default() });
                let created = window.clone();
                window.on().wm_create(move |_| {
                    let _ = ready.send(created.clone());
                    Ok(0)
                });
                window.run_main(Some(co::SW::SHOWNOACTIVATE)).unwrap();
            });
            let window = wait.recv_timeout(WAIT).unwrap();
            assert!(loom_notify_icon_add(1));
            assert_eq!(asks.recv_timeout(WAIT), Ok(1));
            let (done, told) = channel();
            window.run_ui_thread(move || {
                let start = Instant::now();
                let taken = ["", "2", "3"].map(|count| {
                    let text = char_p::new(count);
                    loom_taskbar_badge(text.as_ref(), text.as_ref())
                });
                let _ = done.send((taken, start.elapsed()));
                Ok(())
            });
            let (taken, time) = told.recv_timeout(WAIT).unwrap();
            assert_eq!(taken, [true; 3]);
            assert!(time < Duration::from_millis(500));
            assert!(refused.try_recv().is_err());
            assert!(tests::is_shown(1));
            assert_eq!(refused.try_recv(), Ok(true));
            assert!(refused.try_recv().is_err());
            let (done, opened) = channel();
            assert!(notify_icon::on_tray(move |_| _ = done.send(winsafe::CoInitializeEx(co::COINIT::APARTMENTTHREADED).map(|apartment| apartment.hr()))));
            assert_eq!(opened.recv_timeout(WAIT), Ok(Ok(co::HRESULT::S_FALSE)));
            lock(&CHANGES).take();
            window.close();
            app.join().unwrap();
        });
    }

    #[test]
    fn the_badge_is_set_again_after_the_taskbar_or_the_windows_change() {
        let mut taskbar = Taskbar { text: "3".into(), seen: vec![1, 2], ..Default::default() };
        assert!(!taskbar.needs_attempt(vec![1, 2]));
        for _ in 0..ATTEMPTS {
            assert!(taskbar.needs_attempt(vec![9, 2]));
        }
        assert!(!taskbar.needs_attempt(vec![9, 2]));
        assert!(taskbar.needs_attempt(vec![9, 2, 4]));
    }

    #[test]
    fn a_new_button_or_a_new_taskbar_with_the_same_handles_needs_the_badge() {
        let mut taskbar = Taskbar { text: "3".into(), seen: vec![1], ..Default::default() };
        assert!(!taskbar.changed(false, &[1]));
        assert!(taskbar.changed(false, &[1, 2]));
        taskbar.attempts = 0;
        assert!(!taskbar.changed(false, &[1, 2]));
        assert!(taskbar.changed(true, &[1, 2]));
        assert!(!taskbar.changed(false, &[]));
        assert!(taskbar.changed(false, &[1]));
        taskbar.text.clear();
        assert!(!taskbar.changed(true, &[1]));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn an_idle_taskbar_does_not_schedule_a_wake() {
        let _guard = super::super::media::tests::exclusive();
        let cx = gpui::TestAppContext::builder().build();
        cx.update(watch);
        cx.run_until_parked();
        assert!(!cx.scheduler().advance_clock_to_next_timer());
    }

    #[test]
    fn nothing_is_repeated_without_a_badge() {
        assert!(!Taskbar::default().needs_attempt(vec![1]));
    }
}
