#![forbid(unsafe_code)]
use loom_render::{
    Frame,
    list::{BoxShape, Command, DisplayList, Error, Picture, Surface},
    runtime::{Display, RuntimeFrame},
    software::{Bitmap, PaintError, PictureSource, paint, paint_with_pictures},
};

fn picture() -> Picture {
    let frame = Frame {
        width: 4.,
        height: 2.,
        ..Frame::default()
    };
    Picture {
        handle: 7,
        time: 0.,
        shape: BoxShape {
            frame,
            ..BoxShape::default()
        },
        image: frame,
        tint: None,
        opacity: 1.,
        grows: 1.,
    }
}

#[test]
fn a_bitmap_has_to_come_from_a_source() {
    let list = DisplayList {
        commands: &[Command::Picture(0)],
        pictures: &[picture()],
        ..DisplayList::default()
    };
    let surface = Surface {
        width: 4.,
        height: 2.,
        scale: 1.,
        effects: true,
    };
    assert_eq!(
        paint(surface, list, &Display::default()).err(),
        Some(PaintError::Unsupported("picture"))
    );
}

const TILE: [u8; 32] = [
    0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0, 0, 128, 128, 128, 128, 128, 0, 128,
    128, 0, 128, 128, 255, 255, 255, 255,
];

fn full_pixel(i: usize) -> [u8; 4] {
    [(13 * i) as u8, (5 * i) as u8, (3 * i) as u8, 255]
}

struct Tile;

impl PictureSource for Tile {
    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        if handle == 10 {
            return Ok(());
        }
        if handle == 11 {
            let bitmap = Bitmap::new(&TILE, 4, 2, 16).unwrap();
            draw(bitmap)?;
            return draw(bitmap);
        }
        if handle == 9 {
            return draw(Bitmap::new(&TILE.repeat(1024), 1024, 8, 4096).unwrap());
        }
        if handle == 12 {
            let pixels: Vec<_> = (0..867 * 518).map(full_pixel).collect();
            return draw(Bitmap::new(pixels.as_flattened(), 867, 518, 867 * 4).unwrap());
        }
        if handle != 7 {
            return Err(PaintError::Unsupported("missing picture"));
        }
        draw(Bitmap::new(&TILE, 4, 2, 16).unwrap())
    }
}

#[test]
fn the_decoded_bitmap_keeps_its_channels_and_refuses_a_missing_handle() {
    let surface = Surface {
        width: 4.,
        height: 2.,
        scale: 1.,
        effects: true,
    };
    let frame = RuntimeFrame {
        display: &Display::default(),
        resources: &(),
    };
    let show = |p| {
        paint_with_pictures(
            surface,
            DisplayList {
                commands: &[Command::Picture(0)],
                pictures: &[p],
                ..DisplayList::default()
            },
            frame,
            None,
            &Tile,
        )
    };
    assert_eq!(show(picture()).unwrap().bgra(), TILE);
    assert_eq!(
        show(Picture {
            handle: 8,
            ..picture()
        })
        .err(),
        Some(PaintError::Unsupported("missing picture"))
    );
    assert_eq!(
        show(Picture {
            time: f64::NAN,
            ..picture()
        })
        .err(),
        Some(PaintError::Invalid(Error::Geometry))
    );
    for (handle, reason) in [
        (10, "missing picture"),
        (11, "multiple picture frames"),
    ] {
        assert_eq!(
            show(Picture {
                handle,
                opacity: 0.,
                ..picture()
            })
            .err(),
            Some(PaintError::Unsupported(reason))
        );
    }
    let invisible = Picture {
        handle: 9,
        opacity: 0.,
        ..picture()
    };
    assert_eq!(show(invisible).unwrap().bgra(), [0; 32]);
    let empty = Picture {
        image: Frame::default(),
        ..picture()
    };
    assert!(show(empty).unwrap().bgra().iter().all(|&b| b == 0));
    for width in [-1., f64::INFINITY, f64::NAN] {
        let invalid = Picture {
            image: Frame {
                width,
                ..picture().image
            },
            ..picture()
        };
        assert_eq!(
            show(invalid).err(),
            Some(PaintError::Invalid(Error::Geometry))
        );
    }
}

