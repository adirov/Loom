use loom_runtime::{
    access::{Reading, Role},
    layout::tree::Kind,
};

#[repr(C)]
pub struct Traits {
    adjust: bool,
    tap: bool,
    press: bool,
    labelled: bool,
    checkmark: bool,
}

pub fn role(kind: u8, t: Traits) -> u8 {
    match Role::infer(
        Kind::from_code(kind).unwrap_or(Kind::Group),
        t.adjust,
        t.tap,
        t.press,
        t.labelled,
        t.checkmark,
    ) {
        Reading::Role(role) => role as u8,
        Reading::Text => 253,
        Reading::Label => 254,
        Reading::Silent => 255,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Actions {
    press: bool,
    adjust: bool,
    pub edit: bool,
}
pub fn actions(
    kind: u8,
    disabled: bool,
    interactive: bool,
    slider: bool,
    press: bool,
    link: bool,
    adjust: bool,
) -> Actions {
    let edit = match Kind::from_code(kind) {
        Some(Kind::Slider) => !disabled && slider,
        Some(Kind::StepSlider) => interactive,
        _ => false,
    };
    Actions {
        press: if press || link {
            !disabled
        } else {
            interactive
        },
        adjust: edit || adjust && !disabled,
        edit,
    }
}

pub fn part(
    kind: u8,
    hidden: bool,
    sensitive: bool,
    reads: bool,
    owns: bool,
    native: bool,
    scroll: bool,
    pager: bool,
) -> u8 {
    if hidden {
        0
    } else if Kind::from_code(kind) == Some(Kind::Segments) && owns {
        1
    } else if sensitive && !reads {
        0
    } else if owns {
        1
    } else if native {
        2
    } else if scroll {
        3
    } else if pager {
        5
    } else {
        6
    }
}

pub fn distance(start: f64, end: f64, low: f64, high: f64) -> f64 {
    if start < low {
        start - low
    } else if end > high {
        (end - high).min(start - low)
    } else {
        f64::NAN
    }
}

pub fn press(
    disabled: bool,
    text: bool,
    link: bool,
    handler: bool,
    single: bool,
    field: bool,
    toggle: bool,
) -> u8 {
    match () {
        _ if disabled && (link || single) => 0,
        _ if text => 1,
        _ if link => 2,
        _ if handler => 3,
        _ if single => 4,
        _ if field => 5,
        _ if toggle => 6,
        _ => 7,
    }
}
