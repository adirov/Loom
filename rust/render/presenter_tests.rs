use super::*;
use gpui::{
    AnyWindowHandle, AppContext, Context, IntoElement, Render, Styled, TestAppContext, canvas, size,
};
use std::rc::Rc;

struct Page {
    fixture: Fixture,
    renderer: Presenter,
    damage: Vec<Damage>,
}

struct ProofWindow(Rc<RefCell<Page>>);

thread_local! {
    static KEPT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Render for ProofWindow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = self.0.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, app| {
                let mut state = page.borrow_mut();
                let Page {
                    fixture,
                    renderer,
                    damage,
                } = &mut *state;
                text::install(window.text_system().clone());
                fixture.prepare_resources().unwrap();
                let surface = Surface {
                    effects: false,
                    ..window_surface(window)
                };
                let revision = Revision {
                    session: 1,
                    display: 1,
                    resources: 1,
                };
                let input = match &fixture.runtime {
                    Some(display) => Input::Runtime(RuntimeFrame {
                        display,
                        resources: fixture,
                    }),
                    None => Input::Commands(fixture.list()),
                };
                let result = renderer
                    .present(window, app, surface, revision, input)
                    .unwrap();
                if result == Damage::None {
                    renderer.paint(window, app);
                }
                damage.push(result);
            },
        )
        .size_full()
    }
}

pub(super) fn capture(source: &str, scale: f32) -> image::RgbaImage {
    capture_fixture(
        Fixture::read_at(source, f64::from(scale)),
        scale,
        [96., 72.],
    )
}

fn capture_fixture(fixture: Fixture, scale: f32, extent: [f32; 2]) -> image::RgbaImage {
    let _guard = media::tests::exclusive();
    let fonts = gpui_platform::current_text_system();
    text::install_platform(fonts.clone());
    let mut cx = TestAppContext::builder()
        .with_text_system(fonts)
        .with_renderer_factory(gpui_platform::current_headless_renderer)
        .build();
    cx.update(crate::desktop::window::load_fonts);
    let page = Rc::new(RefCell::new(Page {
        fixture,
        renderer: Presenter::default(),
        damage: Vec::new(),
    }));
    let state = page.clone();
    let window: AnyWindowHandle = cx
        .open_headless_window(size(px(extent[0]), px(extent[1])), move |_, app| {
            app.new(|_| ProofWindow(state))
        })
        .unwrap()
        .into();
    cx.platform()
        .window(window)
        .unwrap()
        .simulate_scale_factor_change(scale);
    let mut pixels = Vec::new();
    for _ in 0..2 {
        let image = cx
            .update_window(window, |_, win, app| {
                win.refresh();
                win.draw(app).clear(app);
                win.render_to_image().unwrap()
            })
            .unwrap();
        let dimensions = image.size();
        let mut bytes = image.into_bytes();
        for pixel in bytes.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        pixels.push(
            image::RgbaImage::from_raw(
                dimensions.width.0 as u32,
                dimensions.height.0 as u32,
                bytes,
            )
            .unwrap(),
        );
    }
    assert_eq!(page.borrow().damage.last(), Some(&Damage::None));
    KEPT.set(page.borrow().renderer.stage.layers.cached_held_pictures());
    assert_eq!(pixels[0].as_raw(), pixels[1].as_raw());
    pixels.pop().unwrap()
}

fn shot(body: &str) -> image::RgbaImage {
    capture(&format!("quad 0 0 96 72 0 ffffffff 0 00000000\n{body}"), 1.)
}

#[test]
fn covered_children_do_not_show_through_group_opacity() {
    let blue = "quad 28 16 40 40 0 0000ffff 0 00000000";
    let red = "quad 28 16 40 40 0 ff0000ff 0 00000000";
    for (before, after, count) in [
        ("", "", 2),
        ("transform 1 0 0 1 5 3 3\n", "", 2),
        (
            "",
            "\ntext 40 36 14 .SystemUIFont 🙂 000000ff 🙂 000000ff",
            3,
        ),
        (
            "transform 0.93969262 0.34202014 -0.34202014 0.93969262 13 -13 4\n",
            "",
            2,
        ),
    ] {
        let draw = |bottom| {
            let over = if before.starts_with("transform 0.") {
                format!("\n{blue}")
            } else {
                String::new()
            };
            shot(&format!(
                "{before}opacity 0.5 {count}\n{bottom}\n{blue}{after}{over}"
            ))
        };
        assert_eq!(draw(red), draw(blue));
    }
    assert_ne!(
        shot(&format!("opacity 0.5 1\n{red}\nopacity 0.5 1\n{blue}")),
        shot(&format!("opacity 0.5 2\n{red}\n{blue}"))
    );
}

