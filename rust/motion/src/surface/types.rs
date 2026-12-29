use crate::{Point, Rect, Size};
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Spring {
    pub damping_ratio: f64,
    pub response: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Kick {
    pub delay: f64,
    pub amplitude: f64,
    pub duration: f64,
    pub kick: Spring,
    pub settle: Spring,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MorphSettings {
    pub speed: f64,
    pub main_eject_spring: Spring,
    pub main_absorb_spring: Spring,
    pub starting_shape_ratio: f64,
    pub growing_intermediate_shape_ratio: f64,
    pub corner_radius_delay: f64,
    pub corner_radius_spring: Spring,
    pub corner_radius_reach: f64,
    pub corner_radius_reopen_delay: f64,
    pub corner_radius_restart_spring: Spring,
    pub gaussian_radius: f64,
    pub smooth_on_spring: Spring,
    pub smooth_off_spring: Spring,
    pub smooth_off_delay_eject: f64,
    pub smooth_off_delay_absorb: f64,
    pub content_blur_radius: f64,
    pub content_fade_spring: Spring,
    pub dismiss_fade_spring: Spring,
    pub blur_out_min_scale: f64,
    pub blur_out_max_scale: f64,
    pub blur_out_scale_from_height: f64,
    pub blur_out_scale_height_span: f64,
    pub lens_blur_radius: f64,
    pub blur_out_spring: Spring,
    pub blur_in_spring: Spring,
    pub blur_in_delay_eject: f64,
    pub blur_in_delay_absorb: f64,
    pub lens_displacement: f64,
    pub lens_displacement_side: f64,
    pub lens_on_spring_eject: Spring,
    pub lens_on_spring_absorb: Spring,
    pub lens_on_delay_eject: f64,
    pub lens_off_spring_eject: Spring,
    pub lens_off_spring_absorb: Spring,
    pub lens_off_delay_eject: f64,
    pub lens_off_delay_absorb: f64,
    pub kick_ejectee: Kick,
    pub kick_absorbee: Kick,
    pub kick_source: Kick,
    pub kick_carry_spring: Spring,
    pub source_kick_carry_spring: Spring,
    pub kick_full_height: f64,
    pub kick_minimum_height: f64,
}

impl Default for MorphSettings {
    fn default() -> Self {
        Self {
            speed: 0.7,
            main_eject_spring: Spring {
                damping_ratio: 0.75,
                response: 0.5,
            },
            main_absorb_spring: Spring {
                damping_ratio: 0.8,
                response: 0.7,
            },
            starting_shape_ratio: 0.5,
            growing_intermediate_shape_ratio: 0.25,
            corner_radius_delay: 0.125,
            corner_radius_spring: Spring {
                damping_ratio: 0.746,
                response: 0.497,
            },
            corner_radius_reach: 1.642,
            corner_radius_reopen_delay: 0.147,
            corner_radius_restart_spring: Spring {
                damping_ratio: 1.0,
                response: 0.286,
            },
            gaussian_radius: 20.0,
            smooth_on_spring: Spring {
                damping_ratio: 1.0,
                response: 0.1,
            },
            smooth_off_spring: Spring {
                damping_ratio: 1.0,
                response: 0.6,
            },
            smooth_off_delay_eject: 0.30,
            smooth_off_delay_absorb: 0.10,
            content_blur_radius: 4.0,
            content_fade_spring: Spring {
                damping_ratio: 1.0,
                response: 0.286,
            },
            dismiss_fade_spring: Spring {
                damping_ratio: 0.85,
                response: 0.35,
            },
            blur_out_min_scale: 1.2,
            blur_out_max_scale: 1.65,
            blur_out_scale_from_height: 215.0,
            blur_out_scale_height_span: 305.0,
            lens_blur_radius: 4.0,
            blur_out_spring: Spring {
                damping_ratio: 1.0,
                response: 0.3,
            },
            blur_in_spring: Spring {
                damping_ratio: 1.0,
                response: 0.357,
            },
            blur_in_delay_eject: 0.139,
            blur_in_delay_absorb: 0.115,
            lens_displacement: 75.0,
            lens_displacement_side: 255.0,
            lens_on_spring_eject: Spring {
                damping_ratio: 1.0,
                response: 0.386,
            },
            lens_on_spring_absorb: Spring {
                damping_ratio: 1.0,
                response: 0.629,
            },
            lens_on_delay_eject: 0.009,
            lens_off_spring_eject: Spring {
                damping_ratio: 1.0,
                response: 0.6,
            },
            lens_off_spring_absorb: Spring {
                damping_ratio: 1.0,
                response: 0.4,
            },
            lens_off_delay_eject: 0.128,
            lens_off_delay_absorb: 0.102,
            kick_ejectee: Kick {
                delay: 0.0134,
                amplitude: 54.1,
                duration: 0.108,
                kick: Spring {
                    damping_ratio: 0.577,
                    response: 0.361,
                },
                settle: Spring {
                    damping_ratio: 0.745,
                    response: 0.518,
                },
            },
            kick_absorbee: Kick {
                delay: 0.0046,
                amplitude: 224.4,
                duration: 0.0144,
                kick: Spring {
                    damping_ratio: 0.867,
                    response: 0.3,
                },
                settle: Spring {
                    damping_ratio: 1.0,
                    response: 0.357,
                },
            },
            kick_source: Kick {
                delay: 0.022,
                amplitude: 36.8,
                duration: 0.15,
                kick: Spring {
                    damping_ratio: 0.629,
                    response: 0.883,
                },
                settle: Spring {
                    damping_ratio: 0.654,
                    response: 0.738,
                },
            },
            kick_carry_spring: Spring {
                damping_ratio: 1.0,
                response: 0.17,
            },
            source_kick_carry_spring: Spring {
                damping_ratio: 1.0,
                response: 0.3,
            },
            kick_full_height: 200.0,
            kick_minimum_height: 60.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuSettings {
    pub press_delay: f64,
    pub hold_delay: f64,
    pub trigger_delay: f64,
    pub reduced_trigger_delay: f64,
    pub press_growth: f64,
    pub press_spring: Spring,
    pub release_spring: Spring,
    pub glow_in_spring: Spring,
    pub glow_out_spring: Spring,
    pub halo_scale: f64,
    pub halo_release_scale: f64,
    pub row_height: f64,
    pub row_inset: Size,
    pub highlight_radius: f64,
    pub highlight_delay: f64,
    pub highlight_fade_spring: Spring,
    pub highlight_slide_spring: Spring,
    pub drag_slop: f64,
    pub outside_tap_limit: f64,
    pub stretch_margin: f64,
    pub stretch_range: f64,
    pub stretch_travel: f64,
    pub stretch_lead: f64,
    pub stretch_velocity_smoothing: f64,
    pub stretch_drag_spring: Spring,
    pub stretch_track_spring: Spring,
    pub stretch_release_spring: Spring,
    pub source_stretch_slack: f64,
    pub source_stretch_range: f64,
    pub source_stretch_spring: Spring,
    pub source_stretch_release_spring: Spring,
    pub touch_glow_size: f64,
    pub touch_glow_late_size: f64,
    pub touch_glow_opacity: f64,
    pub touch_glow_late_opacity: f64,
    pub touch_glow_late_delay: f64,
    pub touch_glow_late_spring: Spring,
    pub caption_opening_fade: Point,
    pub caption_closing_fade: Point,
    pub caption_rate: f64,
    pub reduced_menu_in_spring: Spring,
    pub reduced_source_out_spring: Spring,
    pub reduced_menu_out_spring: Spring,
    pub reduced_source_in_spring: Spring,
}

impl Default for MenuSettings {
    fn default() -> Self {
        Self {
            press_delay: 0.025,
            hold_delay: 0.150,
            trigger_delay: 0.040,
            reduced_trigger_delay: 0.050,
            press_growth: 16.0,
            press_spring: Spring {
                damping_ratio: 0.625,
                response: 0.265,
            },
            release_spring: Spring {
                damping_ratio: 0.375,
                response: 0.4,
            },
            glow_in_spring: Spring {
                damping_ratio: 1.0,
                response: 0.1,
            },
            glow_out_spring: Spring {
                damping_ratio: 1.0,
                response: 0.5,
            },
            halo_scale: 1.5,
            halo_release_scale: 6.0,
            row_height: 42.0,
            row_inset: Size {
                width: 10.,
                height: 10.,
            },
            highlight_radius: 21.0,
            highlight_delay: 0.180,
            highlight_fade_spring: Spring {
                damping_ratio: 1.0,
                response: 0.3,
            },
            highlight_slide_spring: Spring {
                damping_ratio: 1.0,
                response: 0.12,
            },
            drag_slop: 10.0,
            outside_tap_limit: 1.5,
            stretch_margin: 20.0,
            stretch_range: 6000.0,
            stretch_travel: 148.0,
            stretch_lead: 0.67,
            stretch_velocity_smoothing: 0.025,
            stretch_drag_spring: Spring {
                damping_ratio: 0.56,
                response: 0.53,
            },
            stretch_track_spring: Spring {
                damping_ratio: 0.45,
                response: 0.13,
            },
            stretch_release_spring: Spring {
                damping_ratio: 0.5,
                response: 0.59,
            },
            source_stretch_slack: 20.0,
            source_stretch_range: 2000.0,
            source_stretch_spring: Spring {
                damping_ratio: 0.59,
                response: 0.28,
            },
            source_stretch_release_spring: Spring {
                damping_ratio: 0.49,
                response: 0.42,
            },
            touch_glow_size: 160.0,
            touch_glow_late_size: 320.0,
            touch_glow_opacity: 0.5,
            touch_glow_late_opacity: 0.25,
            touch_glow_late_delay: 0.38,
            touch_glow_late_spring: Spring {
                damping_ratio: 1.0,
                response: 0.5,
            },
            caption_opening_fade: Point { x: 0.88, y: 0.94 },
            caption_closing_fade: Point { x: 0.78, y: 0.97 },
            caption_rate: 12.0,
            reduced_menu_in_spring: Spring {
                damping_ratio: 1.0,
                response: 0.5,
            },
            reduced_source_out_spring: Spring {
                damping_ratio: 1.0,
                response: 0.4,
            },
            reduced_menu_out_spring: Spring {
                damping_ratio: 1.0,
                response: 0.4,
            },
            reduced_source_in_spring: Spring {
                damping_ratio: 1.0,
                response: 0.5,
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Value {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
    pub spring: Spring,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Change {
    pub at: f64,
    pub target: f64,
    pub spring: Spring,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Channel {
    pub current: Value,
    pub changes: [Change; 2],
    pub count: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Impulse {
    pub kick: Kick,
    pub start: f64,
    pub weight: f64,
    pub source: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Shape {
    pub center: Point,
    pub size: Size,
    pub radius: f64,
    pub scale: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct MorphFrame {
    pub progress: f64,
    pub shape: Shape,
    pub source: Shape,
    pub kick: f64,
    pub source_kick: f64,
    pub outline_blur: f64,
    pub lens_scale: f64,
    pub lens_blur: f64,
    pub lens_depth: f64,
    pub presence: f64,
    pub retention: f64,
    pub elevation: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Morph {
    pub settings: MorphSettings,
    pub source: Rect,
    pub destination: Rect,
    pub destination_radius: f64,
    pub time: f64,
    pub presented: bool,
    pub progress: Value,
    pub presence: Value,
    pub retention: Value,
    pub carried: Value,
    pub source_carried: Value,
    pub rounding: Channel,
    pub neck: Channel,
    pub defocus: Channel,
    pub lens: Channel,
    pub zoom: Channel,
    pub impulses: [Impulse; 2],
    pub count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Give {
    pub drag_x: Value,
    pub drag_y: Value,
    pub band_x: Value,
    pub band_y: Value,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct MenuFrame {
    pub morph: MorphFrame,
    pub stretch: Size,
    pub highlight: Rect,
    pub highlight_opacity: f64,
    pub touch_glow_center: Point,
    pub touch_glow_size: f64,
    pub touch_glow_opacity: f64,
    pub press_glow: f64,
    pub halo_scale: f64,
    pub menu_opacity: f64,
    pub source_opacity: f64,
    pub menu_content_opacity: f64,
    pub source_content_opacity: f64,
    pub menu_content_blur: f64,
    pub source_content_blur: f64,
    pub caption_opacity: f64,
    pub shows_menu: bool,
    pub shows_source: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Menu {
    pub morph: Morph,
    pub settings: MenuSettings,
    pub destination: Rect,
    pub row_count: isize,
    pub highlighted_row: isize,
    pub selection: isize,
    pub time: f64,
    pub caption: f64,
    pub finger: Point,
    pub touch_origin: Point,
    pub drag_origin: Point,
    pub velocity: Point,
    pub deadlines: [f64; 6],
    pub touch: u8,
    pub scheduled: u8,
    pub reduced: bool,
    pub presented: bool,
    pub opened_by_hold: bool,
    pub caption_limited: bool,
    pub opened: bool,
    pub dismissed: bool,
    pub press: Value,
    pub anchor: Value,
    pub press_glow: Value,
    pub halo: Value,
    pub highlight_top: Value,
    pub highlight_opacity: Value,
    pub glow_size: Value,
    pub glow_opacity: Value,
    pub menu_alpha: Value,
    pub source_alpha: Value,
    pub menu_give: Give,
    pub source_give: Give,
}
