use super::{Node, Presenter, open, present};
use crate::page::{Output, motion_tests, step};
use std::sync::Mutex;

extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &super::Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
    true
}

fn shown<T>(source: &str, read: impl FnOnce(&[(u64, Node)]) -> T) -> T {
    let page = motion_tests::hosted(motion_tests::test_page(source));
    let packet = motion_tests::packet(Some(true), None);
    assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let answer = read(&state.lock().unwrap().previous.nodes);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
    answer
}

fn turned(pose: &str, leading: f64) -> ([f64; 4], [f64; 6]) {
    let source = format!(
        r##"state shown = false
ZStack(alignment: .topLeading) {{ Rect().fill("#ff0000").frame(width: 36, height: 20){pose}.margin(leading: {leading}, top: 10.2) }}.frame(width: 300, height: 100)"##
    );
    shown(&source, |nodes| {
        let (id, ink) = nodes.iter().find(|(_, node)| node.style.color == [1., 0., 0., 1.]).unwrap();
        let (_, turn) = nodes.iter().find(|(_, node)| node.style.kind == 6 && node.children.contains(id)).unwrap();
        let t = super::leaving::turn_of(&turn.style);
        (ink.style.frame, [t.a, t.b, t.c, t.d, t.tx, t.ty])
    })
}

fn placed([x, y]: [f64; 2], [a, b, c, d, tx, ty]: [f64; 6]) -> [f64; 2] {
    [x * a + y * c + tx, x * b + y * d + ty]
}

fn near(a: [f64; 2], b: [f64; 2]) {
    assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6, "{a:?} {b:?}");
}

#[test]
fn a_mirrored_view_between_two_pixels_covers_the_pixels_of_its_own_layer() {
    for leading in [56., 56.375, 91.7, 120.2] {
        let ([x, y, width, height], turn) = turned(".scale(x: -1, y: 1)", leading);
        assert_eq!([x * 2., y * 2.].map(f64::fract), [0.; 2]);
        near(placed([x, y], turn), [x + width, y]);
        near(placed([x + width, y + height], turn), [x, y + height]);
    }
}

#[test]
fn a_turned_view_between_two_pixels_turns_around_the_middle_of_its_own_layer() {
    for pose in [".rotation(30)", ".scale(0.5)", ".scale(x: -1, y: 1).rotation(90)"] {
        let ([x, y, width, height], turn) = turned(pose, 56.375);
        let middle = [x + width / 2., y + height / 2.];
        near(placed(middle, turn), middle);
    }
}

#[test]
fn a_linear_slider_between_two_pixels_fills_the_track_of_its_own_layer() {
    for (leading, value, expected) in [(122.6667, 0.6, [122.5, 69.]), (6., 0.6, [6., 68.5]), (122.6667, 1., [122.5, 115.])] {
        let source = format!(
            r##"state shown = false
ZStack(alignment: .topLeading) {{ Slider(shown ? {value} : 0, lineWidth: 2).linear(["align": "center", "round": true, "live": false]).tint("#ff0000").frame(width: 114.6667, height: 10).margin(leading: {leading}, top: 2) }}.frame(width: 360, height: 40)"##
        );
        let [x, _, width, _] = shown(&source, |nodes| nodes.iter().find(|(_, node)| node.style.color == [1., 0., 0., 1.]).unwrap().1.style.frame);
        near([x, width], expected);
    }
}

#[test]
fn named_gradients_reach_the_host_before_it_supplies_the_colors() {
    shown(r#"
        state shown = false
        VStack(spacing: 0) {
            if shown {
                Rect().gradient(space: "card").cornerRadius(0.01, curve: "path").frame(height: 44).fillWidth()
                Rect().gradient(space: "footer", samples: 2, sampleAt: 0).frame(height: 36).fillWidth()
            }
        }.fillWidth().cornerRadius(20, curve: "path").clip()
    "#, |nodes| {
        let spaces = nodes.iter().map(|(_, node)| node).filter(|n| n.style.kind == 15)
            .map(|n| (n.name.as_str(), n.style.frame[3], n.style.args[4], n.style.flags & 4 != 0)).collect::<Vec<_>>();
        assert_eq!(spaces, [("card", 44., 8., false), ("footer", 36., 2., true)]);
    });
}

