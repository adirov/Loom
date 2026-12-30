#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::display::{
    BackdropFilter, Command, Effect, Fade, GradientShape, GradientSpace, Grid, HostWallpaper, Scene, SceneShader, Shell,
    Stage, Step,
};
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::model::{Frame, SlotId, Trust};
use loom_runtime::page;
use loom_runtime::session::{Event, Input, Session};

const VIEWPORT: Size = Size { width: 200.0, height: 900.0 };

struct Cells;

impl loom_runtime::access::AccessHost for Cells {}

impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size { width: item.text.len() as f64 * 8.0, height: 16.0 },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

struct Page<'a> {
    session: Session<'a>,
    layout: PageLayout,
    scene: Scene,
}

impl<'a> Page<'a> {
    fn open(bytes: &'a [u8]) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let session = Session::open(document, Trust::App).unwrap();
        Self { session, layout: PageLayout::default(), scene: Scene::default() }
    }

    fn at(&mut self, time: f64) -> bool {
        self.layout.show(&mut self.session, &mut Cells, VIEWPORT).unwrap();
        self.layout.scene_at(Stage::at(time), VIEWPORT, Grid::default(), &mut self.scene)
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.session.step(&[Event::Set(SlotId(slot), value)]).unwrap();
    }
}

fn bytes() -> Vec<u8> {
    let text = include_str!("fixtures/surface-looks.txt").trim();
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}

#[test]
fn a_wallpaper_turns_its_picture_and_keeps_its_pattern() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.at(0.0);
    let steps = |page: &Page| -> Vec<Step> { page.scene.commands.iter().map(|c| c.step).collect() };
    let first = steps(&page);
    let Step::Pixels { shell, picture: 0, frame: area } = first[0] else { panic!("{:?}", first[0]) };
    assert_eq!((shell.frame, shell.radii), (frame(50.0, 169.0, 100.0, 50.0), [8.0; 4]));
    assert_eq!(area, frame(43.75, 162.75, 112.5, 62.5));
    let resting = page.scene.pixels[0].clone();
    assert_eq!((resting.width, resting.height, resting.bgra.len()), (18, 10, 720));
    let Step::Pattern { pattern: 0, frame: whole, .. } = first[1] else { panic!("{:?}", first[1]) };
    assert_eq!(whole, shell.frame);
    let pattern = &page.scene.patterns[0];
    assert_eq!((pattern.name.as_deref(), pattern.size), (Some("leaves"), Some([40.0, 80.0])));
    assert_eq!((pattern.blends, pattern.tiled, pattern.from_bottom, pattern.opacity as f32), (true, true, true, 0.4));
    page.set(0, Input::Int(1));
    assert!(page.at(1.0));
    assert!(page.scene.pixels[0] == resting);
    assert!(page.at(1.1));
    let turning = page.scene.pixels[0].clone();
    assert!(turning != resting && page.scene.wake.is_some_and(|wake| wake < 0.02));
    assert!(page.at(1.6));
    assert!(page.scene.pixels[0] != turning);
}

#[test]
fn two_colors_run_across_the_canvas_and_the_host_gives_the_rest() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.at(0.0);
    let Step::Shade { shell, gradient } = page.scene.commands[2].step else { panic!() };
    assert_eq!((shell.frame.width, shell.frame.height), (80.0, 20.0));
    let gradient = page.scene.gradients[gradient as usize];
    let stops = gradient.stops.slice(&page.scene.stops).unwrap();
    assert!(matches!(gradient.shape, GradientShape::Linear { .. }));
    assert_eq!([stops[0].1, stops[1].1], [[0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]]);
    let Step::Fill { color, .. } = page.scene.commands[3].step else { panic!() };
    assert_eq!(color, page.layout.theme.token("background"));
    let colors = vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
    let host = HostWallpaper::Pattern { size: [30.0, 60.0], colors, intensity: -50.0, rotation: 0.0 };
    page.layout.set_wallpaper(host.clone(), 3);
    assert!(page.at(0.0));
    assert_eq!(page.scene.pixels.len(), 2);
    let pattern = &page.scene.patterns[1];
    assert_eq!((&pattern.name, pattern.size, pattern.opacity), (&None, Some([30.0, 60.0]), 0.5));
    page.at(9.0);
    page.layout.set_wallpaper(host, 3);
    page.at(9.0);
    assert!(!page.at(9.0));
}

