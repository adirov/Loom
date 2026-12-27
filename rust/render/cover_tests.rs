use super::*;
use crate::desktop::{
    glass::{loom_glass_supported, set_window_effects},
    media::tests::exclusive,
    stage::Stage,
};
use loom_render::{drawing::Fade, runtime::Display};

const BLUR: u32 = 0;
const PLATE: [f64; 4] = [0.2, 0.4, 0.6, 1.];

fn shown(cover: Cover, t: Affine) -> Vec<u32> {
    let frame = Frame { x: 8., y: 8., width: 40., height: 30. };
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
    let shell = Shell { frame, radii: [0.; 4], smooth: false };
    let mut scene = Scene::default();
    scene.commands.push(drawing::Command { element: 0, instance: 0, step: Step::Backdrop { shell, filter } });
    let display = Display::default();
    let input = RuntimeFrame { display: &display, resources: &() };
    host::begin(super::super::rect(0., 0., 64., 64.), 1.);
    let mut batch = Batch::new(DisplayList::default(), true);
    page(&mut batch, input, &scene, t, 1.).unwrap();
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