#[test]
fn a_page_that_is_painted_again_keeps_its_pictures() {
    shot("mask 8 8 60 40 1 2\nquad 8 8 60 40 0 ff3300ff 0 0\nquad 8 8 60 40 12 ffffffff 0 0");
    assert_eq!(KEPT.get(), 1);
}

#[test]
fn a_blended_child_fades_with_the_group() {
    let bottom = "quad 28 16 40 40 0 ff8000ff 0 00000000";
    let mixed = format!("{bottom}\nblend 1 0 1\nquad 38 26 20 20 0 808080ff 0 00000000");
    let result = shot(&format!("opacity 0.5 3\n{mixed}"));
    assert_ne!(result, shot(&format!("opacity 0.5 1\n{bottom}")));
    assert_ne!(result, shot(&mixed));
}

#[test]
fn a_shadow_follows_each_corner_including_reflections() {
    for (index, x, y, turn) in [
        (0, 20, 20, ""),
        (1, -160, 20, ""),
        (3, 20, -160, ""),
        (2, -160, -160, ""),
        (1, -160, 20, "transform -1 0 0 1 60 0 2\n"),
        (3, 20, -160, "transform 1 0 0 -1 0 60 2\n"),
    ] {
        let draw = |radii| {
            let mut fixture = Fixture::read(&format!(
                "quad 0 0 60 60 0 888888ff 0 00000000\n{turn}shadow {x} {y} 200 200 0 0 0 6 000000cc\nquad {x} {y} 200 200 0 ffffffff 0 00000000"
            ));
            fixture.shadows[0].shape.radii = radii;
            fixture.quads[1].shape.radii = radii;
            capture_fixture(fixture, 1., [60., 60.])
        };
        let mut corner = [0.; 4];
        corner[index] = 24.;
        let rounded = draw(corner);
        assert_eq!(rounded, draw([24.; 4]));
        assert_ne!(rounded, draw([0.; 4]));
    }
}

#[test]
fn content_shadows_follow_the_drawn_shape_and_empty_views_cast_nothing() {
    let shadow = "shade 0 4 3 000000ff 1";
    let bounds = "shadow 18 16 60 40 0 0 4 3 000000ff";
    for view in [
        "text 19 44 24 .SystemUIFont Gl 000000ff ow 000000ff",
        "quad 38 26 20 20 10 ff0000ff 0 00000000",
        "pathFill 0114 ff9500ff 0 18 56 48 16 78 56",
    ] {
        let plain = shot(view);
        let content = shot(&format!("{shadow}\n{view}"));
        let boxed = shot(&format!("{bounds}\n{view}"));
        assert_ne!(plain, content);
        assert_ne!(plain, boxed);
        assert_ne!(content, boxed);
        assert_eq!(plain, shot(&format!("shade 0 4 3 00000000 1\n{view}")));
    }
    assert_eq!(shot("shade 0 4 3 000000ff 0"), shot(""));
}

#[test]
fn blur_preserves_clip_radius_and_nested_blur() {
    let picture = "picture 18 6 60 60 0 ff5533ff 55ccffff 2244ffff ffffffff";
    let draw = |groups| shot(&format!("{groups}{picture}"));
    let sharp = draw("");
    let blurred = draw("blur 8 1\n");
    assert_ne!(sharp, shot(""));
    assert_ne!(sharp, blurred);
    assert_ne!(blurred, draw("blur 3 1\n"));
    assert_ne!(blurred, draw("opacity 0.3 2\nblur 8 1\n"));
    assert_eq!(sharp, draw("blur 0 1\n"));
    assert_eq!(blurred, draw("blur 8 1\n"));
    assert_ne!(blurred, draw("blur 8 2\nblur 8 1\n"));
    let square = draw("clip 18 6 60 60 2\nblur 8 1\n");
    assert_ne!(square, blurred);
    assert_ne!(square, draw("rounded 18 6 60 60 30 2\nblur 8 1\n"));
}

