#![forbid(unsafe_code)]

use loom_render::{
    Frame,
    drawing::{Affine, Command, Display, Effect, Pixels, Scene, Shell, Step},
    list::{Error, Surface},
    picture_layer::PictureLayer,
    scene_drawing::SceneDrawing,
    software::{PaintError, paint},
};
use std::sync::Arc;

fn rect(x: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y: 0.,
        width,
        height,
    }
}

fn shell(frame: Frame) -> Shell {
    Shell {
        frame,
        radii: [0.; 4],
        smooth: false,
    }
}

fn draw(
    bounds: Frame,
    scale: f32,
    source: Pixels,
    steps: &[Step],
) -> Result<PictureLayer, PaintError> {
    let mut scene = Scene::default();
    scene.pixels.push(Arc::new(source));
    scene.commands.extend(steps.iter().map(|&step| Command {
        element: 0,
        instance: 0,
        step,
    }));
    let drawing = SceneDrawing::new(&scene, bounds, &(), &Display::default())?;
    let surface = Surface {
        width: bounds.width as f32,
        height: bounds.height as f32,
        scale,
        effects: true,
    };
    paint(surface, drawing.list(), &drawing.content)
}

#[test]
fn scene_pixels_keep_premultiplied_bgra_and_row_order_without_a_picture_source() {
    let frame = rect(0., 2., 2.);
    let bytes = [16, 32, 96, 128, 0, 0, 0, 0, 255, 0, 0, 255, 0, 255, 0, 255];
    let image = draw(
        frame,
        1.,
        Pixels {
            width: 2,
            height: 2,
            bgra: bytes.to_vec(),
        },
        &[Step::Pixels {
            shell: shell(frame),
            picture: 0,
            frame,
        }],
    )
    .unwrap();
    assert_eq!(image.bgra(), bytes);
}

#[test]
fn a_camera_keeps_the_device_pixels_of_tiles_and_translated_sprites() {
    let frame = rect(0., 4., 4.);
    let picture = Step::Pixels {
        shell: shell(frame),
        picture: 0,
        frame,
    };
    let steps = [
        Step::Group {
            effect: Effect::Transform(Affine::scaled(1.25, 1.25)),
            end: 4,
        },
        picture,
        Step::Group {
            effect: Effect::Transform(Affine::moved(4., 0.)),
            end: 4,
        },
        picture,
    ];
    for scale in [1, 2] {
        let side = 5 * scale;
        let bgra: Vec<_> = (0..side * side)
            .flat_map(|i| [i as u8, 255 - i as u8, (i % 2) as u8 * 255, 255])
            .collect();
        let expected: Vec<_> = bgra
            .chunks_exact(4 * side as usize)
            .flat_map(|row| row.iter().chain(row).copied())
            .collect();
        let image = draw(
            rect(0., 10., 5.),
            scale as f32,
            Pixels {
                width: side,
                height: side,
                bgra,
            },
            &steps,
        )
        .unwrap();
        assert_eq!(image.bgra(), expected);
    }
}

#[test]
fn a_wallpaper_samples_the_whole_padded_picture_through_its_visible_shell() {
    let bounds = rect(0., 4., 1.);
    for (scale, red) in [
        (1., &[0u8, 80, 120, 0][..]),
        (2., &[0u8, 0, 70, 90, 110, 130, 0, 0][..]),
    ] {
        let image = draw(
            bounds,
            scale,
            Pixels {
                width: 4,
                height: 1,
                bgra: [40, 80, 120, 160]
                    .into_iter()
                    .flat_map(|r| [0, 0, r, 255])
                    .collect(),
            },
            &[Step::Pixels {
                shell: shell(rect(1., 2., 1.)),
                picture: 0,
                frame: bounds,
            }],
        )
        .unwrap();
        let row: Vec<_> = red
            .iter()
            .flat_map(|&r| [0, 0, r, if r == 0 { 0 } else { 255 }])
            .collect();
        assert_eq!(image.bgra(), row.repeat(scale as usize));
    }
}

#[test]
fn clipping_a_negative_origin_keeps_the_visible_texel_and_empty_frames_draw_nothing() {
    let bounds = rect(0., 2., 1.);
    for (frame, expected) in [
        (rect(-1., 2., 1.), [0, 32, 0, 255, 0, 0, 0, 0]),
        (rect(-2., 2., 1.), [0; 8]),
        (rect(1., 0., 1.), [0; 8]),
    ] {
        let image = draw(
            bounds,
            1.,
            Pixels {
                width: 2,
                height: 1,
                bgra: vec![64, 0, 0, 255, 0, 32, 0, 255],
            },
            &[Step::Pixels {
                shell: shell(frame),
                picture: 0,
                frame,
            }],
        )
        .unwrap();
        assert_eq!(image.bgra(), expected);
    }
}

#[test]
fn rounded_pixels_keep_their_parent_opacity_and_do_not_clip_the_next_item() {
    let bounds = rect(0., 9., 8.);
    let frame = rect(0., 8., 8.);
    let image = draw(
        bounds,
        1.,
        Pixels {
            width: 1,
            height: 1,
            bgra: vec![0, 0, 128, 128],
        },
        &[
            Step::Group {
                effect: Effect::Opacity(0.5),
                end: 2,
            },
            Step::Pixels {
                shell: Shell {
                    radii: [4., 0., 0., 0.],
                    ..shell(frame)
                },
                picture: 0,
                frame,
            },
            Step::Fill {
                shell: shell(rect(8., 1., 8.)),
                color: [0., 1., 0., 1.],
            },
        ],
    )
    .unwrap();
    let row = &image.bgra().as_chunks::<4>().0[..9];
    assert_eq!(row[0], [0; 4]);
    assert_eq!(row[7], [0, 0, 64, 64]);
    assert_eq!(row[8], [0, 255, 0, 255]);
}

#[test]
fn scene_pixels_validate_the_index_frame_rows_and_byte_limit() {
    let bounds = rect(0., 1., 1.);
    let render = |picture, frame, width, height, size| {
        draw(
            bounds,
            1.,
            Pixels {
                width,
                height,
                bgra: vec![0; size],
            },
            &[Step::Pixels {
                shell: shell(bounds),
                picture,
                frame,
            }],
        )
    };
    assert_eq!(render(1, bounds, 1, 1, 4).err(), Some(Error::Index.into()));
    for x in [f64::NAN, f64::INFINITY, f64::MAX] {
        assert_eq!(
            render(0, rect(x, 1., 1.), 1, 1, 4).err(),
            Some(Error::Geometry.into())
        );
    }
    for (width, height, len) in [
        (0, 1, 4),
        (1, 0, 0),
        (2, 2, 12),
        (1, 1, 8),
        (u32::MAX, u32::MAX, 4),
    ] {
        assert_eq!(
            render(0, bounds, width, height, len).err(),
            Some(PaintError::Unsupported("invalid pixel rows"))
        );
    }
    assert!(render(0, bounds, 1024, 1024, 1 << 22).is_ok());
    assert_eq!(
        render(0, bounds, 1024, 1025, (1 << 22) + 4096).err(),
        Some(PaintError::Unsupported("pixels over 4 MiB"))
    );
}
