use crate::{LoomBridgeAnswer, keep, with};
use loom_motion::surface::Menu;
use std::sync::{Mutex, PoisonError};

pub(crate) fn store(menu: Menu) -> LoomBridgeAnswer {
    keep(|_| 0, || Some(Mutex::new(menu)))
}

pub(crate) fn access<T: Default>(id: u64, work: impl FnOnce(&mut Menu) -> T) -> T {
    with(id, |menu: &Mutex<Menu>| {
        work(&mut menu.lock().unwrap_or_else(PoisonError::into_inner))
    })
    .unwrap_or_default()
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Status {
    time: f64,
    highlighted_row: isize,
    selection: isize,
    touching: bool,
    presented: bool,
    opened: bool,
    dismissed: bool,
}

impl From<&Menu> for Status {
    fn from(menu: &Menu) -> Self {
        Self {
            time: menu.time,
            highlighted_row: menu.highlighted_row,
            selection: menu.selection,
            touching: menu.touching(),
            presented: menu.presented,
            opened: menu.opened,
            dismissed: menu.dismissed,
        }
    }
}
