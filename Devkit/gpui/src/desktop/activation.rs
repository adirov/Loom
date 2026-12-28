use super::programs;
use gpui::{App, Window};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};
use std::{
    collections::HashSet,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

mod wayland;

pub use wayland::{heard, keep_awake, token, turned};

const LIFETIME: Duration = Duration::from_secs(5);
const TOKEN_LIMIT: usize = 1024;

static CLICK: Mutex<Option<Click>> = Mutex::new(None);

struct Click {
    token: String,
    received: Instant,
}

impl Click {
    fn new(token: &str, received: Instant) -> Option<Self> {
        let usable = !token.is_empty() && token.len() <= TOKEN_LIMIT && !token.contains(char::is_control);
        usable.then(|| Self { token: token.into(), received })
    }

    fn token(self, now: Instant) -> Option<String> {
        (now.saturating_duration_since(self.received) < LIFETIME).then_some(self.token)
    }
}

fn time(token: &str) -> Option<u32> {
    token.rsplit_once("_TIME")?.1.parse().ok().filter(|time| *time != 0)
}

#[derive(Default)]
pub struct Alerts {
    shown: HashSet<u32>,
    token: Option<(u32, String)>,
}

impl Alerts {
    pub fn show(&mut self, id: u32) {
        self.shown.insert(id);
    }

    pub fn close(&mut self, id: u32) {
        self.shown.remove(&id);
        self.token.take_if(|(owner, _)| *owner == id);
    }

    pub fn offer(&mut self, id: u32, token: String) {
        if self.shown.contains(&id) {
            self.token = Some((id, token));
        }
    }

    pub fn invoke(&mut self, id: u32) -> Option<String> {
        self.token.take_if(|(owner, _)| *owner == id).map(|(_, token)| token)
    }
}

pub fn clicked(token: &str) {
    *CLICK.lock().unwrap_or_else(PoisonError::into_inner) = Click::new(token, Instant::now());
}

pub fn follow(window: &Window, cx: &App) {
    if let Ok(display) = window.display_handle() {
        wayland::follow(display);
    }
    cx.on_app_quit(|_| {
        wayland::leave();
        super::pointer_lock::leave();
        async {}
    })
    .detach();
}

fn take() -> Option<String> {
    CLICK.lock().unwrap_or_else(PoisonError::into_inner).take()?.token(Instant::now())
}

pub fn activate(window: &Window) {
    let Some(token) = take() else { return window.activate_window() };
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return window.activate_window() };
    window.activate_window();
    wayland::activate(handle, &token);
    let Some(time) = time(&token) else { return };
    match handle.as_raw() {
        RawWindowHandle::Xcb(handle) => programs::raise(handle.window.get(), time),
        RawWindowHandle::Xlib(handle) => programs::raise(handle.window as u32, time),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_startup_id_ends_with_the_time_of_the_click() {
        assert_eq!(time("host;1766512345;678901;2215_TIME4123456"), Some(4123456));
        assert_eq!(time("my_TIME1-host_TIME4294967295"), Some(u32::MAX));
        for token in ["", "4123456", "host_TIME", "host_TIME0", "host_TIME-1", "host_TIME4294967296", "kwin-7"] {
            assert_eq!(time(token), None, "{token}");
        }
    }

    #[test]
    fn a_click_counts_for_a_few_seconds() {
        let start = Instant::now();
        let token = |age| Click::new("kwin-7", start).unwrap().token(start + age);
        assert_eq!(token(LIFETIME - Duration::from_millis(1)).as_deref(), Some("kwin-7"));
        assert_eq!(token(LIFETIME), None);
    }

    #[test]
    fn a_click_raises_the_window_once() {
        clicked("kwin-6");
        clicked("kwin-7");
        assert_eq!(take().as_deref(), Some("kwin-7"));
        assert_eq!(take(), None);

        let handed = safer_ffi::prelude::char_p::new("kwin-8");
        crate::desktop::window::loom_host_activation_token(handed.as_ref());
        assert_eq!(take().as_deref(), Some("kwin-8"));
    }

    #[test]
    fn a_broken_token_is_dropped() {
        let accepted = |token: &str| Click::new(token, Instant::now()).is_some();
        assert!(accepted(&"a".repeat(TOKEN_LIMIT)));
        for token in ["", "a\0b", "a\nb", &"a".repeat(TOKEN_LIMIT + 1)] {
            assert!(!accepted(token), "{}", token.len());
        }
    }

    #[test]
    fn a_token_belongs_to_the_clicked_alert_of_this_app() {
        let mut alerts = Alerts::default();
        alerts.offer(1, "of another app".into());
        assert_eq!(alerts.invoke(1), None);

        alerts.show(2);
        alerts.show(3);
        alerts.offer(2, "two".into());
        assert_eq!(alerts.invoke(3), None);
        assert_eq!(alerts.invoke(2).as_deref(), Some("two"));
        assert_eq!(alerts.invoke(2), None);

        alerts.offer(3, "three".into());
        alerts.close(3);
        assert_eq!(alerts.invoke(3), None);
        alerts.offer(3, "late".into());
        assert_eq!(alerts.invoke(3), None);
    }
}
