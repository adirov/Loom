#![forbid(unsafe_code)]

use loom_render::{
    Frame,
    scene_lens::{Panel, group_program, program, program_with_path},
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
        outline_blur: None,
        lens_depth: None,
        elevation: None,
        flatten: None,
        clarity: None,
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
        outline_blur: None,
        lens_depth: None,
        elevation: None,
        flatten: None,
        clarity: None,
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

const VIEW: Frame = Frame {
    x: 0.,
    y: 0.,
    width: 400.,
    height: 700.,
};

fn quiet() -> GlassStyle {
    GlassStyle {
        lens: true,
        baked: false,
        dark: true,
        follows_system: true,
        radius: None,
        tint: None,
        strength: 0.3,
        border: true,
        shadow: true,
        force_blur: false,
        custom_tint: false,
        clip: false,
        clear: false,
        outline_blur: None,
        lens_depth: None,
        elevation: None,
        flatten: None,
        clarity: None,
    }
}

fn square(x: f64) -> Frame {
    Frame {
        x,
        y: 100.,
        width: 80.,
        height: 80.,
    }
}

fn one(style: GlassStyle) -> Vec<u8> {
    program(style, None, square(40.), 24., VIEW, 2., true, 1.).unwrap()
}

fn two(style: GlassStyle, spacing: f64, path: Option<&str>) -> Option<Vec<u8>> {
    let panels = [
        Panel {
            stretch: [1.; 2],
            frame: square(40.),
            radius: 40.,
            path: None,
        },
        Panel {
            stretch: [1.; 2],
            frame: square(130.),
            radius: 24.,
            path,
        },
    ];
    group_program(style, None, &panels, spacing, VIEW, 2., 1., true, 1.)
}

const TRIANGLE: Option<&str> = Some("M0 0L10 10L0 10Z");

#[test]
fn glass_without_the_new_options_builds_the_program_of_the_plain_recipe() {
    use loom_glass::{
        Recipe, Rect, Size,
        builder::{Builder, Frame as ProgramFrame, Glass},
        plan::Plan,
    };
    let plain = |frames: &[(Rect, f64)], smoothness| {
        let recipe = Recipe {
            dark: true,
            smoothness,
            ..Recipe::default()
        };
        let mut scene = recipe.scene("", Size::new(400., 700.), 2., frames, 1.);
        scene.render_options.target_gamma = 2.2;
        let plan = Plan::new(&scene, 8.).unwrap();
        let mut builder = Builder::new(ProgramFrame::window(plan.root_pixels));
        assert!(builder.glass(&Glass::new(plan), None));
        builder.finish().unwrap().encoded().unwrap()
    };
    let (first, second) = (
        Rect::new(40., 100., 80., 80.),
        Rect::new(130., 100., 80., 80.),
    );
    assert_eq!(one(quiet()), plain(&[(first, 24.)], 8.));
    assert_eq!(
        two(quiet(), 24., None).unwrap(),
        plain(&[(first, 40.), (second, 24.)], 24.)
    );
    let unused = GlassStyle {
        lens_depth: Some(40.),
        flatten: Some(0.),
        clarity: Some(0.),
        ..quiet()
    };
    assert_eq!(one(unused), one(quiet()));
    assert_eq!(two(unused, 24., None), two(quiet(), 24., None));
    assert_eq!(two(unused, 8., TRIANGLE), two(quiet(), 8., TRIANGLE));
}

#[test]
fn an_outline_blur_merges_the_shapes_of_a_group_and_leaves_a_single_glass_alone() {
    let soft = GlassStyle {
        outline_blur: Some(8.),
        ..quiet()
    };
    assert_eq!(one(soft), one(quiet()));
    assert_ne!(two(soft, 24., None), two(quiet(), 24., None));
    assert_ne!(two(soft, 8., TRIANGLE), two(quiet(), 8., TRIANGLE));
    assert!(two(quiet(), 0., None).is_none());
    assert!(two(soft, 0., None).is_some());
    assert!(two(soft, -1., None).is_none());
    let merged = GlassStyle {
        outline_blur: Some(0.),
        ..quiet()
    };
    assert_ne!(two(merged, 24., None), two(quiet(), 24., None));
    assert_ne!(two(merged, 24., None), two(soft, 24., None));
}

#[test]
fn an_elevation_sets_the_shadow_of_a_single_glass_and_a_group() {
    let lifted = GlassStyle {
        elevation: Some(1.),
        ..quiet()
    };
    assert_ne!(one(lifted), one(quiet()));
    assert_ne!(two(lifted, 24., None), two(quiet(), 24., None));
    assert_ne!(two(lifted, 8., TRIANGLE), two(quiet(), 8., TRIANGLE));
}

#[test]
fn a_flatten_share_changes_a_single_glass_and_a_group() {
    let flat = GlassStyle {
        flatten: Some(1.),
        ..quiet()
    };
    assert_ne!(one(flat), one(quiet()));
    assert_ne!(two(flat, 24., None), two(quiet(), 24., None));
    assert_ne!(two(flat, 8., TRIANGLE), two(quiet(), 8., TRIANGLE));
}

#[test]
fn a_clarity_share_changes_a_single_glass_and_a_group() {
    let clear = GlassStyle {
        clarity: Some(0.5),
        ..quiet()
    };
    assert_ne!(one(clear), one(quiet()));
    assert_ne!(two(clear, 24., None), two(quiet(), 24., None));
    assert_ne!(two(clear, 8., TRIANGLE), two(quiet(), 8., TRIANGLE));
}
