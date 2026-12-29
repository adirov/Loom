use std::{
    mem,
    sync::atomic::{AtomicI32, Ordering::Relaxed},
};
use windows::{
    Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    core::{PCSTR, w},
};

const SET_APP_MODE: usize = 135;
const FORGET_MENU_THEME: usize = 136;
const ALLOW_DARK: i32 = 1;
const FORCE_DARK: i32 = 2;
const FORCE_LIGHT: i32 = 3;

static LOOK: AtomicI32 = AtomicI32::new(ALLOW_DARK);

pub fn dress(is_dark: bool) {
    LOOK.store(if is_dark { FORCE_DARK } else { FORCE_LIGHT }, Relaxed);
    refresh();
}

pub fn refresh() {
    unsafe {
        let Ok(library) = GetModuleHandleW(w!("uxtheme.dll")) else { return };
        let [set, forget] = [SET_APP_MODE, FORGET_MENU_THEME].map(|number| GetProcAddress(library, PCSTR(number as _)));
        if let (Some(set), Some(forget)) = (set, forget) {
            mem::transmute::<_, unsafe extern "system" fn(i32) -> i32>(set)(LOOK.load(Relaxed));
            mem::transmute::<_, unsafe extern "system" fn()>(forget)();
        }
    }
}
