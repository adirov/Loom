use super::*;
use crate::desktop::{
    glass::{loom_glass_supported, set_window_effects},
    media::tests::exclusive,
    stage::Stage,
};
use loom_render::{
    drawing::Fade, list::Surface, picture::PictureImage, picture_layer::PictureLayer,
    runtime::Display, scene_drawing::SceneDrawing, software,
};

const BLUR: u32 = 0;
const PLATE: [f64; 4] = [0.2, 0.4, 0.6, 1.];
const SHELL: Shell = Shell { frame: Frame { x: 8., y: 8., width: 40., height: 30. }, radii: [0.; 4], smooth: false };

fn shown(cover: Cover, t: Affine) -> Vec<u32> {
    let filter = BackdropFilter {
        blur: 6.,
        saturation: 1.,
        brightness: 0.,
        tone: [0.; 4],
        darken: [0.; 4],
        tint: [0.; 4],
        cover,
        corner: 0.,
    };
    let mut scene = Scene::default();
    scene.commands.push(drawing::Command { element: 0, instance: 0, step: Step::Backdrop { shell: SHELL, filter } });
    drawn(&scene, t)
}

fn drawn(scene: &Scene, t: Affine) -> Vec<u32> {
    let display = Display::default();
    let input = RuntimeFrame { display: &display, resources: &() };
    host::begin(super::super::rect(0., 0., 64., 64.), 1.);
    let mut batch = Batch::new(DisplayList::default(), true);
    page(&mut batch, input, scene, t, 1.).unwrap();
    let color = |fill: &host::Fill| {
        let host::Fill::Solid(ink) = fill else { panic!("expected one color") };
        u32::from(gpui::Rgba::from(*ink))
    };
    host::end()
        .items()
        .iter()
        .map(|item| match &item.shape {
            host::Shape::Backdrop(_) => BLUR,
            host::Shape::Quad(_, _, fill, ..) | host::Shape::Path(_, fill) => color(fill),
            _ => panic!("expected a blur or a plate"),
        })
        .collect()
}

#[test]
fn a_backdrop_is_a_plate_where_it_cannot_blur() {
    let _guard = exclusive();
    let effects = loom_glass_supported();
    set_window_effects(true);
    let mut local = Stage::default();
    host::swap(&mut local);
    let straight = Affine::IDENTITY;
    let mirrored = Affine { a: -1., tx: 56., ..straight };
    let turned = Affine { a: 0.8, b: 0.6, c: -0.6, d: 0.8, ..straight };
    let [solid, thin] = [packed(PLATE, 1.), packed(PLATE, 0.9)];
    let fade = Cover::Fade(Fade { edge: 8., rises: true });
    let found = [Cover::Material(PLATE), Cover::Plain(PLATE), Cover::Unknown(PLATE), fade]
        .map(|cover| [straight, mirrored, turned].map(|t| shown(cover, t)));
    host::swap(&mut local);
    set_window_effects(effects);
    let blur = vec![BLUR];
    assert_eq!(found[0], [blur.clone(), vec![solid], vec![solid]]);
    assert_eq!(found[1], [blur.clone(), vec![thin], vec![thin]]);
    assert_eq!(found[2], [vec![thin], vec![thin], vec![thin]]);
    assert_eq!(found[3], [blur, vec![], vec![]]);
}

