#![forbid(unsafe_code)]

pub mod actions;
pub mod appearance;
pub mod batch;
pub mod caret;
pub mod capture_hint;
pub mod caret_places;
pub mod chain;
pub mod characters;
pub(crate) mod charts;
pub mod child_document;
pub mod choice;
pub mod clipboard;
pub mod code_entry;
pub mod drops;
mod edge;
pub mod edit_menu;
pub mod editing;
pub mod editor_menu;
pub mod field;
pub mod field_capture;
pub mod field_display;
pub mod field_drag;
pub mod field_geometry;
pub mod field_label;
pub mod field_speech;
pub mod field_spot;
pub mod field_style;
pub mod field_viewport;
pub mod filter;
pub mod focus;
pub mod gesture;
pub mod history;
pub mod hit;
pub mod held_keys;
pub mod hover;
pub mod input_keys;
pub mod key_entry;
pub mod keyboard;
pub mod limits;
pub mod links;
pub mod marks;
pub mod menu;
pub mod menu_events;
pub mod opening;
pub mod page;
pub mod paging;
pub mod pickers;
pub mod pointer_lock;
pub mod pointer;
pub mod popover;
pub mod reorder;
mod pose;
pub use pose::named_anchor;
pub mod reveal;
mod row_press;
pub mod scroll;
pub(crate) mod scroll_bar;
pub mod search;
pub mod selection_geometry;
pub mod shown_text;
pub mod secret;
pub mod seek;
pub mod segments;
pub mod segments_wheel;
pub mod step_slider;
pub mod stretch;
pub mod submenu;
pub mod swipe;
pub mod swipe_drawing;
pub mod swipe_wheel;
pub mod text_actions;
pub mod text_drag;
pub mod text_checking;
pub mod text_drop;
pub mod tab_elements;
pub mod tab_feedback;
mod tab_press;
pub mod tab_session;
pub mod tabs;
pub mod token_input;
pub mod tokens;
pub mod tooltip;
pub mod track;
pub mod tracking;
pub mod typing;
pub mod wheel;
pub mod widgets;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

fn swift_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}
fn swift_max(a: f64, b: f64) -> f64 {
    if b >= a { b } else { a }
}

fn frame_midpoint(origin: f64, length: f64) -> f64 {
    if cfg!(target_vendor = "apple") {
        origin + length / 2.
    } else {
        (origin + (origin + length)) / 2.
    }
}

#[cfg(test)]
mod drops_tests;
#[cfg(test)]
mod track_tests;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod scroll_bar_tests;