#[test]
fn shifted_rows_and_nested_cards_keep_the_containers_corners() {
    for scale in [1., 1.5, 2.] {
        for offset in [0., 0.3, 0.5] {
            let origin = 20. + offset;
            let render = |body: &str, count: usize| {
                let source = format!("rounded {origin} {origin} 80 100 20 {count}\n{body}");
                capture_fixture(
                    Fixture::read_at(&source, f64::from(scale)),
                    scale,
                    [120., 140.],
                )
            };
            let whole = render(
                &format!("quad {origin} {origin} 80 100 0 cc222280 0 00000000"),
                1,
            );
            for shift in [0., 8., 17., 20.5, 25.3, 28., 32.] {
                let y = origin - shift;
                let rows = (0..5)
                    .map(|i| {
                        format!(
                            "quad {origin} {} 80 33 0 cc222280 0 00000000",
                            y + f64::from(i) * 33.
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let card = format!(
                    "rounded {origin} {0} 80 220 8 1\nquad {origin} {0} 80 220 0 cc222280 0 00000000",
                    y - 40.
                );
                for (body, n) in [(rows, 5), (card, 2)] {
                    let picture = render(&body, n);
                    assert_eq!(picture.dimensions(), whole.dimensions());
                    let count = picture
                        .pixels()
                        .zip(whole.pixels())
                        .filter(|(a, b)| a != b)
                        .count();
                    assert_eq!(
                        count, 0,
                        "{shift} in a list at {offset}, scale {scale}: {body}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_transparent_tint_hides_a_bitmap() {
    let picture = "picture 5 5 40 40 0 ff5533ff 55ccffcc 2244ffff ffffff80";
    let empty = shot("");
    assert_ne!(shot(picture), empty);
    for blur in ["", "blur 4 1\n"] {
        assert_ne!(shot(&format!("{blur}{picture} ff0000ff")), empty);
        for transparent in ["00000000", "ff000000"] {
            assert_eq!(shot(&format!("{blur}{picture} {transparent}")), empty);
        }
    }
}

fn wedge(degrees: f64, join: u32, miter: u32) -> String {
    let side = 100. * (degrees * 0.5).to_radians().tan();
    format!(
        "pathStroke 011 000000ff 8 0 {join} {miter} , {} 180 100 80 {} 180",
        100. - side,
        100. + side
    )
}

fn height(body: &str) -> i32 {
    let source = format!("quad 0 0 200 200 0 ffffffff 0 00000000\n{body}");
    let shot = capture_fixture(Fixture::read(&source), 1., [200., 200.]);
    let row = shot
        .rows()
        .position(|mut row| row.any(|pixel| pixel[0] < 200))
        .unwrap();
    80 - row as i32
}

fn masked(path: &str) -> String {
    format!("mask 0 0 200 200 1 2\nquad 0 0 200 200 0 000000ff 0 00000000\n{path}")
}

#[test]
fn a_path_keeps_its_point_up_to_the_limit_of_loom_ui() {
    for (angle, reach) in [
        (11., 0..=5),
        (12., 34..=39),
        (19.75, 21..=24),
        (28., 14..=17),
        (60., 6..=8),
    ] {
        let stroke = wedge(angle, 0, 10);
        let points = stroke
            .split_whitespace()
            .skip(8)
            .collect::<Vec<_>>()
            .join(" ");
        let group = format!("opacity 0.5 2\npathFill 011 000000ff 0 {points}\n{stroke}");
        for body in [&stroke, &group, &masked(&stroke)] {
            let actual = height(body);
            assert!(
                reach.contains(&actual),
                "{angle} degrees, {actual} pixels for {body}"
            );
        }
    }
    for join in [1, 2] {
        assert!(height(&wedge(19.75, join, 10)) <= 5);
    }
}

#[test]
fn a_mask_scaled_on_one_axis_stretches_its_cut_point() {
    let mask = masked("pathStroke 011 000000ff 8 0 0 10 , 97 180 100 80 103 180");
    let scale = "transform 4 0 0 1 -300 0";
    assert_eq!(height(&format!("{scale} 3\n{mask}")), height(&mask));
    let blended = height(&format!("{scale} 4\nblend 1 1 3\n{mask}"));
    assert!((60..=68).contains(&blended), "{blended}");
}

#[test]
fn a_drawing_keeps_its_own_miter_limit() {
    assert!(height(&wedge(28., 0, 4)) <= 5);
    assert!(height(&wedge(30., 0, 4)) > 12);
    assert!(height(&wedge(28., 0, 10)) > 13);
    assert!(height(&wedge(60., 0, 1)) <= 5);
}

#[test]
fn a_change_is_painted_like_a_fresh_screen() {
    let _guard = media::tests::exclusive();
    let background = "quad 0 0 96 72 0 ffffffff 0 00000000";
    let back = "quad 28 16 40 40 0 335599a0 0 00000000";
    let front = "quad 28 16 40 40 0 ff9944ff 0 00000000\nquad 30 20 10 5 0 228866ff 0 00000000";
    for rtl in [false, true] {
        let plain = format!("{back}\n{front}");
        let mut screen = Capture::open(96., 72., 1.).unwrap();
        let mut revision = Revision {
            session: 1,
            display: 0,
            resources: 0,
        };
        let frame = |body: &str| Fixture::read(&format!("{background}\n{body}"));
        let mut latest = |body: &str| {
            let fixture = frame(body);
            revision.display += 1;
            let image = screen.render(revision, fixture.list()).unwrap().unwrap();
            assert!(screen.render(revision, fixture.list()).unwrap().is_none());
            assert_eq!(screen.expose().unwrap(), image);
            image
        };
        let original = latest(&plain);
        let mut seen = vec![original.clone()];
        let padding = if rtl { -15 } else { 15 };
        let states = [
            format!("{front}\n{back}"),
            format!("{back}\nopacity 0.5 2\n{front}"),
            back.to_owned(),
            format!("{back}\ntransform 1 0 0 1 10 0 2\n{front}"),
            format!("{back}\ntransform 2 0 0 2 -48 -36 2\n{front}"),
            format!("{back}\ntransform 0 1 -1 0 84 -12 2\n{front}"),
            format!("{back}\ntransform 1 0 0 1 {padding} 0 2\n{front}"),
            format!("{plain}\nquad 38 26 20 20 0 8833ddff 0 00000000"),
            String::new(),
        ];
        for changed in states {
            let mut fresh = Capture::open(96., 72., 1.).unwrap();
            let expected = fresh
                .render(
                    Revision {
                        session: 2,
                        display: 0,
                        resources: 0,
                    },
                    frame(&changed).list(),
                )
                .unwrap()
                .unwrap();
            assert!(!seen.contains(&expected), "{changed}");
            assert_eq!(latest(&changed), expected, "{changed}");
            assert_eq!(latest(&plain), original, "{changed}");
            seen.push(expected);
        }
    }
}

#[path = "radial_tests.rs"]
mod radial_tests;

#[test]
fn every_kind_of_content_is_blurred() {
    let bodies = [
        "text 44 62 24 .SystemUIFont Hid 000000ff den 000000ff",
        "text 56 56 14 .SystemUIFont Hid ff0000ff den ff0000ff 2",
        "quad 50 30 60 40 8 ff0000ff 0 00000000",
        "quad 60 30 40 40 20 ff0000ff 0 00000000",
        "gradient 50 30 60 40 0 ff0000ff 0 00000000 180 0 ff0000ff 1 0000ffff",
        "pathFill 0114 ff0000ff 0 50 25 110 25 80 75",
        "pathStroke 01 ff0000ff 5 0 0 10 , 52 50 108 45",
        "quad 56 40 48 20 10 ff0000ff 0 00000000\ntext 60 56 14 .SystemUIFont Na 00000000 me 00000000",
        "quad 44 38 72 24 0 eeeeffff 0 00000000\nquad 46 40 20 20 10 ff0000ff 0 00000000\ntext 70 56 14 .SystemUIFont Na 000000ff me 000000ff",
    ];
    for body in bodies {
        let picture = |prefix: &str| {
            let source = format!("quad 0 0 160 100 0 ffffffff 0 00000000\n{prefix}{body}");
            capture_fixture(Fixture::read(&source), 1., [160., 100.])
        };
        let blurred = |radius| picture(&format!("blur {radius} {}\n", body.lines().count()));
        let sharp = picture("");
        let soft = blurred(4);
        assert!(sharp != soft, "{body}");
        assert!(soft != blurred(2), "{body}");
        assert!(sharp == blurred(0), "{body}");
    }
}

#[test]
fn a_blur_keeps_opacity_and_isolates_blends() {
    let square = "quad 18 16 60 40 0 ff0000ff 0 00000000";
    let soft = shot(&format!("blur 4 1\n{square}"));
    assert!(soft != shot(&format!("opacity 0.5 2\nblur 4 1\n{square}")));
    let mixed = format!("blend 1 1 1\n{square}");
    let blurred = shot(&format!("blur 4 2\n{mixed}"));
    assert!(soft == blurred);
    assert!(shot(&mixed) != blurred);
    let shadowed = format!("shadow 18 16 60 40 0 0 0 6 00000070\n{square}");
    assert!(shot(&shadowed) != shot(&format!("blur 4 2\n{shadowed}")));
}
