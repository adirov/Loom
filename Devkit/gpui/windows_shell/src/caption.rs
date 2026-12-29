use super::menus;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
    UI::Controls::{SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON, WTNCA_NOSYSMENU},
};
use windows::core::Result;

const EMPTY: u32 = WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON | WTNCA_NOSYSMENU;

pub fn paint(window: u64, [red, green, blue]: [u8; 3], is_dark: bool) -> Result<()> {
    menus::dress(is_dark);
    let window = HWND(window as _);
    let options = WTA_OPTIONS { dwFlags: EMPTY, dwMask: EMPTY };
    let _ = unsafe { SetWindowThemeAttribute(window, WTA_NONCLIENT, (&raw const options).cast(), size_of::<WTA_OPTIONS>() as u32) };
    let set = |attribute, value: u32| unsafe { DwmSetWindowAttribute(window, attribute, (&raw const value).cast(), size_of::<u32>() as u32) };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, is_dark.into())?;
    set(DWMWA_CAPTION_COLOR, u32::from_le_bytes([red, green, blue, 0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen_share::{Area, in_physical_pixels, window_picture};
    use std::collections::BTreeSet;
    use windows::{
        Win32::{
            Graphics::Dwm::DwmFlush,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
            },
        },
        core::w,
    };

    const AWAY: i32 = -20_000;

    fn left_of_the_bar(window: HWND) -> BTreeSet<[u8; 3]> {
        let area = Area::new(AWAY + 24, AWAY + 16, AWAY + 200, AWAY + 24).unwrap();
        let pixels = window_picture(window.0 as u64, area, area.size(), false).unwrap_or_default().pixels;
        pixels.chunks_exact(4).map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect()
    }

    fn shows(window: HWND, is_right: impl Fn(BTreeSet<[u8; 3]>) -> bool) -> bool {
        (0..120).any(|_| {
            unsafe {
                while PeekMessageW(&mut MSG::default(), None, 0, 0, PM_REMOVE).as_bool() {}
                let _ = DwmFlush();
            }
            is_right(left_of_the_bar(window))
        })
    }

    #[test]
    fn a_painted_bar_has_the_colour_of_the_page_and_neither_icon_nor_name() {
        in_physical_pixels(|| {
            let [plain, painted] = [(); 2].map(|()| unsafe {
                CreateWindowExW(WS_EX_NOACTIVATE, w!("STATIC"), w!("Telegram"), WS_OVERLAPPEDWINDOW, AWAY, AWAY, 640, 200, None, None, None, None).unwrap()
            });
            let (dark, light) = ([0x17, 0x21, 0x2b], [255; 3]);
            let takes_colours = paint(painted.0 as u64, dark, true).is_ok();
            let is = |colour| shows(painted, |bar| if takes_colours { bar == BTreeSet::from([colour]) } else { bar.len() == 1 });
            for window in [plain, painted] {
                let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
            }
            if shows(plain, |bar| bar.len() > 1) {
                assert!(is(dark));
                let _ = paint(painted.0 as u64, light, false);
                assert!(is(light));
            }
            for window in [plain, painted] {
                let _ = unsafe { DestroyWindow(window) };
            }
        });
    }
}
