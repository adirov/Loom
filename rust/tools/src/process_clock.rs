use std::time::Duration;

#[cfg(all(target_pointer_width = "64", target_os = "linux"))]
type ClockId = std::ffi::c_int;
#[cfg(all(target_pointer_width = "64", target_os = "macos"))]
type ClockId = std::ffi::c_uint;

#[cfg(all(
    target_pointer_width = "64",
    any(target_os = "linux", target_os = "macos")
))]
#[repr(C)]
struct Timespec {
    seconds: std::ffi::c_long,
    nanoseconds: std::ffi::c_long,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[cfg_attr(windows, link(name = "kernel32"))]
unsafe extern "system" {
    #[cfg(all(
        target_pointer_width = "64",
        any(target_os = "linux", target_os = "macos")
    ))]
    fn clock_gettime(clock: ClockId, time: *mut Timespec) -> std::ffi::c_int;

    #[cfg(windows)]
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    #[cfg(windows)]
    fn GetProcessTimes(
        process: *mut std::ffi::c_void,
        created: *mut FileTime,
        exited: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
    #[cfg(windows)]
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

#[cfg(all(
    target_pointer_width = "64",
    any(target_os = "linux", target_os = "macos")
))]
pub(crate) fn process_cpu_time() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    const PROCESS_CPU_CLOCK: ClockId = 2;
    #[cfg(target_os = "macos")]
    const PROCESS_CPU_CLOCK: ClockId = 12;

    let mut time = Timespec {
        seconds: 0,
        nanoseconds: 0,
    };
    if unsafe { clock_gettime(PROCESS_CPU_CLOCK, &mut time) } != 0 {
        return None;
    }
    let seconds = u64::try_from(time.seconds).ok()?;
    let nanoseconds = u32::try_from(time.nanoseconds).ok()?;
    (nanoseconds < 1_000_000_000).then(|| Duration::new(seconds, nanoseconds))
}

#[cfg(windows)]
pub(crate) fn process_cpu_time() -> Option<Duration> {
    let [mut created, mut exited, mut kernel, mut user] =
        std::array::from_fn(|_| FileTime::default());
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return None;
    }
    let ticks = |time: FileTime| (u64::from(time.high) << 32) | u64::from(time.low);
    let nanoseconds = ticks(kernel).checked_add(ticks(user))?.checked_mul(100)?;
    Some(Duration::from_nanos(nanoseconds))
}

#[cfg(not(any(
    windows,
    all(
        target_pointer_width = "64",
        any(target_os = "linux", target_os = "macos")
    )
)))]
pub(crate) fn process_cpu_time() -> Option<Duration> {
    None
}

#[cfg(windows)]
pub fn windows_system_directory() -> Option<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};

    let mut buffer = [0u16; 32768];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return None;
    }
    let directory = PathBuf::from(OsString::from_wide(&buffer[..len]));
    directory.is_absolute().then_some(directory)
}
