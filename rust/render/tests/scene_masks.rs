#![forbid(unsafe_code)]

use loom_render::{
    Frame, Kind, TableRange,
    list::{Command, Error, Layer, Surface},
    page_images::ImageAsset,
    runtime::{Bindings, Display, RuntimeFrame, Size},
    scene_drawing::SceneDrawing,
    software::{Bitmap, PaintError, PictureSource, paint, paint_with_pictures},
};
use loom_runtime::display::{
    Cap, Command as Item, Effect, Join, MaskBand, MaskKind, MaskOperand, Pattern, RowLabel, Scene,
    Shell, Speck, Step, TextReveal,
};

struct Resources;
impl Bindings for Resources {}

struct RevealResources<'a> {
    bands: Option<&'a [Frame]>,
}

impl Bindings for RevealResources<'_> {
    fn reveal_bands(&self, _instance: u32) -> Result<Option<&[Frame]>, Error> {
        Ok(self.bands)
    }
}

fn alpha_at(pixels: &[u8], width: usize, x: usize, y: usize) -> u8 {
    pixels[(y * width + x) * 4 + 3]
}

#[test]
fn nested_path_stencils_keep_the_outer_content_split() {
    let frame = Frame {
        x: 12.,
        y: 5.,
        width: 64.,
        height: 32.,
    };
    let mut scene = Scene::default();
    scene.masks.push(MaskOperand::Path {
        trim: None,
        data: "M0 0L24 16L8 6Z".into(),
        outline: vec![],
        stroke: 0.,
        cap: Cap::Butt,
        join: Join::Miter,
        even_odd: true,
    });
    let mask = |kind, end, stencil| Step::Group {
        effect: Effect::Mask {
            kind,
            bounds: frame,
            operand: 0,
            stencil,
        },
        end,
    };
    let fill = Step::Fill {
        shell: Shell {
            frame,
            radii: [0.; 4],
            smooth: false,
        },
        color: [1.; 4],
    };
    scene.commands = [
        mask(MaskKind::Content, 4, 3),
        mask(MaskKind::Path, 3, u32::MAX),
        fill,
        fill,
    ]
    .map(|step| Item {
        element: 0,
        instance: 0,
        step,
    })
    .into();
    let drawing = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    let list = drawing.list();
    assert!(matches!(
        list.layers,
        [
            Layer::Mask { content: 3, .. },
            Layer::Mask { content: 1, .. }
        ]
    ));
    assert!(matches!(
        list.commands,
        [
            Command::Group { children: 4, .. },
            Command::Group { children: 2, .. },
            Command::Quad(_),
            Command::Path(_),
            Command::Quad(_)
        ]
    ));
    assert_eq!(list.paths[0].transform.tx, frame.x);
}
#[test]
fn stroked_path_stencils_only_keep_the_sampled_span() {
    let frame = Frame { x: 8., y: 12., width: 40., height: 40. };
    let mut scene = Scene::default();
    let fill = Step::Fill { shell: Shell { frame, radii: [0.; 4], smooth: false }, color: [1.; 4] };
    scene.commands = [
        Step::Group {
            effect: Effect::Mask { kind: MaskKind::Path, bounds: frame, operand: 0, stencil: u32::MAX },
            end: 2,
        },
        fill,
    ].map(|step| Item { element: 0, instance: 0, step }).into();

    for (trim, points) in [
        ([0.25, 0.75], &[5., 4., 15., 4.][..]),
        ([0.0, 0.0], &[][..]),
    ] {
        scene.masks = vec![MaskOperand::Path {
            trim: Some(trim),
            data: "M0 4 L20 4".into(),
            outline: vec![],
            stroke: 2.,
            cap: Cap::Butt,
            join: Join::Miter,
            even_odd: false,
        }];
        let display = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
        assert_eq!(display.list().coordinates, points);
    }
}