#[test]
fn a_large_picture_uses_its_full_destination_size_before_clipping() {
    let wide = Picture {
        handle: 9,
        image: Frame {
            width: 512.,
            height: 4.,
            ..Frame::default()
        },
        ..picture()
    };
    let draw = |scale| {
        paint_with_pictures(
            Surface {
                width: 4.,
                height: 2.,
                scale,
                effects: true,
            },
            DisplayList {
                commands: &[Command::Picture(0)],
                pictures: &[wide],
                ..DisplayList::default()
            },
            RuntimeFrame {
                display: &Display::default(),
                resources: &(),
            },
            None,
            &Tile,
        )
        .unwrap()
    };
    let reduced = [
        0, 128, 128, 255, 128, 0, 0, 128, 64, 128, 64, 128, 192, 128, 192, 192,
    ];
    assert_eq!(draw(1.).bgra(), reduced.repeat(2));
    assert_eq!(draw(2.).bgra(), TILE.repeat(4));
}

#[test]
fn a_centered_tile_at_native_size_uses_the_nearest_column_and_row() {
    let page = r#"Image("probe").frame(width: 3, height: 1).contentMode("center")"#;
    let image = sample(page, 1., 3., 1.).unwrap();
    assert_eq!(image.bgra(), &TILE[20..]);
}

#[test]
fn a_positive_half_pixel_keeps_the_same_crop_far_across_the_page() {
    for width in [5usize, 6005] {
        let page = format!(
            r#"ZStack {{ Image("probe").frame(width: 3, height: 1).contentMode("center") }}.frame(width: {width}, height: 3)"#
        );
        let image = sample(&page, 1., width as f32, 3.).unwrap();
        let first = width + (width - 3) / 2;
        let (before, rest) = image.bgra().split_at(first * 4);
        let (row, after) = rest.split_at(12);
        assert_eq!(row, &TILE[20..], "width {width}");
        assert!(before.iter().chain(after).all(|&b| b == 0));
    }
}

#[test]
fn a_large_centered_picture_at_native_size_uses_the_nearest_row() {
    let page = r#"Image("full").frame(width: 9, height: 9).contentMode("center")"#;
    let image = sample(page, 1., 9., 9.).unwrap();
    let expected: Vec<u8> = (255..264)
        .flat_map(|y| (429..438).flat_map(move |x| full_pixel(y * 867 + x)))
        .collect();
    assert_eq!(image.bgra(), expected);
}

