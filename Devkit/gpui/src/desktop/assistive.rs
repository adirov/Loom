use safer_ffi::prelude::*;
use std::sync::{Mutex, MutexGuard, PoisonError};

type Changed = extern "C" fn();

static CALLBACK: Mutex<Option<Changed>> = Mutex::new(None);

fn lock<T>(mutex: &'static Mutex<T>) -> MutexGuard<'static, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn emit_change() {
    let callback = *lock(&CALLBACK);
    if let Some(callback) = callback {
        callback();
    }
}

pub fn notify_access_changed() {
    emit_change();
}

#[ffi_export]
pub fn loom_assistive_screen_reader() -> bool {
    system::screen_reader()
}

#[ffi_export]
pub fn loom_assistive_observe(changed: extern "C" fn()) -> bool {
    system::stop();
    *lock(&CALLBACK) = Some(changed);
    let started = system::start();
    if !started {
        *lock(&CALLBACK) = None;
    }
    started
}

#[ffi_export]
pub fn loom_assistive_stop() {
    *lock(&CALLBACK) = None;
    system::stop();
}

#[cfg(target_os = "windows")]
mod system {
    use loom_win32_shell::assistive::{AssistiveWatch, screen_reader_is_running};
    use std::sync::Mutex;

    static WATCH: Mutex<Option<AssistiveWatch>> = Mutex::new(None);

    pub fn screen_reader() -> bool {
        screen_reader_is_running() || crate::desktop::access::is_active()
    }

    pub fn start() -> bool {
        let watch = AssistiveWatch::start(super::emit_change);
        let started = watch.is_some();
        *super::lock(&WATCH) = watch;
        started
    }

    pub fn stop() {
        let previous = super::lock(&WATCH).take();
        drop(previous);
    }
}

#[cfg(target_os = "linux")]
mod system {
    use crate::desktop::screen_reader;

    pub fn screen_reader() -> bool {
        screen_reader::is_running()
    }

    pub fn start() -> bool {
        screen_reader::watch();
        true
    }

    pub fn stop() {}
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static CHANGES: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn on_change() {
        CHANGES.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn screen_reader_and_observer_follow_access_activity() {
        let _guard = crate::desktop::media::tests::exclusive();
        CHANGES.store(0, Ordering::SeqCst);
        super::super::access::set_active_for_test(false);
        assert!(loom_assistive_observe(on_change));
        super::super::access::set_active_for_test(true);
        assert!(loom_assistive_screen_reader());
        assert_eq!(CHANGES.load(Ordering::SeqCst), 1);
        super::super::access::set_active_for_test(true);
        assert_eq!(CHANGES.load(Ordering::SeqCst), 1);
        super::super::access::set_active_for_test(false);
        assert_eq!(CHANGES.load(Ordering::SeqCst), 2);
        loom_assistive_stop();
        super::super::access::set_active_for_test(true);
        assert_eq!(CHANGES.load(Ordering::SeqCst), 2);
        super::super::access::set_active_for_test(false);
    }
}