#[test]
fn a_flipped_blur_and_a_scaled_picture_keep_their_local_transforms() {
    let layers = |top| {
        let source = format!(r##"
            state shown = false
            ZStack(alignment: .topLeading) {{
                ZStack {{ Rect().fill("#3187ee") }}.frame(width: 21, height: 21)
                    .layerEffect("identity", passes: [["blur": [11, 7], "edge": "extend"]])
                    .scale(x: 1, y: -1).margin(leading: 42, top: {top})
                Rect().fill("#ff0000").frame(width: 50, height: 50).scale(240 / 158).margin(leading: 10, top: {top})
            }}.frame(width: 380, height: 540)
        "##);
        shown(&source, |nodes| {
            nodes.iter().filter(|(_, node)| node.style.kind == 6).map(|(_, node)| {
                let [x, y, w, h] = node.style.frame;
                ([x, y - top, w, h], node.style.args)
            }).collect::<Vec<_>>()
        })
    };
    let initial = layers(39.);
    assert_eq!(initial.len(), 2);
    for y in [38., 37.5, 80., 290.] {
        assert_eq!(layers(y), initial);
    }
}

#[test]
fn a_divider_tracks_the_same_pixel_as_its_row() {
    for top in [1., 1.2, 1.25, 10.8] {
        let source = format!(r##"
            state shown = false
            ZStack(alignment: .topLeading) {{
                Rect().fill("#ff0000").frame(width: 50, height: 50).margin(top: {top})
                Divider().color("#00ff00").margin(leading: 70, top: {top} + 69, trailing: 1)
            }}.frame(width: 380, height: 160)
        "##);
        shown(&source, |nodes| {
            let y = |color| nodes.iter().find(|(_, n)| n.style.color == color).unwrap().1.style.frame[1];
            assert_eq!(y([0., 1., 0., 1.]) - y([1., 0., 0., 1.]), 69.);
        });
    }
}

#[test]
fn a_partially_visible_row_keeps_its_bottom_divider() {
    let source = r##"
        state shown = false
        ScrollView {
            List(spacing: 0) {
                for i in range(80) key i {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#ff0000").frame(width: 50, height: 50)
                        Divider().color("#00ff00").margin(leading: 70, top: 69, trailing: 1)
                    }.frame(height: 70).fillWidth()
                }
            }
        }.fillWidth().fillHeight()
    "##;
    shown(source, |nodes| {
        let ys = nodes.iter().filter(|(_, n)| n.style.color == [0., 1., 0., 1.])
            .map(|(_, n)| n.style.frame[1]).collect::<Vec<_>>();
        let expected = (0..1360).step_by(70).map(|y| f64::from(y + 69)).collect::<Vec<_>>();
        assert_eq!(ys, expected);
    });
}

#[test]
fn a_page_with_a_protected_picture_shows_everything_but_that_picture() {
    let source = r##"state shown = false
VStack {
    Rect().fill("#ff0000").frame(width: 36, height: 20)
    ZStack { Rect().fill("#00ff00").frame(width: 30, height: 20) }.preventsCapture()
    Rect().fill("#0000ff").frame(width: 24, height: 20).preventsCapture()
}.frame(width: 300, height: 100)"##;
    shown(source, |nodes| {
        let shows = |color: [f64; 4]| nodes.iter().any(|(_, node)| node.style.color == color.map(|part| part as _));
        assert!(shows([1., 0., 0., 1.]));
        assert!(!shows([0., 1., 0., 1.]) && !shows([0., 0., 1., 1.]));
    });
}