fn sample(
    source: &str,
    scale: f32,
    width: f32,
    height: f32,
) -> Result<loom_render::picture_layer::PictureLayer, PaintError> {
    use loom_compiler::{Options, libraries::Libraries};
    use loom_render::{
        TableRange,
        bindings::{PageScene, Prepared},
        geometry::Affine,
        list::Revision,
        page_images::{ImageAsset, PageImages},
        runtime::{AccessHost, Grid, Page, PageSurface, Size},
        scene_drawing::SceneDrawing,
        text::{TextAnswer, TextHost, TextItem},
    };
    use loom_runtime::model::Trust;

    fn asset(name: &str) -> (u32, Size) {
        let (handle, width, height) = match name {
            "wide" => (9, 1024., 8.),
            "full" => (12, 867., 518.),
            _ => (7, 4., 2.),
        };
        (handle, Size { width, height })
    }

    struct Host;
    impl AccessHost for Host {}
    impl TextHost for Host {
        fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
            panic!("unexpected text")
        }
        fn image(&mut self, name: &str) -> Size {
            asset(name).1
        }
    }

    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let bytes = loom_compiler::compile(source, &options)
        .unwrap()
        .document
        .encoded()
        .unwrap();
    let surface = Surface {
        width,
        height,
        scale,
        effects: true,
    };
    let bounds = Frame {
        width: width.into(),
        height: height.into(),
        ..Frame::default()
    };
    let screen = PageSurface {
        viewport: Size {
            width: width.into(),
            height: height.into(),
        },
        grid: Grid {
            backing: scale.into(),
            ..Grid::default()
        },
        ..Default::default()
    };
    let page = Page::open_bytes(&bytes, Trust::App, &[], &[], screen, &mut Host).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut images = PageImages::default();
    images.prepare(&snapshot, Affine::IDENTITY, |request| {
        let (handle, size) = asset(&request.name);
        Ok(Some(ImageAsset {
            handle,
            size,
            tint: request.tint_rgba,
            time: 0.,
            grows: 1.,
            viewport: None,
        }))
    })?;
    let scene = PageScene::new(
        &snapshot,
        Prepared {
            image_rows: Some((&images, Revision::from(&snapshot))),
            ..Prepared::default()
        },
    );
    let runtime = scene.frame();
    if let Some(scene) = snapshot.display.drawing() {
        let drawing = SceneDrawing::new(scene, bounds, runtime.resources, snapshot.display)?;
        paint_with_pictures(surface, drawing.list(), drawing.frame(runtime), None, &Tile)
    } else {
        let list = DisplayList {
            commands: &[Command::Layers(TableRange {
                start: 0,
                count: runtime.display.layers.len() as u32,
            })],
            ..DisplayList::default()
        };
        paint_with_pictures(surface, list, runtime, None, &Tile)
    }
}

#[test]
fn a_fitted_picture_covers_the_edges_of_the_visible_rows_and_columns() {
    let rows = r#"Image("probe").frame(width: 4, height: 3).contentMode("fit")"#;
    let image = sample(rows, 1., 4., 3.).unwrap();
    assert_eq!(
        image.bgra(),
        [
            0, 0, 127, 127, 0, 127, 0, 127, 127, 0, 0, 127, 0, 0, 0, 0, 0, 128, 128, 128, 128, 128,
            0, 128, 128, 0, 128, 128, 255, 255, 255, 255, 0, 64, 64, 64, 64, 64, 0, 64, 64, 0, 64,
            64, 128, 128, 128, 128,
        ]
    );

    let columns = r#"Image("probe").frame(width: 7, height: 2).contentMode("fit")"#;
    let image = sample(columns, 1., 7., 2.).unwrap();
    assert_eq!(
        image.bgra(),
        [
            0, 0, 0, 0, 0, 0, 128, 128, 0, 255, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 64, 64, 64, 128, 128, 0, 128, 128, 0, 128, 128, 255, 255, 255,
            255, 128, 128, 128, 128, 0, 0, 0, 0,
        ]
    );
}

#[test]
fn both_edges_of_a_fitted_picture_can_fall_in_the_same_pixel() {
    let tiny = r#"Image("probe").frame(width: 1, height: 1).contentMode("fit")"#;
    assert_eq!(sample(tiny, 1., 1., 1.).unwrap().bgra(), [64, 48, 16, 96]);
    assert_eq!(
        sample(tiny, 2., 1., 1.).unwrap().bgra(),
        [0, 64, 64, 127, 64, 0, 0, 64, 32, 64, 32, 64, 96, 64, 96, 96]
    );
}

#[test]
fn a_faded_picture_with_fractional_edges_stays_refused() {
    let source = r##"ZStack {
        Rect().frame(width: 11, height: 9).fill("#305880C0")
        Image("probe").frame(width: 9, height: 7).contentMode("fit").opacity(0.5)
    }.frame(width: 11, height: 9)"##;
    for scale in [1., 2.] {
        assert_eq!(
            sample(source, scale, 11., 9.).err(),
            Some(PaintError::Unsupported("picture between pixels")),
            "{scale}x"
        );
    }
}

