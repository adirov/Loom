#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Stage {
    Frame = 1,
    Shaping = 5,
    Elements = 6,
    Letters = 7,
    Present = 11,
}

pub struct Guard(());

impl Drop for Guard {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(feature = "capture")]
        bench::leave();
    }
}

#[inline(always)]
pub fn enter(_stage: Stage) -> Guard {
    #[cfg(feature = "capture")]
    bench::enter(_stage as u32);
    Guard(())
}

#[cfg(feature = "capture")]
pub use bench::{close, enter as open, note};

#[cfg(feature = "capture")]
mod bench {
    use super::super::field::sanitized_c_box;
    use gpui::{App, Window};
    use safer_ffi::prelude::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Graphics {
        device: String,
        driver: String,
        version: String,
        windows: String,
        software: bool,
    }

    thread_local! {
        static SWITCH: Cell<Option<extern "C" fn(u32)>> = const { Cell::new(None) };
        static OPEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        static GRAPHICS: RefCell<Option<Graphics>> = const { RefCell::new(None) };
    }

    pub fn enter(stage: u32) {
        if let Some(switch) = SWITCH.get() {
            OPEN.with_borrow_mut(|open| open.push(stage));
            switch(stage);
        }
    }

    pub fn leave() {
        if let Some(switch) = SWITCH.get() {
            switch(OPEN.with_borrow_mut(|open| {
                open.pop();
                open.last().copied().unwrap_or(0)
            }));
        }
    }

    pub fn note(window: &Window, cx: &App) {
        if SWITCH.get().is_none() || GRAPHICS.with_borrow(Option::is_some) {
            return;
        }
        let Some(specs) = window.gpu_specs() else { return };
        GRAPHICS.set(Some(Graphics {
            device: specs.device_name,
            driver: specs.driver_name,
            version: specs.driver_info,
            windows: cx.compositor_name().to_owned(),
            software: specs.is_software_emulated,
        }));
    }

    pub fn close(stage: u32) {
        if OPEN.with_borrow(|open| open.last() == Some(&stage)) {
            leave();
        }
    }

    #[ffi_export]
    pub fn loom_host_on_stage(switch: extern "C" fn(u32)) {
        OPEN.take();
        SWITCH.set(Some(switch));
    }

    #[ffi_export]
    pub fn loom_host_stage(stage: u32) {
        enter(stage);
    }

    #[ffi_export]
    pub fn loom_host_stage_end() {
        leave();
    }

    #[ffi_export]
    pub fn loom_host_graphics(report: extern "C" fn(char_p::Raw, char_p::Raw, char_p::Raw, char_p::Raw, bool)) {
        GRAPHICS.with_borrow(|graphics| {
            let Some(graphics) = graphics else { return };
            let texts = [&graphics.device, &graphics.driver, &graphics.version, &graphics.windows].map(|text| sanitized_c_box(text));
            if let [Some(device), Some(driver), Some(version), Some(windows)] = texts {
                report(device.as_ref().into(), driver.as_ref().into(), version.as_ref().into(), windows.as_ref().into(), graphics.software);
            }
        });
    }

    #[cfg(test)]
    mod tests {
        use super::super::{Stage, enter};
        use super::*;

        thread_local! {
            static SEEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        }

        extern "C" fn record(stage: u32) {
            SEEN.with_borrow_mut(|seen| seen.push(stage));
        }

        #[test]
        fn a_stage_that_ends_gives_the_time_back_to_the_one_around_it() {
            drop(enter(Stage::Shaping));
            loom_host_on_stage(record);
            let frame = enter(Stage::Frame);
            loom_host_stage(4);
            drop(enter(Stage::Shaping));
            loom_host_stage_end();
            drop(frame);
            loom_host_stage_end();
            SWITCH.set(None);
            drop(enter(Stage::Frame));
            assert_eq!(SEEN.take(), [1, 4, 5, 4, 1, 0, 0]);
        }
    }
}