#[test]
fn a_material_blurs_tints_and_has_a_solid_plate() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.at(0.0);
    let filter = |page: &Page| page.scene.commands.iter().find_map(|c| match c.step {
        Step::Backdrop { filter, .. } => Some(filter),
        _ => None,
    });
    let red = [1.0, 0.0, 0.0, 128.0 / 255.0];
    let window = filter(&page).unwrap();
    assert_eq!((window.blur, window.saturation, window.tone, window.tint), (30.0, 2.2, [0.0; 4], red));
    page.set(1, Input::Text("ultraDark"));
    page.at(1.0);
    let dark = filter(&page).unwrap();
    let ink = 13.0 / 255.0;
    assert_eq!((dark.saturation, dark.tone), (2.4, [ink, ink, ink, 0.7]));
    let plate = [ink + (1.0 - ink) * red[3], ink - ink * red[3], ink - ink * red[3], 1.0];
    assert_eq!(dark.plate(), Some(plate));
    page.set(1, Input::Text("variableBlur"));
    page.at(2.0);
    let fading = filter(&page).unwrap();
    assert_eq!((fading.blur, fading.fade(), fading.plate()), (5.0, Some(Fade { edge: 12.0, rises: true }), None));
    page.set(1, Input::Text("menu"));
    page.scene.set_reduced_transparency(true);
    page.at(3.0);
    assert!(filter(&page).is_none());
}

#[test]
fn a_backdrop_that_cannot_blur_is_a_plate_in_the_color_of_the_theme() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.set(1, Input::Text("fog"));
    page.at(0.0);
    assert_eq!(page.scene.glass[0].1.tint, Some([1.0, 0.0, 0.0, 128.0 / 255.0]));
    page.set(2, Input::Record(&[]));
    page.at(0.0);
    let (shell, filter) = page.scene.commands.iter().find_map(|c| match c.step {
        Step::Backdrop { shell, filter } => Some((shell, filter)),
        _ => None,
    }).unwrap();
    assert!(!filter.blurs());
    let [r, g, b, a] = page.layout.theme.token("card");
    let own = Shell { radii: [5.0; 4], ..shell };
    assert_eq!(filter.covered(shell, false), Some((own, [r, g, b, a * 0.9])));
    assert_eq!(filter.covered(shell, true), Some((own, [r, g, b, a])));
    let half = shell.frame.width.min(shell.frame.height) / 2.0;
    for (corner, radius) in [(3.0, 3.0), (900.0, half), (0.0, 0.0)] {
        let (covered, _) = BackdropFilter { corner, ..filter }.covered(shell, false).unwrap();
        assert_eq!((covered.radii, covered.frame), ([radius; 4], shell.frame));
    }
    let round = Shell { radii: [7.0; 4], ..shell };
    assert_eq!(BackdropFilter { corner: 3.0, ..filter }.covered(round, false).unwrap().0, round);
    page.scene.set_reduced_transparency(true);
    page.at(1.0);
    assert!(page.scene.commands.iter().any(|c| matches!(c.step, Step::Fill { color, .. } if color == [r, g, b, a])));
    let fills = |page: &Page| page.scene.commands.iter().filter(|c| matches!(c.step, Step::Fill { .. })).count();
    let covered = fills(&page);
    page.set(1, Input::Text("variableBlur"));
    page.at(2.0);
    assert_eq!(fills(&page), covered - 1);
}