#[test]
fn outlined_path_stencils_union_and_cut_even_odd_rings() {
    let frame = Frame { x: 0., y: 0., width: 32., height: 32. };
    let surface = Surface { width: 32., height: 32., scale: 1., effects: true };
    let fill = Step::Fill { shell: Shell { frame, radii: [0.; 4], smooth: false }, color: [1., 0., 0., 1.] };
    let mut scene = Scene::default();
    scene.commands = [
        Step::Group {
            effect: Effect::Mask { kind: MaskKind::Path, bounds: frame, operand: 0, stencil: u32::MAX },
            end: 2,
        },
        fill,
    ].map(|step| Item { element: 0, instance: 0, step }).into();

    scene.masks = vec![MaskOperand::Path {
        trim: None,
        data: "M4 16 L28 16".into(),
        outline: vec![4., 14.],
        stroke: 0.,
        cap: Cap::Butt,
        join: Join::Miter,
        even_odd: false,
    }];
    let union_drawing = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    assert_eq!(union_drawing.list().paths.len(), 2);
    let union_image = paint(surface, union_drawing.list(), &union_drawing.content).unwrap();
    assert_eq!(alpha_at(union_image.bgra(), 32, 16, 16), 255);
    assert_eq!(alpha_at(union_image.bgra(), 32, 16, 11), 255);
    assert_eq!(alpha_at(union_image.bgra(), 32, 16, 4), 0);

    scene.masks = vec![MaskOperand::Path {
        trim: None,
        data: "M4 16 L28 16".into(),
        outline: vec![6., 10., 14., 10.],
        stroke: 0.,
        cap: Cap::Butt,
        join: Join::Miter,
        even_odd: true,
    }];
    let ring_drawing = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    assert_eq!(ring_drawing.list().paths.len(), 2);
    let ring_image = paint(surface, ring_drawing.list(), &ring_drawing.content).unwrap();
    assert_eq!(alpha_at(ring_image.bgra(), 32, 16, 16), 0);
    assert_eq!(alpha_at(ring_image.bgra(), 32, 16, 11), 255);
    assert_eq!(alpha_at(ring_image.bgra(), 32, 16, 21), 255);
    assert_eq!(alpha_at(ring_image.bgra(), 32, 16, 4), 0);

    scene.masks = vec![MaskOperand::Path {
        trim: None,
        data: "M4 16 L28 16".into(),
        outline: vec![8., 8.],
        stroke: 0.,
        cap: Cap::Butt,
        join: Join::Miter,
        even_odd: true,
    }];
    let empty_drawing = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    assert!(empty_drawing.list().paths.is_empty());
    let empty_image = paint(surface, empty_drawing.list(), &empty_drawing.content).unwrap();
    assert!(empty_image.bgra().iter().all(|&b| b == 0));
}

#[test]
fn text_reveal_groups_clip_or_mask_to_revealed_bands() {
    let viewport = Frame { x: 0., y: 0., width: 32., height: 24. };
    let frame = Frame { x: 4., y: 2., width: 24., height: 20. };
    let surface = Surface { width: 32., height: 24., scale: 1., effects: true };
    let mut scene = Scene::default();
    scene.commands = [
        Step::Group {
            effect: Effect::TextReveal {
                frame,
                reveal: TextReveal { from: 0., to: 10., progress: 0.5 },
            },
            end: 2,
        },
        Step::Fill {
            shell: Shell { frame, radii: [0.; 4], smooth: false },
            color: [0., 1., 0., 1.],
        },
    ].map(|step| Item { element: 0, instance: 7, step }).into();

    let passthrough = SceneDrawing::new(&scene, viewport, &RevealResources { bands: None }, &Display::default()).unwrap();
    let passthrough_img = paint(surface, passthrough.list(), &passthrough.content).unwrap();
    assert_eq!(alpha_at(passthrough_img.bgra(), 32, 10, 6), 255);
    assert_eq!(alpha_at(passthrough_img.bgra(), 32, 10, 16), 255);

    let hidden = SceneDrawing::new(&scene, viewport, &RevealResources { bands: Some(&[]) }, &Display::default()).unwrap();
    let hidden_img = paint(surface, hidden.list(), &hidden.content).unwrap();
    assert!(hidden_img.bgra().iter().all(|&b| b == 0));

    let single_band = [Frame { x: 2., y: 2., width: 10., height: 6. }];
    let single = SceneDrawing::new(&scene, viewport, &RevealResources { bands: Some(&single_band) }, &Display::default()).unwrap();
    assert!(matches!(single.list().layers, [Layer::Clip(_)]));
    let single_img = paint(surface, single.list(), &single.content).unwrap();
    assert_eq!(alpha_at(single_img.bgra(), 32, 10, 6), 255);
    assert_eq!(alpha_at(single_img.bgra(), 32, 10, 16), 0);

    let two_bands = [
        Frame { x: 0., y: 0., width: 20., height: 6. },
        Frame { x: 0., y: 12., width: 10., height: 6. },
        Frame { x: 0., y: 18., width: 0., height: 2. },
    ];
    let multi = SceneDrawing::new(&scene, viewport, &RevealResources { bands: Some(&two_bands) }, &Display::default()).unwrap();
    assert!(matches!(multi.list().layers, [Layer::Mask { content: 1, .. }]));
    let multi_img = paint(surface, multi.list(), &multi.content).unwrap();
    assert_eq!(alpha_at(multi_img.bgra(), 32, 18, 4), 255);
    assert_eq!(alpha_at(multi_img.bgra(), 32, 10, 10), 0);
    assert_eq!(alpha_at(multi_img.bgra(), 32, 10, 16), 255);
    assert_eq!(alpha_at(multi_img.bgra(), 32, 18, 16), 0);
}

