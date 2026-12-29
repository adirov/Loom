use gpui::{App, Window};
#[cfg(target_os = "windows")]
use safer_ffi::prelude::*;
use std::{cell::Cell, time::Duration};
#[cfg(target_os = "windows")]
use std::{cell::RefCell, collections::BTreeSet};

/// How long a window stays shielded after its last protected view is gone, so
/// that the frames that still show the view have left the screen.
const LINGER: Duration = Duration::from_millis(250);

thread_local! {
    static SHIELD: Cell<Shield> = const { Cell::new(Shield { wanted: false, raised: false, lowering: 0 }) };
}

#[cfg(target_os = "windows")]
thread_local! {
    static KEPT: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shield {
    wanted: bool,
    raised: bool,
    lowering: u64,
}

#[derive(Debug, PartialEq)]
enum Step {
    Raise,
    Lower(u64),
}

impl Shield {
    fn want(&mut self, wanted: bool) -> Option<Step> {
        if self.wanted == wanted {
            return (wanted && !self.raised).then_some(Step::Raise);
        }
        self.wanted = wanted;
        self.lowering += 1;
        match (wanted, self.raised) {
            (true, false) => Some(Step::Raise),
            (true, true) => None,
            (false, _) => Some(Step::Lower(self.lowering)),
        }
    }

    fn lowers(&mut self, ticket: u64) -> bool {
        let lowers = !self.wanted && self.lowering == ticket;
        self.raised &= !lowers;
        lowers
    }

    fn covers(self) -> bool {
        self.wanted || self.raised
    }
}

#[cfg(target_os = "windows")]
fn exclude(excluded: bool) -> bool {
    use winsafe::{EnumThreadWindows, GetCurrentThreadId, co};
    let (mut applied, mut failed) = (false, false);
    EnumThreadWindows(GetCurrentThreadId(), |window| {
        let done = if excluded {
            window.SetWindowDisplayAffinity(co::WDA::EXCLUDEFROMCAPTURE).or_else(|_| window.SetWindowDisplayAffinity(co::WDA::MONITOR)).is_ok()
        } else {
            KEPT.with_borrow(|kept| kept.contains(&super::processes::handle(&window))) || window.SetWindowDisplayAffinity(co::WDA::NONE).is_ok()
        };
        if window.IsWindowVisible() || super::window_handle::is_open(super::processes::handle(&window)) {
            applied |= done;
            failed |= !done;
        }
        true
    })
    .ok();
    applied && !failed
}

pub(super) fn covers_frame() -> bool {
    SHIELD.get().covers()
}

pub(super) fn secured() -> bool {
    let shield = SHIELD.get();
    shield.wanted && shield.raised
}

pub fn cover() {
    let mut shield = SHIELD.get();
    if shield.covers() {
        shield.raised = exclude(true);
        SHIELD.set(shield);
    }
}

#[cfg(target_os = "windows")]
#[ffi_export]
pub fn loom_shield_window(window: u64, affinity: u32) -> bool {
    use winsafe::{GetCurrentThreadId, co::WDA};
    let affinity = match affinity {
        0 => WDA::NONE,
        1 => WDA::MONITOR,
        _ => WDA::EXCLUDEFROMCAPTURE,
    };
    let shielded = affinity == WDA::NONE && SHIELD.get().covers();
    let done = match super::processes::find(window) {
        Some(window) => window.GetWindowThreadProcessId().0 == GetCurrentThreadId() && (shielded || window.SetWindowDisplayAffinity(affinity).is_ok()),
        None => affinity == WDA::NONE,
    };
    if done {
        KEPT.with_borrow_mut(|kept| if affinity == WDA::NONE { kept.remove(&window) } else { kept.insert(window) });
    }
    done
}

#[cfg(not(target_os = "windows"))]
fn exclude(_: bool) -> bool {
    false
}

/// Applies the last request before the frame that made it is shown.
pub fn settle(window: &mut Window, cx: &mut App, wanted: bool) {
    let mut shield = SHIELD.get();
    let step = shield.want(wanted);
    match step {
        Some(Step::Raise) => shield.raised = exclude(true),
        Some(Step::Lower(ticket)) => window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(LINGER).await;
                let mut shield = SHIELD.get();
                if shield.lowers(ticket) {
                    exclude(false);
                    SHIELD.set(shield);
                }
            })
            .detach(),
        None => {}
    }
    SHIELD.set(shield);
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const DOWN: Shield = Shield { wanted: false, raised: false, lowering: 0 };

    pub fn is_raised_again(during: impl FnOnce()) -> bool {
        SHIELD.set(Shield { wanted: true, raised: true, lowering: 0 });
        during();
        !SHIELD.replace(DOWN).raised
    }

    pub fn is_wanted() -> bool {
        SHIELD.replace(DOWN).wanted
    }

    #[test]
    fn a_protected_view_raises_the_shield_once() {
        let mut shield = DOWN;
        assert_eq!(shield.want(false), None);
        assert_eq!(shield.want(true), Some(Step::Raise));
        shield.raised = true;
        assert_eq!(shield.want(true), None);
    }

    #[test]
    fn a_shield_that_did_not_rise_is_tried_again() {
        let mut shield = DOWN;
        assert_eq!(shield.want(true), Some(Step::Raise));
        assert_eq!(shield.want(true), Some(Step::Raise));
    }

    #[test]
    fn a_shield_that_some_windows_refused_is_lowered_for_the_others() {
        let mut shield = Shield { wanted: true, raised: false, lowering: 0 };
        let Some(Step::Lower(ticket)) = shield.want(false) else { panic!("no lowering") };
        assert!(shield.lowers(ticket));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_window_that_stays_uncovered_brings_the_shield_back_to_be_raised() {
        SHIELD.set(Shield { wanted: true, raised: true, lowering: 0 });
        cover();
        let mut shield = SHIELD.replace(DOWN);
        assert_eq!(shield.want(true), Some(Step::Raise));
    }

    #[test]
    fn the_shield_stays_when_the_view_returns_in_time() {
        let mut shield = Shield { wanted: true, raised: true, lowering: 0 };
        let Some(Step::Lower(first)) = shield.want(false) else { panic!("no lowering") };
        assert_eq!(shield.want(true), None);
        assert!(!shield.lowers(first));
        let Some(Step::Lower(second)) = shield.want(false) else { panic!("no lowering") };
        assert!(!shield.lowers(first));
        assert!(shield.raised);
        assert!(shield.lowers(second));
        assert!(!shield.raised);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_protected_window_and_a_protected_view_do_not_uncover_each_other() {
        use std::rc::Rc;
        use winsafe::{
            PostQuitMessage, co,
            gui::{WindowMain, WindowMainOpts},
            prelude::*,
        };
        let window = WindowMain::new(WindowMainOpts { style: co::WS::POPUP, size: (0, 0), ..Default::default() });
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (created, steps) = (window.clone(), seen.clone());
        window.on().wm_create(move |_| {
            let window = created.hwnd();
            let handle = super::super::processes::handle(window);
            let note = |done| steps.borrow_mut().push((done, window.GetWindowDisplayAffinity().unwrap_or(co::WDA::NONE).raw()));
            note(loom_shield_window(handle, 0x11));
            exclude(true);
            exclude(false);
            note(loom_shield_window(0, 0x11));
            note(std::thread::spawn(move || loom_shield_window(handle, 0)).join().unwrap());
            SHIELD.set(Shield { wanted: true, raised: true, lowering: 0 });
            note(loom_shield_window(handle, 0));
            SHIELD.set(DOWN);
            note(exclude(false));
            note(loom_shield_window(handle, 1));
            note(loom_shield_window(handle, 0));
            PostQuitMessage(0);
            Ok(0)
        });
        window.run_main(Some(co::SW::HIDE)).unwrap();
        assert_eq!(*seen.borrow(), [(true, 0x11), (false, 0x11), (false, 0x11), (true, 0x11), (false, 0), (true, 1), (true, 0)]);
        assert!(loom_shield_window(0, 0));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_window_opened_under_the_shield_is_protected_too() {
        use super::super::{processes, window, window_handle::loom_window_handle};
        use gpui::WindowOptions;

        thread_local! {
            static SEEN: Cell<[Option<u32>; 2]> = const { Cell::new([None; 2]) };
        }
        gpui_platform::application().run(|cx| {
            let open = |cx: &mut App| cx.open_window(WindowOptions { show: false, focus: false, ..Default::default() }, window::screen);
            let first = open(cx);
            cx.spawn(async move |cx| {
                first.await.ok();
                exclude(true);
                SHIELD.set(Shield { wanted: true, raised: true, lowering: 0 });
                if let Ok(second) = cx.update(open).await {
                    second.update(cx, |_, window, cx| settle(window, cx, true)).ok();
                }
                SEEN.set([0, 1].map(|id| processes::find(loom_window_handle(id))?.GetWindowDisplayAffinity().ok().map(|affinity| affinity.raw())));
                SHIELD.set(DOWN);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        assert_eq!(SEEN.get(), [Some(0x11); 2]);
    }
}