#[test]
fn a_page_follows_the_host_when_it_reduces_transparency() {
    let bytes = bytes();
    let surface = |now, reduces_transparency| page::Surface { viewport: VIEWPORT, now, reduces_transparency, ..Default::default() };
    let mut live = page::Page::open_owned(&bytes, Trust::App, &[], &[], surface(0.0, false), &mut Cells).unwrap();
    let blurs = |shot: page::Snapshot<'_, '_>| {
        let scene = shot.display.drawing().unwrap();
        assert_eq!(scene.allows_lenses(), !shot.layout.reduces_transparency);
        let shown = scene.commands.iter().filter(|c| matches!(c.step, Step::Backdrop { .. })).count();
        let mut copy = Scene::default();
        assert!(shot.layout.display_scene(shot.display, &mut copy));
        assert_eq!(copy.commands.iter().filter(|c| matches!(c.step, Step::Backdrop { .. })).count(), shown);
        (shown, shot.revision)
    };
    let (clear, first) = blurs(live.snapshot().unwrap());
    let (reduced, second) = blurs(live.step(&[], &[], surface(0.0, true), &mut Cells).unwrap());
    let (again, third) = blurs(live.step(&[], &[], surface(0.0, false), &mut Cells).unwrap());
    assert_eq!((clear, reduced, again), (1, 0, 1));
    assert!(first < second && second < third);
}

#[test]
fn a_shimmer_repeats_from_the_same_clock_and_a_static_one_rests() {
    let moving = |time| SceneShader::shimmer(1.5, false, 100.0, time);
    assert_eq!(moving(1.0), (0.0, 0.0));
    assert_eq!(moving(2.5), (0.0, 0.0));
    let (middle, wait) = moving(1.75);
    assert_eq!(wait, 0.0);
    assert!((middle - 68.4642).abs() <= 0.001);
    for time in [4.75, 0.25] {
        let (distance, wait) = moving(time);
        assert_eq!(wait, 0.0);
        assert!((distance - middle).abs() <= 1e-6);
    }

    let still = |time| SceneShader::shimmer(0.5, true, 100.0, time);
    assert_eq!(still(1.0), (0.0, 0.0));
    assert_eq!(still(1.5), (0.0, 1.5));
    assert_eq!(still(2.75), (0.0, 0.25));
    assert_eq!(still(3.0), (0.0, 0.0));
}

#[test]
fn a_shimmer_sweeps_its_band_and_waits_when_nothing_moves() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.layout.show(&mut page.session, &mut Cells, VIEWPORT).unwrap();
    page.layout.scene(VIEWPORT, Grid::default(), &mut page.scene);
    let shades = |page: &Page| page.scene.commands.iter().filter(|c| matches!(c.step, Step::Shade { .. })).count();
    assert_eq!((shades(&page), page.scene.wake), (1, None));
    let mut peaks = Vec::new();
    for time in [1.1, 1.3, 1.6] {
        page.at(time);
        assert_eq!(shades(&page), 2);
        let last = page.scene.gradients.last().unwrap();
        peaks.push(last.stops.slice(&page.scene.stops).unwrap()[1].0);
    }
    assert!(peaks.is_sorted() && peaks[0] < peaks[2]);
    assert!(page.scene.next_wake().is_some_and(|wake| wake < 0.02));
}

#[test]
fn cards_take_their_colors_from_one_space_of_the_host() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.at(0.0);
    let is_card = |c: &Command| matches!(c.step, Step::Fill { color: [1.0, 0.0, 0.0, 1.0], .. });
    let bare = page.scene.commands.len();
    let first = page.scene.commands.iter().position(is_card).unwrap();
    let ramp = vec![(0.0, [0.0; 4]), (1000.0, [1.0; 4])];
    page.layout.set_gradient_space("card", Some(GradientSpace { offset: 0.0, ramp }));
    assert!(page.at(1.0));
    let own = &page.scene.commands[first..];
    let [Step::Shade { shell, gradient }, Step::Fill { shell: plain, color }] = [own[0].step, own[1].step] else {
        panic!("{own:?}")
    };
    let stops = page.scene.gradients[gradient as usize].stops.slice(&page.scene.stops).unwrap();
    let tone = |y: f64| [y / 1000.0; 4];
    let (top, places) = (shell.frame.y, stops.iter().map(|stop| stop.0).collect::<Vec<_>>());
    assert_eq!(places, [0.0, 0.5, 1.0]);
    assert_eq!([stops[0].1, stops[1].1, stops[2].1], [tone(top), tone(top + 25.0), tone(top + 50.0)]);
    assert_eq!(color, tone(plain.frame.y + 10.0));
    page.layout.move_gradient_space("card", 40.0);
    assert!(page.at(2.0));
    let Step::Fill { color, .. } = page.scene.commands[first + 1].step else { panic!() };
    assert_eq!(color, tone(plain.frame.y + 50.0));
    page.layout.set_gradient_space("card", None);
    assert!(page.at(3.0));
    assert_eq!(page.scene.commands.len(), bare);
}