struct ArtResources {
    particle: Option<ImageAsset>,
    pattern: Option<ImageAsset>,
}

impl Bindings for ArtResources {
    fn particle_art(&self, art: u32) -> Option<&ImageAsset> {
        (art == 0).then_some(self.particle.as_ref()).flatten()
    }

    fn pattern_image(&self, pattern: u32) -> Option<&ImageAsset> {
        (pattern == 0).then_some(self.pattern.as_ref()).flatten()
    }
}

impl PictureSource for ArtResources {
    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        let pixel = match handle {
            1 => [255, 255, 255, 255],
            2 => [200, 100, 50, 255],
            _ => return Ok(()),
        };
        draw(Bitmap::new([pixel; 8 * 8].as_flattened(), 8, 8, 32).unwrap())
    }
}

fn pixel_at(pixels: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * width + x) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

#[test]
fn dust_steps_draw_specks_with_combined_opacity_inside_groups() {
    let frame = Frame { x: 0., y: 0., width: 24., height: 16. };
    let surface = Surface { width: 24., height: 16., scale: 1., effects: true };
    let mut scene = Scene::default();
    scene.specks = vec![
        Speck { x: 4., y: 4., side: 4., alpha: 1.0 },
        Speck { x: 14., y: 8., side: 4., alpha: 0.5 },
    ];
    scene.commands = [
        Step::Group { effect: Effect::Opacity(1.0), end: 2 },
        Step::Dust {
            specks: TableRange { start: 0, count: 2 },
            frame,
            opacity: 0.5,
        },
    ]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();
    let drawing = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    let image = paint(surface, drawing.list(), &drawing.content).unwrap();
    assert!((120..=136).contains(&alpha_at(image.bgra(), 24, 5, 5)));
    assert!((58..=70).contains(&alpha_at(image.bgra(), 24, 15, 9)));
    assert_eq!(alpha_at(image.bgra(), 24, 10, 5), 0);

    scene.commands[1].step = Step::Dust {
        specks: TableRange { start: 0, count: 2 },
        frame,
        opacity: 0.0,
    };
    let hidden = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    let hidden_img = paint(surface, hidden.list(), &hidden.content).unwrap();
    assert!(hidden_img.bgra().iter().all(|&b| b == 0));
}

#[test]
fn spark_steps_draw_circles_and_tinted_particle_art() {
    let frame = Frame { x: 0., y: 0., width: 32., height: 16. };
    let surface = Surface { width: 32., height: 16., scale: 1., effects: true };
    let assets = ArtResources {
        particle: Some(ImageAsset {
            handle: 1,
            size: Size { width: 8., height: 8. },
            tint: None,
            time: 0.,
            grows: 1.,
            viewport: None,
        }),
        pattern: None,
    };
    let mut scene = Scene::default();
    scene.commands = [
        Step::Spark {
            art: None,
            spot: [8., 8.],
            scale: 1.,
            side: 8.,
            tint: None,
            color: [1., 0., 0., 1.],
        },
        Step::Spark {
            art: Some(0),
            spot: [22., 8.],
            scale: 1.,
            side: 8.,
            tint: Some([0., 0., 1., 1.]),
            color: [1., 1., 1., 1.],
        },
        Step::Control { kind: Kind::Particles, frame },
    ]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();
    let drawing = SceneDrawing::new(&scene, frame, &assets, &Display::default()).unwrap();
    let image = paint_with_pictures(
        surface,
        drawing.list(),
        RuntimeFrame { display: &drawing.content, resources: &assets },
        None,
        &assets,
    )
    .unwrap();
    assert_eq!(pixel_at(image.bgra(), 32, 8, 8), [0, 0, 255, 255]);
    assert_eq!(alpha_at(image.bgra(), 32, 4, 4), 0);
    assert_eq!(pixel_at(image.bgra(), 32, 22, 8), [255, 0, 0, 255]);
    assert_eq!(alpha_at(image.bgra(), 32, 15, 8), 0);
}