#[test]
fn an_unsnapped_sliver_is_drawn_locally_before_it_moves() {
    let page = r#"ZStack {
        Image("probe").frame(width: 0.25, height: 1).contentMode("stretch").pixelSnap(false)
    }.frame(width: 8, height: 6)"#;
    let mut expected = [[0; 4]; 8 * 6];
    for y in [2, 3] {
        expected[y * 8 + 3] = [2; 4];
        expected[y * 8 + 4] = [14; 4];
    }
    assert_eq!(sample(page, 1., 8., 6.).unwrap().bgra(), expected.as_flattened());
}

#[test]
fn a_picture_is_made_smaller_for_the_size_at_which_its_layer_draws_it() {
    let show = |grows| {
        let picture = Picture { handle: 12, grows, ..picture() };
        let list = DisplayList { commands: &[Command::Picture(0)], pictures: &[picture], ..DisplayList::default() };
        let frame = RuntimeFrame { display: &Display::default(), resources: &() };
        let surface = Surface { width: 4., height: 2., scale: 1., effects: true };
        paint_with_pictures(surface, list, frame, None, &Tile).unwrap().bgra().to_vec()
    };
    assert_eq!(show(0.), show(1.));
    assert_ne!(show(250.), show(1.));
}

fn desktop_difference(actual: &[u8], reference: &mut &[u8]) -> String {
    let (page, rest) = reference.split_at(actual.len());
    *reference = rest;
    let mut changed = 0;
    let mut max = [0; 4];
    for (&[b, g, r, a], expected) in actual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(page.as_chunks::<4>().0)
    {
        let rgba = [r, g, b, a];
        changed += usize::from(rgba != *expected);
        for i in 0..4 {
            max[i] = max[i].max(rgba[i].abs_diff(expected[i]));
        }
    }
    let [r, g, b, a] = max;
    format!("{changed}/{r},{g},{b},{a}")
}

