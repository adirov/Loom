mod activity;
mod dispatcher;
mod display;
mod fonts;
#[allow(dead_code)]
#[path = "../../src/ime.rs"]
mod ime;
mod input;
mod keyboard;
mod keys;
mod pacing;
mod platform;
mod signal;
mod text_input;
mod window;

pub use activity::{app, cache_path, end, init, install_stamp};
pub use fonts::open_missing_fonts;

use gpui::{Platform, PlatformTextSystem};
use std::{rc::Rc, sync::Arc};

pub fn current_platform(_headless: bool) -> Rc<dyn Platform> {
    Rc::new(platform::AndroidPlatform::new())
}

pub fn current_text_system() -> Arc<dyn PlatformTextSystem> {
    fonts::system()
}