#[test]
fn pattern_steps_clip_plain_and_soft_light_tiles() {
    let viewport = Frame { x: 0., y: 0., width: 24., height: 24. };
    let clip_frame = Frame { x: 4., y: 4., width: 12., height: 12. };
    let surface = Surface { width: 24., height: 24., scale: 1., effects: true };
    let assets = ArtResources {
        particle: None,
        pattern: Some(ImageAsset {
            handle: 2,
            size: Size { width: 8., height: 8. },
            tint: None,
            time: 0.,
            grows: 1.,
            viewport: None,
        }),
    };
    let mut scene = Scene::default();
    scene.patterns.push(Pattern {
        name: None,
        size: Some([8., 8.]),
        tiled: true,
        blends: false,
        opacity: 1.,
        from_bottom: false,
    });
    scene.commands = [Step::Pattern {
        shell: Shell { frame: clip_frame, radii: [0.; 4], smooth: false },
        pattern: 0,
        frame: viewport,
    }]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();

    let plain = SceneDrawing::new(&scene, viewport, &assets, &Display::default()).unwrap();
    let plain_img = paint_with_pictures(
        surface,
        plain.list(),
        RuntimeFrame { display: &plain.content, resources: &assets },
        None,
        &assets,
    )
    .unwrap();
    assert_eq!(pixel_at(plain_img.bgra(), 24, 8, 8), [200, 100, 50, 255]);
    assert_eq!(alpha_at(plain_img.bgra(), 24, 1, 1), 0);
    assert_eq!(alpha_at(plain_img.bgra(), 24, 20, 20), 0);

    scene.patterns[0].blends = true;
    scene.patterns[0].opacity = 0.5;
    scene.commands = [
        Step::Fill {
            shell: Shell { frame: viewport, radii: [0.; 4], smooth: false },
            color: [0.5, 0.5, 0.5, 1.],
        },
        Step::Pattern {
            shell: Shell { frame: clip_frame, radii: [0.; 4], smooth: false },
            pattern: 0,
            frame: viewport,
        },
    ]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();
    let blended = SceneDrawing::new(&scene, viewport, &assets, &Display::default()).unwrap();
    let blended_img = paint_with_pictures(
        surface,
        blended.list(),
        RuntimeFrame { display: &blended.content, resources: &assets },
        None,
        &assets,
    )
    .unwrap();
    let inside = pixel_at(blended_img.bgra(), 24, 8, 8);
    let outside = pixel_at(blended_img.bgra(), 24, 20, 20);
    assert_eq!(outside, [128, 128, 128, 255]);
    assert!(inside[0] > outside[0] && inside[2] < outside[2]);

    let missing = SceneDrawing::new(&scene, viewport, &Resources, &Display::default()).unwrap();
    let missing_img = paint(surface, missing.list(), &missing.content).unwrap();
    assert_eq!(pixel_at(missing_img.bgra(), 24, 8, 8), [128, 128, 128, 255]);
}

struct MaskImageResources {
    mask: Option<ImageAsset>,
}

impl Bindings for MaskImageResources {
    fn mask_image(&self, operand: u32) -> Option<&ImageAsset> {
        (operand == 0).then_some(self.mask.as_ref()).flatten()
    }
}

impl PictureSource for MaskImageResources {
    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        if handle != 3 {
            return Ok(());
        }
        let mut pixels = [[0u8; 4]; 8 * 8];
        for y in 0..8 {
            for x in 0..4 {
                pixels[y * 8 + x] = [255, 255, 255, 255];
            }
        }
        draw(Bitmap::new(pixels.as_flattened(), 8, 8, 32).unwrap())
    }
}

