use crate::scroll::ControlRect;
use loom_runtime::controls::track;

pub fn prune(count: isize) -> bool {
    count > track::COUNTER_KEY_PRUNE_THRESHOLD as isize
}

use loom_motion::{Curve, CurveKind, modal};

#[repr(C)]
#[derive(Default)]
pub struct DropLook {
    duration: f64,
    fade: f64,
    span: f64,
    opacity: f64,
    scale: f64,
    zoom: bool,
}
pub fn drop_look(scale: f64, duration: f64, fade: f64, spring: bool, elapsed: f64) -> DropLook {
    let duration = duration.max(0.01);
    let fade = fade.max(0.01);
    let progress = |duration| {
        if spring {
            Curve::new(
                CurveKind::Spring {
                    mass: 3.,
                    stiffness: 1000.,
                    damping: 500.,
                    spring_duration: 0.5,
                },
                duration,
                0.,
            )
        } else {
            Curve::named("easeInOut", duration, 0.)
        }
        .progress(elapsed)
    };
    let mut result = DropLook {
        duration,
        fade,
        span: duration.max(fade),
        zoom: scale != 1.,
        ..Default::default()
    };
    if elapsed.is_finite() {
        result.opacity = (1. - progress(fade)).clamp(0., 1.);
        result.scale = if result.zoom {
            (1. + (scale - 1.) * progress(duration)).max(0.)
        } else {
            1.
        };
    }
    result
}
pub fn visible(r: ControlRect) -> bool {
    r.width > 0. && r.height > 0.
}
pub fn content(inset: ControlRect, frame: ControlRect) -> ControlRect {
    if visible(inset) {
        ControlRect {
            x: frame.x + inset.x,
            y: frame.y + inset.y,
            ..inset
        }
    } else {
        frame
    }
}
pub fn crop(frame: ControlRect, bounds: ControlRect) -> ControlRect {
    if visible(bounds)
        && let Some(shown) = modal::intersection(frame.menu_rect(), bounds.menu_rect())
        && shown.width() > 0.
        && shown.height() > 0.
    {
        return ControlRect {
            x: (shown.min_x() - bounds.x) / bounds.width,
            y: (shown.min_y() - bounds.y) / bounds.height,
            width: shown.width() / bounds.width,
            height: shown.height() / bounds.height,
        };
    }
    ControlRect::default()
}
pub fn accepts(r: ControlRect, bounds: ControlRect) -> bool {
    visible(r)
        && r.x + 1. >= bounds.x
        && r.y + 1. >= bounds.y
        && r.x + r.width - 1. <= bounds.x + bounds.width
        && r.y + r.height - 1. <= bounds.y + bounds.height
}
pub fn target(sides: &[f64]) -> ControlRect {
    if let &[x, y, width, height] = sides
        && sides.iter().all(|v| v.is_finite())
        && width > 0.
        && height > 0.
    {
        ControlRect {
            x,
            y,
            width,
            height,
        }
    } else {
        ControlRect::default()
    }
}

#[cfg(test)]
mod landing_tests {
    use super::*;
    #[test]
    fn target_clipping_and_normalized_ghost_crop() {
        let bounds = target(&[10., 20., 100., 50.]);
        assert!(accepts(target(&[9., 19., 102., 52.]), bounds));
        assert!(!accepts(target(&[9., 19., 103., 52.]), bounds));
        let clipped = crop(target(&[0., 45., 60., 50.]), bounds);
        assert_eq!(
            (clipped.x, clipped.y, clipped.width, clipped.height),
            (0., 0.5, 0.5, 0.5)
        );
        assert!(!visible(target(&[0., 0., 1., f64::INFINITY])));
        assert_eq!(content(target(&[5., 6., 3., 4.]), bounds).x, 15.);
    }
    #[test]
    fn drop_uses_independent_opacity_and_scale_clocks() {
        let start = drop_look(0.5, 0.4, 0.2, false, 0.);
        assert_eq!((start.span, start.opacity, start.scale), (0.4, 1., 1.));
        let midway = drop_look(0.5, 0.4, 0.2, false, 0.2);
        assert_eq!(midway.opacity, 0.);
        assert!((midway.scale - 0.75).abs() < 0.00001);
    }
}