#[test]
fn shaders_fill_or_cover_their_element_and_count_their_own_time() {
    let bytes = bytes();
    let mut page = Page::open(&bytes);
    page.at(5.0);
    page.at(6.5);
    let steps: Vec<Step> = page.scene.commands.iter().map(|c| c.step).collect();
    let fills = |name: &str| steps.iter().position(|step| {
        matches!(step, Step::Shader { shader, .. } if &*page.scene.shaders[*shader as usize].name == name)
    });
    let card = fills("card").unwrap();
    assert!(matches!(steps[card - 1], Step::Fill { color: [1.0, 0.0, 0.0, 1.0], .. }));
    let own = &page.scene.shaders[0];
    assert_eq!(own.seconds, 1.5);
    assert_eq!(own.arguments[..3], [[0.5, 0.0, 0.0, 0.0], [1.0, 2.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.0]]);
    let wave = &steps[card + 1..card + 3];
    assert!(matches!(wave[0], Step::Group { effect: Effect::Shader { shader: 1, .. }, .. }));
    assert!(matches!(wave[1], Step::Content(_)));
    assert_eq!((page.scene.shaders[1].arguments[0], page.scene.shaders[1].seconds), ([3.0, 0.0, 0.0, 0.0], 0.0));
    assert_eq!(fills("aurora"), Some(card + 3));
    assert_eq!((page.scene.shaders.len(), steps.len()), (3, card + 5));
}

#[test]
fn hosted_card_samples_follow_the_space_and_survive_an_idle_frame() {
    use std::sync::{Arc, Mutex};
    let bytes = bytes();
    let surface = |now| page::Surface { viewport: VIEWPORT, now, ..Default::default() };
    let mut live = page::Page::open_owned(&bytes, Trust::App, &[], &[], surface(0.), &mut Cells).unwrap();
    let points = Arc::new(Mutex::new(Vec::new()));
    let sample = |points: Arc<Mutex<Vec<f64>>>| move |name: &str, ys: &[f64]| {
        assert_eq!(name, "card");
        points.lock().unwrap().extend_from_slice(ys);
        Some(ys.iter().map(|y| [y / 1000.; 4]).collect())
    };
    live.set_gradient_spaces(1, vec![("card", 0., 1)], sample(points.clone()));
    live.step(&[], &[], surface(1.), &mut Cells).unwrap();
    let initial = std::mem::take(&mut *points.lock().unwrap());
    assert_eq!(initial.len(), 4);
    assert_eq!(initial[2] - initial[0], 50.);
    live.step(&[], &[], surface(2.), &mut Cells).unwrap();
    assert!(points.lock().unwrap().is_empty());
    live.set_gradient_spaces(2, vec![("card", 40., 1)], sample(points.clone()));
    live.step(&[], &[], surface(3.), &mut Cells).unwrap();
    assert_eq!(*points.lock().unwrap(), initial.iter().map(|y| y + 40.).collect::<Vec<_>>());
    live.set_gradient_spaces(2, Vec::new(), |_, _| panic!());
    live.step(&[], &[], surface(4.), &mut Cells).unwrap();
}