#[test]
fn image_masks_stencil_from_asset_or_fall_back_to_shape() {
    let frame = Frame { x: 0., y: 0., width: 16., height: 16. };
    let surface = Surface { width: 16., height: 16., scale: 1., effects: true };
    let mut scene = Scene::default();
    scene.masks.push(MaskOperand::Image {
        name: "mask".into(),
        slice: Some("stretch".into()),
        asset_scale: None,
        fallback: Some(MaskKind::Circle),
    });
    scene.commands = [
        Step::Group {
            effect: Effect::Mask { kind: MaskKind::Image, bounds: frame, operand: 0, stencil: u32::MAX },
            end: 2,
        },
        Step::Fill {
            shell: Shell { frame, radii: [0.; 4], smooth: false },
            color: [1., 0., 0., 1.],
        },
    ]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();

    let with_image = MaskImageResources {
        mask: Some(ImageAsset {
            handle: 3,
            size: Size { width: 8., height: 8. },
            tint: None,
            time: 0.,
            grows: 1.,
            viewport: None,
        }),
    };
    let masked = SceneDrawing::new(&scene, frame, &with_image, &Display::default()).unwrap();
    let masked_img = paint_with_pictures(
        surface,
        masked.list(),
        RuntimeFrame { display: &masked.content, resources: &with_image },
        None,
        &with_image,
    )
    .unwrap();
    assert_eq!(alpha_at(masked_img.bgra(), 16, 3, 8), 255);
    assert_eq!(alpha_at(masked_img.bgra(), 16, 12, 8), 0);

    let fallback = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    assert!(matches!(fallback.list().layers, [Layer::RoundedClip(_)]));
    let fallback_img = paint(surface, fallback.list(), &fallback.content).unwrap();
    assert_eq!(alpha_at(fallback_img.bgra(), 16, 8, 8), 255);
    assert_eq!(alpha_at(fallback_img.bgra(), 16, 0, 0), 0);

    scene.masks[0] = MaskOperand::Image {
        name: "mask".into(),
        slice: None,
        asset_scale: None,
        fallback: None,
    };
    let open = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    let open_img = paint(surface, open.list(), &open.content).unwrap();
    assert_eq!(alpha_at(open_img.bgra(), 16, 0, 0), 255);
}

#[test]
fn sweep_and_shimmer_masks_apply_horizontal_alpha_band() {
    let frame = Frame { x: 0., y: 0., width: 40., height: 10. };
    let surface = Surface { width: 40., height: 10., scale: 1., effects: true };
    let mut scene = Scene::default();
    scene.masks.push(MaskOperand::Sweep {
        thinking: false,
        band: Some(20.),
        alpha: 0.2,
        period: 1.0,
    });
    scene.mask_bands.push((
        0,
        MaskBand {
            center: 20.,
            reach: 10.,
            middle: 0.2,
            rest: 1.0,
        },
    ));
    scene.commands = [
        Step::Group {
            effect: Effect::Mask { kind: MaskKind::Sweep, bounds: frame, operand: 0, stencil: u32::MAX },
            end: 2,
        },
        Step::Fill {
            shell: Shell { frame, radii: [0.; 4], smooth: false },
            color: [1., 1., 1., 1.],
        },
    ]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();

    let swept = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    let swept_img = paint(surface, swept.list(), &swept.content).unwrap();
    assert_eq!(alpha_at(swept_img.bgra(), 40, 2, 5), 255);
    assert_eq!(alpha_at(swept_img.bgra(), 40, 38, 5), 255);
    assert!((45..=65).contains(&alpha_at(swept_img.bgra(), 40, 20, 5)));

    scene.masks[0] = MaskOperand::Shimmer;
    scene.mask_bands[0] = (
        0,
        MaskBand {
            center: 20.,
            reach: 10.,
            middle: 1.0,
            rest: 0.25,
        },
    );
    scene.commands[0].step = Step::Group {
        effect: Effect::Mask { kind: MaskKind::Shimmer, bounds: frame, operand: 0, stencil: u32::MAX },
        end: 2,
    };
    let shimmer = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
    let shimmer_img = paint(surface, shimmer.list(), &shimmer.content).unwrap();
    assert!(alpha_at(shimmer_img.bgra(), 40, 20, 5) > 240);
    assert!((55..=75).contains(&alpha_at(shimmer_img.bgra(), 40, 2, 5)));
    assert!((55..=75).contains(&alpha_at(shimmer_img.bgra(), 40, 38, 5)));
}

