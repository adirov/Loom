#![forbid(unsafe_code)]

use loom_render::{
    Frame,
    scene_lens::{program, program_with_path},
};
use loom_runtime::display::GlassStyle;

#[test]
fn zoomed_glass_scales_the_plan_instead_of_shrinking_the_unzoomed_frame() {
    let viewport = Frame {
        width: 380.,
        height: 440.,
        ..Frame::default()
    };
    let frame = Frame {
        x: 100.,
        y: 120.,
        width: 140.,
        height: 140.,
    };
    let style = GlassStyle {
        lens: true,
        baked: false,
        dark: true,
        follows_system: true,
        radius: Some(24.),
        tint: None,
        strength: 0.3,
        border: true,
        shadow: true,
        force_blur: false,
        custom_tint: false,
        clip: true,
        clear: false,
    };
    let zoom = 0.5;
    let zoomed = program_with_path(style, None, frame, 24., [1.; 2], viewport, 2., zoom, true, 1., None).unwrap();
    let shrunk = Frame {
        x: frame.x * zoom,
        y: frame.y * zoom,
        width: frame.width * zoom,
        height: frame.height * zoom,
    };
    let unzoomed = program_with_path(style, None, shrunk, 12., [1.; 2], viewport, 2., 1., true, 1., None).unwrap();
    assert_ne!(zoomed, unzoomed);
    assert!(program_with_path(style, None, frame, 24., [1.; 2], viewport, 2., 0., true, 1., None).is_none());
    let still = program_with_path(style, None, frame, 24., [1.; 2], viewport, 2., 1., true, 1., None).unwrap();
    let stretched = program_with_path(style, None, frame, 24., [1.02, 0.97], viewport, 2., 1., true, 1., None).unwrap();
    assert_ne!(still, stretched);
    assert!(program_with_path(style, None, frame, 24., [1., 0.], viewport, 2., 1., true, 1., None).is_none());
}

#[test]
fn window_glass_uses_the_device_scale_and_rejects_invalid_panels() {
    let viewport = Frame {
        width: 380.,
        height: 440.,
        ..Frame::default()
    };
    let frame = Frame {
        x: 16.,
        y: 16.,
        width: 36.,
        height: 36.,
    };
    let style = GlassStyle {
        lens: true,
        baked: false,
        dark: true,
        follows_system: true,
        radius: Some(18.),
        tint: None,
        strength: 0.3,
        border: true,
        shadow: true,
        force_blur: false,
        custom_tint: false,
        clip: true,
        clear: false,
    };
    let encode = |style, frame, scale| program(style, None, frame, 18., viewport, scale, false, 1.);
    let first = encode(style, frame, 1.).unwrap();
    assert!(!first.is_empty());
    assert_ne!(first, encode(style, frame, 2.).unwrap());
    assert!(
        encode(
            GlassStyle {
                lens: false,
                ..style
            },
            frame,
            2.
        )
        .is_none()
    );
    for bad in [0., -1., f64::NAN, f64::INFINITY, f64::MAX] {
        assert!(encode(style, frame, bad).is_none());
        assert!(
            encode(
                style,
                Frame {
                    width: bad,
                    ..frame
                },
                1.
            )
            .is_none()
        );
    }
}
