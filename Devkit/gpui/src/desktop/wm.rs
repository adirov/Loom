use super::{panes, window};
use gpui::{App, Pixels, Size, Window, px, size};
use futures::future::LocalBoxFuture;
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

#[cfg_attr(target_os = "linux", path = "wm/x11.rs")]
#[cfg_attr(target_os = "windows", path = "wm/windows.rs")]
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), path = "wm/none.rs")]
mod system;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomHostLimits {
    pub least_width: f32,
    pub least_height: f32,
    pub most_width: f32,
    pub most_height: f32,
    pub ratio_width: f32,
    pub ratio_height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wish {
    bare: bool,
    keyboard: bool,
    on_top: bool,
    limits: LoomHostLimits,
    scale: f32,
}

impl Wish {
    fn settles(&self) -> bool {
        let limits = self.limits;
        self.bare || limits.most_width > 0. || limits.most_height > 0. || limits.ratio_width > 0. && limits.ratio_height > 0.
    }
}

#[derive(Default)]
struct Asked {
    wish: Wish,
    done: Wish,
    size: Size<Pixels>,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<u32, Asked>> = RefCell::default();
    static IS_ASKED: Cell<bool> = const { Cell::new(false) };
}

fn wish(id: u32) -> Option<Wish> {
    WINDOWS.with_borrow(|windows| windows.get(&id).map(|window| window.wish))
}

fn ask(id: u32, change: impl FnOnce(&mut Wish)) {
    WINDOWS.with_borrow_mut(|windows| change(&mut windows.entry(id).or_default().wish));
    if panes::is_open(id) {
        IS_ASKED.set(true);
        window::loom_host_signal();
    }
}

pub fn is_bare(id: u32) -> bool {
    wish(id).is_some_and(|wish| wish.bare)
}

pub fn takes_keyboard(id: u32) -> bool {
    wish(id).is_some_and(|wish| wish.keyboard)
}

pub fn take_keyboard(id: u32) {
    ask(id, |wish| wish.keyboard = true);
}

pub fn settles(id: u32) -> bool {
    wish(id).is_some_and(|wish| wish.settles())
}

pub fn has_new_size(id: u32, window: &Window) -> bool {
    let size = window.bounds().size;
    WINDOWS.with_borrow(|windows| windows.get(&id).is_some_and(|window| window.size != size))
}

pub fn least(id: u32) -> Option<Size<Pixels>> {
    let limits = wish(id)?.limits;
    (limits.least_width > 0. || limits.least_height > 0.).then(|| size(px(limits.least_width), px(limits.least_height)))
}

pub fn closed(id: u32) {
    WINDOWS.with_borrow_mut(|windows| windows.remove(&id));
}

pub fn change_asked(cx: &mut App) {
    if IS_ASKED.take() {
        panes::each_open(cx, |id, window| apply(id, window));
    }
}

pub fn apply(id: u32, window: &Window) {
    let scale = window.scale_factor();
    let asked = WINDOWS.with_borrow_mut(|windows| {
        let asked = windows.get_mut(&id)?;
        asked.wish.scale = scale;
        asked.size = window.bounds().size;
        Some((asked.wish, std::mem::replace(&mut asked.done, asked.wish)))
    });
    let Some((wish, done)) = asked.filter(|(wish, done)| wish != done) else { return };
    if wish.bare != done.bare {
        system::drop_border(window);
    }
    if wish.on_top != done.on_top {
        system::keep_on_top(window, wish.on_top);
    }
    let is_new = wish.limits != done.limits || wish.scale != done.scale && wish.limits != LoomHostLimits::default();
    if is_new && (wish.settles() || done.settles()) {
        system::limit(window, wish.limits, done.limits, scale);
    }
}

#[ffi_export]
pub fn loom_host_bare_window(id: u32) {
    if !panes::is_open(id) {
        ask(id, |wish| wish.bare = true);
    }
}

#[ffi_export]
pub fn loom_host_stay_on_top(id: u32, on_top: bool) {
    ask(id, |wish| wish.on_top = on_top);
}

#[ffi_export]
pub fn loom_host_limit_window(id: u32, limits: LoomHostLimits) {
    let side = |value: f32| if value.is_finite() { value.max(0.) } else { 0. };
    let limits = LoomHostLimits {
        least_width: side(limits.least_width),
        least_height: side(limits.least_height),
        most_width: side(limits.most_width),
        most_height: side(limits.most_height),
        ratio_width: side(limits.ratio_width),
        ratio_height: side(limits.ratio_height),
    };
    ask(id, |wish| wish.limits = limits);
}

pub fn is_held(window: &Window) -> bool {
    #[cfg(test)]
    if let Some(is_held) = tests::HELD.get() {
        return is_held;
    }
    system::is_held(window)
}

pub fn release(window: &Window, cx: &App) -> Option<LocalBoxFuture<'static, ()>> {
    #[cfg(test)]
    if let Some(release) = tests::RELEASE.take() {
        return Some(Box::pin(async move { _ = release.await }));
    }
    system::release(window, cx)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use futures::channel::oneshot::Receiver;

    thread_local! {
        pub static HELD: Cell<Option<bool>> = const { Cell::new(None) };
        pub static RELEASE: Cell<Option<Receiver<()>>> = const { Cell::new(None) };
    }

    #[test]
    fn a_window_keeps_its_limits_until_it_closes() {
        assert_eq!((least(95), settles(95)), (None, false));
        loom_host_limit_window(95, LoomHostLimits { least_width: 120., least_height: 67.5, most_width: f32::INFINITY, most_height: f32::NAN, ..Default::default() });
        assert_eq!((least(95), settles(95)), (Some(size(px(120.), px(67.5))), false));
        assert_eq!(wish(95).unwrap().limits, LoomHostLimits { least_width: 120., least_height: 67.5, ..Default::default() });
        for limits in [LoomHostLimits { most_width: 9., ..Default::default() }, LoomHostLimits { ratio_width: 16., ratio_height: 9., ..Default::default() }] {
            loom_host_limit_window(95, limits);
            assert!(settles(95));
        }
        loom_host_limit_window(95, LoomHostLimits { least_width: 120., ..Default::default() });
        assert!(!settles(95));
        loom_host_bare_window(95);
        assert!(is_bare(95) && settles(95));
        closed(95);
        assert_eq!((least(95), settles(95), is_bare(95)), (None, false, false));
    }
}