#[test]
fn a_sliced_tile_leaves_out_the_empty_middle_row() {
    let mut expected = [0; 8 * 6 * 4];
    expected[..32].copy_from_slice(&[
        0, 0, 255, 255, 0, 255, 0, 255, 0, 255, 0, 255, 85, 170, 0, 255, 170, 85, 0, 255, 255, 0,
        0, 255, 255, 0, 0, 255, 0, 0, 0, 0,
    ]);
    expected[5 * 32..].copy_from_slice(&[
        0, 128, 128, 128, 128, 128, 0, 128, 128, 128, 0, 128, 128, 85, 43, 128, 128, 43, 85, 128,
        128, 0, 128, 128, 128, 0, 128, 128, 255, 255, 255, 255,
    ]);
    for mode in ["slice 1", "nine 1"] {
        let page = format!(r#"Image("probe").frame(width: 8, height: 6).contentMode("{mode}")"#);
        assert_eq!(
            sample(&page, 1., 8., 6.).unwrap().bgra(),
            expected,
            "{mode}"
        );
    }
}

#[test]
fn picture_pages_match_the_desktop_at_both_scales() {
    let mut reference = include_bytes!("../proof/software/pictures.rgba").as_slice();
    for row in include_str!("../proof/software/pictures.txt").lines() {
        let [name, w, h, one, two, source]: [&str; 6] =
            row.splitn(6, '|').collect::<Vec<_>>().try_into().unwrap();
        for (scale, expected) in [(1., one), (2., two)] {
            let result = sample(source, scale, w.parse().unwrap(), h.parse().unwrap());
            match result {
                Ok(layer) if expected == "no frame" => {
                    assert!(
                        layer.bgra().iter().any(|&byte| byte != 0),
                        "{name} {scale}x"
                    )
                }
                Ok(layer) => assert_eq!(
                    desktop_difference(layer.bgra(), &mut reference),
                    expected,
                    "{name} {scale}x"
                ),
                Err(PaintError::Unsupported(reason)) => {
                    assert_eq!(reason, expected, "{name} {scale}x")
                }
                Err(e) => panic!("{name} {scale}x: {e:?}"),
            }
        }
    }
    assert!(reference.is_empty());
}

#[test]
fn a_tinted_picture_is_cut_and_sampled_like_any_other() {
    let clipped = |look: &str| {
        let page = format!(
            r#"ZStack {{
                ZStack {{ Image("probe").frame(width: 8, height: 6).contentMode("stretch"){look} }}
                    .frame(width: 4, height: 4).clip(true)
            }}.frame(width: 8, height: 6)"#
        );
        sample(&page, 1., 8., 6.).unwrap()
    };
    let (plain, tinted) = (clipped(""), clipped(r##".tint("#FF0000")"##));
    for (plain, tinted) in plain.bgra().as_chunks::<4>().0.iter().zip(tinted.bgra().as_chunks::<4>().0) {
        assert_eq!(*tinted, [0, 0, plain[3], plain[3]]);
    }
}

#[test]
fn a_tinted_picture_replaces_the_bitmap_colour() {
    let result = paint_with_pictures(
        Surface {
            width: 4.,
            height: 2.,
            scale: 1.,
            effects: true,
        },
        DisplayList {
            commands: &[Command::Picture(0)],
            pictures: &[Picture {
                tint: Some(0xff0000ff),
                ..picture()
            }],
            ..DisplayList::default()
        },
        RuntimeFrame {
            display: &Display::default(),
            resources: &(),
        },
        None,
        &Tile,
    )
    .unwrap();
    assert_eq!(
        result.bgra(),
        &[
            0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0, 0, 0, 0, 128, 128, 0, 0,
            128, 128, 0, 0, 128, 128, 0, 0, 255, 255,
        ]
    );
}

#[test]
fn a_picture_that_is_moved_or_turned_itself_stands_in_its_place() {
    let tile = TILE.as_chunks::<4>().0;
    let page = |pose: &str| format!(r#"ZStack {{
        Image("probe").frame(width: 4, height: 2){pose}
        ZStack {{ Rect().frame(width: 1, height: 1) }}.rotation(90)
    }}.frame(width: 8, height: 6)"#);
    let mut moved = [[0; 4]; 8 * 6];
    let mut turned = [[0; 4]; 8 * 6];
    for column in 0..4 {
        for row in 0..2 {
            moved[(row + 1) * 8 + column + 3] = tile[row * 4 + column];
            turned[(column + 1) * 8 + 4 - row] = tile[row * 4 + column];
        }
    }
    for (pose, expected) in [(".offset(x: 1, y: -1)", moved), (".rotation(90)", turned)] {
        let image = sample(&page(pose), 1., 8., 6.).unwrap();
        assert_eq!(image.bgra(), expected.as_flattened(), "{pose}");
    }
}

#[test]
fn a_picture_inside_a_transformed_group_renders_and_projection_is_refused() {
    use loom_render::{list::Layer, turns::Projection};

    let group =
        r#"ZStack { Image("probe").frame(width: 4, height: 2) }.frame(width: 8, height: 6)"#;
    for modifier in [".rotation(90)", ".scale(0.5)"] {
        let page = format!("{group}{modifier}");
        for scale in [1., 2.] {
            let rendered = sample(&page, scale, 8., 6.)
                .unwrap_or_else(|e| panic!("{modifier} at {scale}x failed: {e:?}"));
            let drawn = rendered
                .bgra()
                .chunks_exact(4)
                .filter(|px| px[3] > 0)
                .count();
            assert!(drawn > 0, "{modifier} at {scale}x drew no pixels");
            let base = sample(group, scale, 8., 6.).unwrap();
            assert_ne!(
                rendered.bgra(),
                base.bgra(),
                "{modifier} at {scale}x should transform pixels"
            );
        }
    }

    // Verify projective transforms remain refused.
    let list = DisplayList {
        commands: &[
            Command::Group {
                layer: 0,
                children: 1,
            },
            Command::Picture(0),
        ],
        layers: &[Layer::Project(Projection([1., 0., 0., 0., 1., 0., 0.01, 0., 1.]))],
        pictures: &[picture()],
        ..DisplayList::default()
    };
    let surface = Surface {
        width: 8.,
        height: 6.,
        scale: 1.,
        effects: true,
    };
    assert_eq!(
        paint_with_pictures(
            surface,
            list,
            RuntimeFrame {
                display: &Display::default(),
                resources: &(),
            },
            None,
            &Tile,
        )
        .err(),
        Some(PaintError::Unsupported("transformed picture"))
    );
}