#[test]
fn a_backdrop_has_the_pixels_of_the_window_without_one() {
    let _guard = exclusive();
    let effects = loom_glass_supported();
    set_window_effects(false);
    let plain = BackdropFilter {
        blur: 3.,
        saturation: 1.,
        brightness: 0.,
        tone: [0.; 4],
        darken: [0.; 4],
        tint: [0.; 4],
        cover: Cover::Plain(PLATE),
        corner: 0.,
    };
    let material = Cover::Material(PLATE);
    let shell = Shell { frame: Frame { height: 32., ..SHELL.frame }, ..SHELL };
    let looks = [
        ("plain", plain),
        ("colors", BackdropFilter { saturation: 2.2, brightness: 0.1, tone: [1., 1., 1., 0.3], darken: [0.8, 0.8, 0.8, 1.], ..plain }),
        ("tint", BackdropFilter { saturation: 0.4, tint: [0., 1., 0., 0.5], ..plain }),
        ("wide", BackdropFilter { blur: 30., cover: material, ..plain }),
        ("round plate", BackdropFilter { cover: material, corner: 12., ..plain }),
        ("edge", BackdropFilter { cover: Cover::Fade(Fade { edge: 12., rises: false }), ..plain }),
        ("wide edge", BackdropFilter { blur: 30., cover: Cover::Fade(Fade { edge: f64::INFINITY, rises: true }), ..plain }),
    ];
    let mut wrong = Vec::new();
    let surfaces = [(1., 64.), (1., 40.), (2., 64.), (2., 40.)];
    for ((name, filter), (scale, end)) in looks.into_iter().flat_map(|look| surfaces.map(|surface| (look, surface))) {
        let mut scene = Scene::default();
        let mut put = |step| scene.commands.push(drawing::Command { element: 0, instance: 0, step });
        for (x, color) in [(0., [1., 0., 0., 1.]), (20., [0., 0.25, 1., 1.]), (32., [1., 1., 0., 1.])] {
            let frame = Frame { x, y: 0., width: end - x, height: 64. };
            put(Step::Fill { shell: Shell { frame, ..SHELL }, color });
        }
        put(Step::Backdrop { shell, filter });
        let mut local = Stage::default();
        host::swap(&mut local);
        let display = Display::default();
        let input = RuntimeFrame { display: &display, resources: &() };
        host::begin(super::super::rect(0., 0., 64., 64.), scale as f32);
        let mut batch = Batch::new(DisplayList::default(), true);
        page(&mut batch, input, &scene, Affine::IDENTITY, 1.).unwrap();
        let drawn = host::end();
        host::swap(&mut local);
        let host::Shape::Image(over) = &drawn.items().last().unwrap().shape else { panic!("expected a picture") };
        let mut paint = || {
            let frame = Frame { width: 64., height: 64., ..Default::default() };
            let drawing = SceneDrawing::new(&scene, frame, &(), &display).unwrap();
            let surface = Surface { width: 64., height: 64., scale: scale as f32, effects: true };
            scene.commands.pop();
            software::paint(surface, drawing.list(), &drawing.content).unwrap()
        };
        let [alone, mut window] = [paint(), paint()];
        let device = |b: gpui::Bounds<gpui::Pixels>| {
            let [x, y, width, height] = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(|v| f64::from(f32::from(v)) * scale);
            Frame { x, y, width, height }
        };
        let data = over.data();
        let size = data.size(0);
        let [width, height] = [size.width.0 as usize, size.height.0 as usize];
        let picture = PictureImage::new(data.as_bytes(0).unwrap(), width, height, width * 4).unwrap();
        let mut layer = PictureLayer::covering(device(over.bounds)).unwrap();
        layer.draw_pixels(picture, device(over.image), Affine::IDENTITY, false, None, None).unwrap();
        window.composite(&layer, over.opacity).unwrap();
        let most = alone.bgra().iter().zip(window.bgra()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        if most > 1 {
            let count = alone.bgra().as_chunks::<4>().0.iter().zip(window.bgra().as_chunks::<4>().0).filter(|(a, b)| a != b).count();
            wrong.push((name, scale, end, most, count));
        }
    }
    set_window_effects(effects);
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn glass_is_a_plate_when_transparency_is_reduced() {
    let _guard = exclusive();
    let effects = loom_glass_supported();
    set_window_effects(true);
    let mut local = Stage::default();
    host::swap(&mut local);
    let mut scene = Scene::default();
    scene.commands.push(drawing::Command { element: 0, instance: 0, step: Step::Fill { shell: SHELL, color: PLATE } });
    let style = GlassStyle {
        lens: false,
        baked: false,
        dark: false,
        follows_system: true,
        radius: None,
        tint: None,
        strength: 0.3,
        border: false,
        shadow: false,
        force_blur: true,
        custom_tint: false,
        clip: false,
        clear: false,
        outline_blur: None,
        lens_depth: None,
        elevation: None,
        flatten: None,
        clarity: None,
    };
    scene.glass.push((TableRange { start: 0, count: 1 }, style));
    let found = [false, true].map(|reduced| {
        scene.set_reduced_transparency(reduced);
        drawn(&scene, Affine::IDENTITY)
    });
    host::swap(&mut local);
    set_window_effects(effects);
    assert_eq!(found, [vec![BLUR], vec![packed(PLATE, 1.)]]);
}