#[test]
fn a_moving_mask_fades_every_shape_of_a_strip_on_its_own() {
    const MASK: u16 = 79;
    let view = Frame { width: 60., height: 10., ..Default::default() };
    let frame = Frame { x: 10., y: 0., width: 40., height: 10. };
    let wide = Frame { x: 5., y: 0., width: 50., height: 10. };
    let surface = Surface { width: 60., height: 10., scale: 1., effects: true };
    let fill = |frame, color| Step::Fill { shell: Shell { frame, radii: [0.; 4], smooth: false }, color };
    let mut scene = Scene::default();
    scene.masks.push(MaskOperand::Sweep { thinking: false, band: Some(20.), alpha: 0.2, period: 1. });
    scene.mask_bands.push((0, MaskBand { center: 20., reach: 10., middle: 0.2, rest: 1. }));
    let steps = |kind| {
        let mask = Effect::Mask { kind, bounds: frame, operand: 0, stencil: u32::MAX };
        [Step::Group { effect: mask, end: 3 }, fill(wide, [1., 0., 0., 1.]), fill(frame, [0., 0., 1., 1.])]
            .map(|step| Item { element: 7, instance: 0, step })
    };
    scene.commands = steps(MaskKind::Sweep).into();
    let drawing = |scene: &Scene| SceneDrawing::new(scene, view, &Resources, &Display::default());
    scene.missing = vec![(7, MASK)];
    let sweep = drawing(&scene).unwrap();
    let image = paint(surface, sweep.list(), &sweep.content).unwrap();
    let pixel = |x: usize| image.bgra().as_chunks::<4>().0[5 * 60 + x];
    assert_eq!(pixel(7), [0, 0, 255, 255]);
    assert_eq!(pixel(12), [255, 0, 0, 255]);
    let [blue, _, red, alpha] = pixel(30);
    assert!(blue.abs_diff(61) <= 1 && red.abs_diff(46) <= 1 && alpha.abs_diff(107) <= 1, "{:?}", pixel(30));

    scene.commands = steps(MaskKind::Shimmer).into();
    let shimmer = drawing(&scene).unwrap();
    let image = paint(surface, shimmer.list(), &shimmer.content).unwrap();
    assert_eq!(alpha_at(image.bgra(), 60, 7, 5), 0);
    assert_eq!(alpha_at(image.bgra(), 60, 12, 5), 255);

    for lost in [(7, MASK + 1), (8, MASK)] {
        scene.missing = vec![lost];
        assert!(matches!(drawing(&scene), Err(Error::Effect)));
    }
}

#[test]
fn strips_cover_the_view_on_whole_pixels() {
    use loom_render::{geometry::Edges, mask_strips::cut};
    let band = |width| MaskOperand::Shimmer.at(width, 0.8).unwrap();
    let area = Edges { left: 10.3, top: 5., right: 110.3, bottom: 25. };
    let strips = cut(band(100.), area, 2., [1., 10.3]);
    let right = |(frame, _): &(Frame, f64)| frame.x + frame.width;
    assert_eq!(strips.len(), 26);
    assert_eq!(strips[0].0.x, 10.3);
    assert!((right(&strips[0]) - 30.5).abs() < 1e-9 && (strips[25].0.x - 90.5).abs() < 1e-9);
    assert!((right(&strips[25]) - 110.3).abs() < 1e-9);
    for pair in strips.windows(2) {
        assert!((right(&pair[0]) - pair[1].0.x).abs() < 1e-9);
        assert_eq!(pair[1].0.x * 2., (pair[1].0.x * 2.).round());
    }
    assert!((strips[0].1 - 0.35).abs() < 1e-6);
    assert!(strips.iter().any(|&(_, alpha)| alpha > 0.95));
    assert!(cut(band(100.), Edges { right: 10.3, ..area }, 1., [1., 0.]).is_empty());
    assert!(cut(band(6.), Edges { left: 0., top: 0., right: 6., bottom: 6. }, 1., [1., 0.]).len() <= 6);
}

struct RowIconResources {
    icon: Option<ImageAsset>,
}

impl Bindings for RowIconResources {
    fn row_icon(&self, label: u32) -> Option<&ImageAsset> {
        (label == 0).then_some(self.icon.as_ref()).flatten()
    }
}