#[test]
fn a_picture_hosted_by_a_layer_is_drawn_with_the_opacity_of_the_layer() {
    use loom_render::{
        TableRange,
        bindings::Prepared,
        runtime::DisplayLayer,
    };
    let frame = Frame { width: 4., height: 2., ..Frame::default() };
    let layer = |instance, opacity| DisplayLayer {
        element: instance,
        instance,
        frame,
        clip: frame,
        opacity,
        ops: 0,
    };
    let mut display = Display::default();
    display.layers.extend([layer(0, 1.), layer(1, 0.5)]);
    let hosted = [(1, picture())];
    let resources = Prepared { hosted_pictures: &hosted, ..Default::default() };
    let list = DisplayList {
        commands: &[Command::Layers(TableRange { start: 0, count: 2 })],
        ..DisplayList::default()
    };
    let surface = Surface { width: 4., height: 2., scale: 1., effects: true };
    let runtime = RuntimeFrame { display: &display, resources: &resources };
    let image = paint_with_pictures(surface, list, runtime, None, &Tile).unwrap();
    // The first pixel of the tile is opaque red; the layer halves it.
    assert_eq!(image.bgra()[..4], [0, 0, 128, 128]);
}

#[test]
fn picture_supports_uneven_and_continuous_corners() {
    struct Solid;
    impl PictureSource for Solid {
        fn pixels(
            &self,
            _: u32,
            draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
        ) -> Result<(), PaintError> {
            draw(Bitmap::new(&[255, 255, 255, 255], 1, 1, 4).unwrap())
        }
    }
    let rect = Frame { x: 0., y: 0., width: 16., height: 16. };
    for (radii, smooth, round_tl, round_tr) in [
        ([6., 6., 6., 6.], true, true, true),
        ([6., 0., 0., 0.], false, true, false),
        ([6., 0., 0., 0.], true, true, false),
    ] {
        let pic = Picture {
            handle: 7,
            time: 0.,
            shape: BoxShape { frame: rect, radii, smooth },
            image: rect,
            tint: Some(0xff0000ff),
            opacity: 1.,
            grows: 0.,
        };
        let list = DisplayList {
            commands: &[Command::Picture(0)],
            pictures: &[pic],
            ..DisplayList::default()
        };
        for scale in [1usize, 2] {
            let image = paint_with_pictures(
                Surface { width: 16., height: 16., scale: scale as f32, effects: true },
                list,
                RuntimeFrame { display: &Display::default(), resources: &() },
                None,
                &Solid,
            )
            .unwrap();
            let px = |x: usize, y: usize| image.bgra().as_chunks::<4>().0[y * 16 * scale + x];
            assert_eq!(px(8 * scale, 8 * scale), [0, 0, 255, 255]);
            if round_tl {
                assert_eq!(px(0, 0)[3], 0, "tl should be clipped ({radii:?}, smooth={smooth}, {scale}x)");
            }
            if round_tr {
                assert_eq!(px(16 * scale - 1, 0)[3], 0);
            } else {
                assert_eq!(px(16 * scale - 1, 0), [0, 0, 255, 255]);
            }
        }
    }
}

