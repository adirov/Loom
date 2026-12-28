use ndk_sys::{AChoreographer, AChoreographer_getInstance, AChoreographer_postFrameCallback, AChoreographer_refreshRateCallback};
use std::{
    cell::Cell,
    ffi::{c_long, c_void},
    mem, ptr,
    time::{Duration, Instant},
};

type Follow = unsafe extern "C" fn(*mut AChoreographer, AChoreographer_refreshRateCallback, *mut c_void);

thread_local! {
    static INTERVAL: Cell<Option<Duration>> = const { Cell::new(None) };
    static SIGNAL: Cell<Option<Instant>> = const { Cell::new(None) };
    static FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn uptime() -> Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    Duration::new(u64::try_from(time.tv_sec).unwrap_or(0), u32::try_from(time.tv_nsec).unwrap_or(0))
}

pub fn instant(uptime_nanos: i64) -> Option<Instant> {
    let age = uptime().saturating_sub(Duration::from_nanos(u64::try_from(uptime_nanos).ok()?));
    Instant::now().checked_sub(age)
}

extern "C" fn receive(refreshed: c_long, _data: *mut c_void) {
    SIGNAL.set(instant(refreshed));
}

extern "C" fn change(interval: i64, _data: *mut c_void) {
    INTERVAL.set(u64::try_from(interval).ok().filter(|nanos| *nanos > 0).map(Duration::from_nanos));
}

pub fn follow_screen() {
    unsafe {
        let follow = libc::dlsym(libc::RTLD_DEFAULT, c"AChoreographer_registerRefreshRateCallback".as_ptr());
        let choreographer = AChoreographer_getInstance();
        if !follow.is_null() && !choreographer.is_null() {
            mem::transmute::<*mut c_void, Follow>(follow)(choreographer, Some(change), ptr::null_mut());
        }
    }
}

pub fn interval() -> Option<Duration> {
    INTERVAL.get()
}

pub fn ask() {
    unsafe {
        let choreographer = AChoreographer_getInstance();
        if !choreographer.is_null() {
            AChoreographer_postFrameCallback(choreographer, Some(receive), ptr::null_mut());
        }
    }
}

pub fn take() -> Option<Instant> {
    SIGNAL.take()
}

pub fn now() -> Instant {
    FRAME.get().unwrap_or_else(Instant::now)
}

pub fn at<R>(time: Instant, draw: impl FnOnce() -> R) -> R {
    FRAME.set(Some(time));
    let drawn = draw();
    FRAME.set(None);
    drawn
}