impl PictureSource for RowIconResources {
    fn pixels(
        &self,
        handle: u32,
        draw: &mut dyn FnMut(Bitmap<'_>) -> Result<(), PaintError>,
    ) -> Result<(), PaintError> {
        if handle != 4 {
            return Ok(());
        }
        draw(Bitmap::new([[40, 220, 80, 255]; 8 * 8].as_flattened(), 8, 8, 32).unwrap())
    }
}

#[test]
fn row_label_icon_steps_fit_and_reject_text_labels() {
    let viewport = Frame { x: 0., y: 0., width: 24., height: 16. };
    let label_frame = Frame { x: 4., y: 4., width: 16., height: 8. };
    let surface = Surface { width: 24., height: 16., scale: 1., effects: true };
    let mut scene = Scene::default();
    scene.row_labels.push(RowLabel {
        text: "icon".into(),
        size: None,
        color: [1.; 4],
        opacity: 0.5,
        flipped: false,
    });
    scene.commands = [Step::RowLabel {
        label: 0,
        frame: label_frame,
    }]
    .map(|step| Item { element: 0, instance: 0, step })
    .into();

    let with_icon = RowIconResources {
        icon: Some(ImageAsset {
            handle: 4,
            size: Size { width: 8., height: 8. },
            tint: None,
            time: 0.,
            grows: 1.,
            viewport: None,
        }),
    };
    let drawn = SceneDrawing::new(&scene, viewport, &with_icon, &Display::default()).unwrap();
    let img = paint_with_pictures(
        surface,
        drawn.list(),
        RuntimeFrame { display: &drawn.content, resources: &with_icon },
        None,
        &with_icon,
    )
    .unwrap();
    assert!((120..=136).contains(&alpha_at(img.bgra(), 24, 12, 8)));
    assert_eq!(alpha_at(img.bgra(), 24, 5, 8), 0);

    let missing = SceneDrawing::new(&scene, viewport, &Resources, &Display::default()).unwrap();
    let missing_img = paint(surface, missing.list(), &missing.content).unwrap();
    assert!(missing_img.bgra().iter().all(|&b| b == 0));

    scene.row_labels[0].size = Some(13.);
    assert_eq!(
        SceneDrawing::new(&scene, viewport, &with_icon, &Display::default()).err(),
        Some(Error::Effect)
    );
}

#[test]
fn a_spark_whose_picture_never_came_is_a_dot_of_its_own_side() {
    let frame = Frame { width: 24., height: 24., ..Frame::default() };
    let shown = |art| {
        let spark = Step::Spark {
            art,
            spot: [12., 10.],
            scale: 0.5,
            side: 16.,
            tint: None,
            color: [1., 0., 0., 0.5],
        };
        let mut scene = Scene::default();
        scene.commands = [spark].map(|step| Item { element: 0, instance: 0, step }).into();
        let drawing = SceneDrawing::new(&scene, frame, &Resources, &Display::default()).unwrap();
        let screen = Surface { width: 24., height: 24., scale: 1., effects: true };
        paint(screen, drawing.list(), &drawing.content).unwrap().bgra().to_vec()
    };
    let dot = shown(Some(0));
    assert_eq!(dot, shown(None));
    assert_eq!(dot[(10 * 24 + 12) * 4..][..4], [0, 0, 128, 128]);
    assert_eq!([(12, 5), (12, 14), (7, 10), (16, 10)].map(|(x, y)| alpha_at(&dot, 24, x, y)), [0; 4]);
}

#[test]
fn chart_in_a_mask_keeps_its_own_clip_and_the_outer_stencil_split() {
    use loom_render::{Kind, list::{BoxShape, DisplayList, Error, Quad}};

    struct Chart<'a>(DisplayList<'a>);
    impl Bindings for Chart<'_> {
        fn step_fills(&self, instance: u32) -> Option<DisplayList<'_>> {
            (instance == 9).then_some(self.0)
        }
    }
    let frame = Frame { width: 20., height: 20., ..Frame::default() };
    let fill = Step::Fill { shell: Shell { frame, radii: [0.; 4], smooth: false }, color: [1.; 4] };
    let mut scene = Scene::default();
    scene.commands = [
        Step::Group { effect: Effect::Mask { kind: MaskKind::Content, bounds: frame, operand: 0, stencil: 3 }, end: 4 },
        fill, Step::Control { kind: Kind::Chart, frame }, fill,
    ].map(|step| Item { element: 0, instance: 9, step }).into();
    let commands = [Command::Group { layer: 0, children: 2 }, Command::Quad(0), Command::Quad(1)];
    let quads = [3, 5].map(|color| Quad { shape: BoxShape { frame, ..Default::default() }, color, ..Default::default() });
    let list = DisplayList { commands: &commands, quads: &quads, layers: &[Layer::Clip(frame)], ..Default::default() };
    let drawn = SceneDrawing::new(&scene, frame, &Chart(list), &Display::default()).unwrap();
    let result = drawn.list();
    assert!(matches!(result.layers, [Layer::Mask { content: 4, .. }, Layer::Clip(_)]));
    assert!(matches!(result.commands, [Command::Group { layer: 0, children: 5 }, Command::Quad(0),
        Command::Group { layer: 1, children: 2 }, Command::Quad(1), Command::Quad(2), Command::Quad(3)]));
    assert_eq!([result.quads[1].color, result.quads[2].color], [3, 5]);
    assert!(matches!(SceneDrawing::new(&scene, frame, &(), &Display::default()), Err(Error::Resource)));
    let invalid = Chart(DisplayList { commands: &[Command::Text(0)], ..Default::default() });
    assert!(matches!(SceneDrawing::new(&scene, frame, &invalid, &Display::default()), Err(Error::Index)));
}

