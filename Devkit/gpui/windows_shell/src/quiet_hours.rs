use std::{ffi::c_void, mem, ptr::null};
use windows::{
    UI::Notifications::ToastNotificationMode,
    Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    core::{s, w},
};

type Query = unsafe extern "system" fn(*const u64, *const c_void, *const c_void, *mut u32, *mut u32, *mut u32) -> i32;

const ACTIVE_PROFILE: u64 = 0x0d83063e_a3bf1c75;

fn published(state: u64) -> Option<u32> {
    let (mut stamp, mut value, mut size) = (0, 0, size_of::<u32>() as u32);
    let status = unsafe {
        let query: Query = mem::transmute(GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, s!("NtQueryWnfStateData"))?);
        query(&state, null(), null(), &mut stamp, &mut value, &mut size)
    };
    (status == 0).then_some(value)
}

pub fn mode() -> Option<ToastNotificationMode> {
    published(ACTIVE_PROFILE).map(|profile| ToastNotificationMode(profile as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_that_windows_does_not_know_has_no_value() {
        assert_eq!(published(0x0d83063e_a3a3fc75), None);
    }
}