#[test]
fn chart_prepared_tables_and_expansion_are_bounded() {
    use loom_render::{
        Kind, TableRange, geometry::Affine,
        list::{BoxShape, ColorStop, DisplayList, Error, MAX_COMMANDS, Path, PathStyle, Quad},
    };

    struct Charts<'a>([DisplayList<'a>; 2]);
    impl Bindings for Charts<'_> {
        fn step_fills(&self, instance: u32) -> Option<DisplayList<'_>> {
            self.0.get(instance as usize).copied()
        }
    }

    let frame = Frame { width: 20., height: 20., ..Frame::default() };
    let mut scene = Scene::default();
    scene.commands = [0, 1].map(|instance| Item {
        element: 0, instance, step: Step::Control { kind: Kind::Chart, frame },
    }).into();
    let command = [Command::Quad(0)];
    let quad = [Quad::default()];
    let regular = DisplayList { commands: &command, quads: &quad, ..Default::default() };
    let build = |first, second| SceneDrawing::new(
        &scene, frame, &Charts([first, second]), &Display::default(),
    );
    let invalid = DisplayList { quads: &[], ..regular };
    assert!(matches!(build(invalid, regular), Err(Error::Index)));

    let effect = DisplayList {
        commands: &[Command::Group { layer: 0, children: 1 }, Command::Quad(0)],
        layers: &[Layer::FillBlur {
            shape: BoxShape { frame, ..Default::default() },
            passes: TableRange { start: 0, count: 1 },
        }],
        shader_floats: &[1.],
        ..regular
    };
    effect.validate().unwrap();
    assert!(matches!(build(effect, regular), Err(Error::Effect)));

    let path = Path {
        verbs: TableRange { start: 0, count: 2 },
        coordinates: TableRange { start: 0, count: 4 },
        transform: Affine::IDENTITY,
        style: PathStyle::Stroke {
            width: 2., miter: 4., cap: 0, join: 0,
            dash: TableRange { start: 0, count: 2 },
        },
        color: 0xff0000ff,
        gradient: None,
    };
    let dashed = DisplayList {
        commands: &[Command::Path(0)], paths: &[path], verbs: &[0, 1],
        coordinates: &[1., 2., 12., 2.], dashes: &[2., 3.],
        ..Default::default()
    };
    let dashed_again = DisplayList { dashes: &[5., 7.], ..dashed };
    let drawing = build(dashed, dashed_again).unwrap();
    let result = drawing.list();
    assert!(matches!(result.commands, [Command::Path(0), Command::Path(1)]));
    assert_eq!(result.dashes, &[2., 3., 5., 7.]);
    for (path, start) in result.paths.iter().zip([0, 2]) {
        let PathStyle::Stroke { dash, .. } = path.style else { panic!("expected stroke") };
        assert_eq!((dash.start, dash.count), (start, 2));
    }

    let commands = vec![Command::Quad(0); MAX_COMMANDS / 2 + 1];
    let many_commands = DisplayList { commands: &commands, ..regular };
    assert!(matches!(build(many_commands, many_commands), Err(Error::Limit)));

    let quads = vec![Quad::default(); MAX_COMMANDS / 2 + 1];
    let verbs = vec![0; (1 << 19) + 1];
    let coordinates = vec![0.; (3 << 20) + 1];
    let dashes = vec![1.; (1 << 19) + 1];
    let stops = vec![ColorStop { at: 0., color: 0 }; (1 << 19) + 1];
    for list in [
        DisplayList { quads: &quads, ..regular },
        DisplayList { verbs: &verbs, ..regular },
        DisplayList { coordinates: &coordinates, ..regular },
        DisplayList { dashes: &dashes, ..regular },
        DisplayList { stops: &stops, ..regular },
    ] {
        list.validate().unwrap();
        assert!(matches!(build(list, list), Err(Error::Limit)));
    }
}

#[test]
fn chart_zoom_does_not_replace_the_transition_with_its_last_frame() {
    use loom_render::{bindings::Prepared, step_fills::StepFills};

    let frame = Frame { width: 20., height: 20., ..Frame::default() };
    let mut scene = Scene::default();
    scene.commands.push(Item { element: 0, instance: 9, step: Step::Control { kind: Kind::Chart, frame } });
    let build = |steps: &[(u32, StepFills)]| SceneDrawing::new(
        &scene, frame, &Prepared { steps, ..Default::default() }, &Display::default(),
    );
    let mut steps = [(9, StepFills::default())];
    assert!(build(&steps).is_ok());
    steps[0].1.transition(StepFills::default(), 0.5);
    assert!(matches!(build(&steps), Err(Error::Effect)));
}
