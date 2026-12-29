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
fn capture_groups_keep_empty_surfaces_and_own_their_shape() {
    let source = r##"state shown = false
    VStack {
        Rect().frame(width: 10, height: 10).preventsCapture()
        Rect().fill("#00ff00").frame(width: 80, height: 80).mask("circle").preventsCapture()
    }.frame(width: 300, height: 100)"##;
    shown(source, |nodes| {
        let mut groups = nodes.iter().map(|(_, node)| node).filter(|n| n.style.kind == super::CAPTURE);
        assert!(groups.next().unwrap().children.is_empty());
        let ring = groups.next().unwrap();
        assert_eq!(ring.style.flags, 1);
        assert_eq!(ring.style.radii, [40.; 4]);
        assert_eq!(ring.children.len(), 1);
        assert!(groups.next().is_none());
    });
}

#[test]
fn a_page_shows_protected_pictures_only_inside_separate_capture_masks() {
    let source = r##"state shown = false
VStack {
    Rect().fill("#ff0000").frame(width: 36, height: 20)
    ZStack { Rect().fill("#00ff00").frame(width: 30, height: 20) }.preventsCapture()
    Rect().fill("#0000ff").frame(width: 24, height: 20).preventsCapture()
}.frame(width: 300, height: 100)"##;
    shown(source, |nodes| {
        let mut masks = Vec::new();
        for (color, width) in [([1., 0., 0., 1.], 36.), ([0., 1., 0., 1.], 30.), ([0., 0., 1., 1.], 24.)] {
            let ink: Vec<_> = nodes.iter().filter(|(_, node)| node.style.color == color.map(|part| part as _)).collect();
            assert_eq!(ink.len(), 1);
            let (id, node) = ink[0];
            let (parent, group) = nodes.iter().find(|(_, owner)| owner.children.contains(id)).unwrap();
            assert_eq!(group.style.kind == super::CAPTURE, width != 36.);
            if width != 36. {
                assert_eq!(group.style.frame, node.style.frame);
                assert_eq!(group.children.len(), 1);
                masks.push(*parent);
            }
        }
        assert_ne!(masks[0], masks[1]);
    });
}

#[test]
fn an_already_routed_child_cannot_leave_a_protected_ancestor() {
    let source = r##"state closed = false
        HStack {
            ZStack { Rect().fill("#ff0000").frame(width: 28, height: 20).id("photo") }
                .opacity(closed ? 0.6 : 1).preventsCapture(closed)
            Rect().fill("#00ff00").frame(width: 20, height: 20)
        }"##;
    let page = motion_tests::hosted(motion_tests::test_page(source));
    let display = open().id;
    let state = crate::find::<Mutex<Presenter>>(display).unwrap();
    for (i, closed) in [false, true, false, true].into_iter().enumerate() {
        assert_eq!(step(page, Some(&motion_tests::packet(Some(closed), None)), Output::Host).state, crate::DONE);
        if i == 0 {
            let node = crate::with_page_snapshot(page, |s| {
                s.session.instances().iter().find(|v| v.kind == loom_runtime::layout::tree::Kind::Rect as u8).unwrap().node.0
            }).unwrap();
            super::route(display, page, 0, Some((node, 0))).unwrap();
        }
        assert_eq!(present(display, page, 2., 0, accept), Some(1));
        let locked = state.lock().unwrap();
        let nodes = &locked.previous.nodes;
        for (color, covered) in [([1., 0., 0., 1.], closed), ([0., 1., 0., 1.], false)] {
            let mut node = nodes.iter().find(|(_, n)| n.style.color == color.map(|c| c as _)).unwrap();
            let mut masked = false;
            while let Some(parent) = nodes.iter().find(|(_, n)| n.children.contains(&node.0)) {
                masked |= parent.1.style.kind == super::CAPTURE;
                node = parent;
            }
            assert_eq!(masked, covered, "frame {i}, {color:?}");
        }
    }
    drop(state);
    assert!(crate::free(display) && crate::free(page));
}

#[test]
fn a_reused_row_cannot_crossfade_a_protected_picture_onto_a_public_layer() {
    let source = r##"state shown = false
VStack {
    for row in [1, 2] key row {
        Image(shown ? "photo" : "poster").frame(width: 30, height: 20).crossfade(0.2).preventsCapture(row == 1 && shown)
    }
}.frame(width: 300, height: 100)"##;
    let document = motion_tests::test_document(source);
    let hex = document.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let page = motion_tests::hosted(crate::page::host::tests::hosted(&hex, 1));
    let id = open();
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let draw = |guarded| {
        let packet = motion_tests::packet(Some(guarded), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let locked = state.lock().unwrap();
        let tree = &locked.previous;
        let mut pictures = Vec::new();
        for (at, (id, node)) in tree.nodes.iter().enumerate().filter(|(_, (_, n))| n.style.kind == 10) {
            let masked = tree.nodes.iter().any(|(_, n)| n.style.kind == super::CAPTURE && n.children.contains(id));
            assert_eq!(tree.protected(at), masked);
            assert_eq!(masked, guarded && pictures.is_empty());
            pictures.push((*id, node.identity));
        }
        assert_eq!(pictures.len(), 2);
        pictures
    };
    let masked = draw(true);
    let public = draw(false);
    let again = draw(true);
    assert_eq!(masked[0].1, public[0].1 | super::PROTECTED_PICTURE);
    assert_ne!(public[0].1, again[0].1);
    assert_eq!(masked[0].1, again[0].1);
    assert_ne!(masked[0].0, public[0].0);
    assert_ne!(public[0].0, again[0].0);
    assert_eq!(masked[1], public[1]);
    assert_eq!(public[1], again[1]);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_border_the_host_cannot_paint_does_not_erase_the_page() {
    let source = r##"state shown = false
VStack {
    Rect().frame(width: 20, height: 10).fill("#ff0000")
    Rect().frame(width: 20, height: 10).fill("#00ff00").border("#1199ff", 2, dash: [6, 4])
    if shown { Rect().frame(width: 38, height: 38).border("#1199FF", 2, dash: [6, 4]).id("stressProbe") }
    Rect().frame(width: 20, height: 10).fill("#0000ff")
}"##;
    let page = motion_tests::test_page(source);
    let id = open();
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    for (on, paths) in [(false, 0), (true, 2), (false, 1)] {
        if on { motion_tests::hosted(page); }
        let packet = motion_tests::packet(Some(on), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let presenter = state.lock().unwrap();
        let nodes = &presenter.previous.nodes;
        for color in [[1., 0., 0., 1.], [0., 1., 0., 1.], [0., 0., 1., 1.]] {
            assert!(nodes.iter().any(|(_, n)| n.style.color == color));
        }
        assert_eq!(nodes.iter().filter(|(_, n)| n.style.kind == 20).count(), paths);
        assert!(presenter.reason.is_empty(), "a recovered border left a surface failure");
        assert_eq!(presenter.failures.len(), usize::from(paths == 0));
        drop(presenter);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(0));
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_rejected_layer_is_isolated_and_recovers_on_a_resource_update() {
    extern "C" fn reject_green(_: usize, event: u32, _: u64, _: u64, _: u32, style: &super::Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        event != 0 || style.color != [0., 1., 0., 1.]
    }
    let source = r##"state shown = false
VStack {
    Rect().frame(width: 20, height: 10).fill("#ff0000")
    Rect().frame(width: 20, height: 10).fill(shown ? "#00ff00" : "#112233")
    Rect().frame(width: 20, height: 10).fill("#0000ff")
}"##;
    let page = motion_tests::hosted(motion_tests::test_page(source));
    let id = open();
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let colors = || state.lock().unwrap().previous.nodes.iter().map(|(_, n)| n.style.color).collect::<Vec<_>>();
    for (on, reject) in [(true, true), (true, false), (false, false), (true, true)] {
        let packet = motion_tests::packet(Some(on), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        state.lock().unwrap().stamp = None;
        let sink: super::Sink = if reject { reject_green } else { accept };
        assert_eq!(present(id.id, page, 2., 0, sink), Some(1));
        let shown = colors();
        assert_eq!(state.lock().unwrap().failures.len(), usize::from(reject));
        assert!(shown.contains(&[1., 0., 0., 1.]) && shown.contains(&[0., 0., 1., 1.]));
        assert_eq!(shown.contains(&[0., 1., 0., 1.]), on && !reject);
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn conic_keyframes_keep_the_gradient_and_send_the_full_turn_to_the_host() {
    shown(r##"
        state shown = false
        ZStack {
            Rect().frame(width: 40, height: 40).gradient(type: "conic", colors: ["#ff0000", "#0000ff"])
                .keyframes(gradientColors: [["#ff0000", "#0000ff"], ["#00ff00", "#ff0000"]], gradientStops: [[0, 1], [0.1, 0.9]], startAngle: [0, 6.283185307179586], duration: 9, repeat: true)
        }
    "##, |nodes| {
        let (_, gradient) = nodes.iter().find(|(_, node)| node.style.kind == 17).unwrap();
        assert_eq!(gradient.stops.len(), 2);
        let rows = gradient.path.as_slice();
        assert_eq!(rows[0][1..3], [9., 2.]);
        assert_eq!(rows[0][4..], [9., 0., f64::INFINITY]);
        assert_eq!(rows[5][1..5], [0., 1., 0., 1.]);
        assert_eq!(rows[7][1..3], [10., 2.]);
        assert_eq!(rows[13][0], 0.9);
        assert_eq!(rows[14][1..3], [11., 25.]);
        assert!((rows[21][2] - 0.5).abs() < 1e-9);
        assert_eq!(rows[21][3], 1.);
        assert_eq!(rows[39][1], 1.);
    });
}

#[test]
fn a_path_mask_keeps_its_geometry_and_animates_with_a_conic_gradient() {
    shown(r##"
        state shown = false
        ZStack {
            Rect().frame(width: 100, height: 40).gradient(type: "conic", colors: ["#111111", "#222222"])
                .mask(path: "M10 10 L90 10", stroke: 2)
                .keyframes(path: ["M10 10 L90 10", "M10 14 L90 6"], lineWidth: [2, 3], gradientColors: [["#111111", "#222222"], ["#222222", "#111111"]], startAngle: [0, 1], duration: 1, repeat: true)
        }
    "##, |nodes| {
        let get = |kind| &nodes.iter().find(|(_, node)| node.style.kind == kind).unwrap().1;
        let mask = get(21);
        assert_eq!(mask.path.len(), 2);
        assert_eq!(mask.style.args[0], 2.);
        assert!(mask.looped.is_some());
        assert_eq!(get(17).path.as_slice()[0][1..3], [9., 2.]);
    });
}

#[test]
fn dashed_borders_show_the_outline_and_hand_the_phase_to_the_compositor() {
    shown(r##"
        state shown = false
        ZStack {
            Rect().frame(width: 40, height: 40).cornerRadius(8).border("#ff0000", 2)
                .dash(["pattern": [4, 2], "phase": 3]).keyframes(dashPhase: [0, 6], duration: 0.5, repeat: true)
            Rect().frame(width: 20, height: 10).border("#0000ff", 1).dash(["pattern": [2, 3], "phase": 1])
        }
    "##, |nodes| {
        let paths: Vec<_> = nodes.iter().filter_map(|(_, node)| (node.style.kind == 20).then_some(node)).collect();
        assert_eq!(paths.len(), 2);
        for (path, pattern, phase) in [(paths[0], [4., 2.], 3.), (paths[1], [2., 3.], 1.)] {
            let dashes = path.path.as_slice().iter().filter(|row| row[0] == 5.).map(|row| row[1]).collect::<Vec<_>>();
            assert_eq!(dashes, pattern);
            assert_eq!(path.style.args[3], phase);
        }
        let track = paths[0].looped.as_ref().unwrap();
        let rows = track.0.rows(track.1);
        assert_eq!(rows[0][1], 13.);
        assert_eq!(rows[0][4], 0.5);
        assert_eq!(rows[2][2], 6.);
        assert!(paths[1].looped.is_none());
    });
}

#[test]
fn square_hard_edges_only_disable_antialiasing_on_the_marked_fill() {
    shown(
        r##"state shown = false
        ZStack {
            Rect().fill("#ff0000").frame(width: 40, height: 20).hardEdges()
            Rect().fill("#00ff00").frame(width: 40, height: 20)
        }"##,
        |nodes| {
            let edges = |color| nodes.iter().find(|(_, n)| n.style.color == color).unwrap().1.style.flags & 2;
            assert_eq!(edges([1., 0., 0., 1.]), 2);
            assert_eq!(edges([0., 1., 0., 1.]), 0);
        },
    );
}

#[test]
fn a_slider_moves_one_thumb_with_its_shadow_and_ring() {
    for vertical in [true, false] {
        let source = format!(
            r##"state shown = false
            ZStack {{ Slider(0.8, vertical: {vertical}).tint("#0000ff").background("#00ff00").foreground("#ffffff").borderColor("#ff0000").padding(h: 6, v: 11).frame(width: 30, height: 100) }}"##
        );
        shown(&source, |nodes| {
            let thumb = &nodes.iter().find(|(_, n)| n.style.kind == 30).unwrap().1;
            assert!(thumb.children.is_empty());
            assert_eq!(thumb.style.color, [1.; 4]);
            if vertical {
                assert_eq!(thumb.style.frame[2..], [18., 18.]);
                assert_eq!(thumb.style.args[..5], [0., 2., 5., 0.3, 2.]);
                assert_eq!(thumb.style.radii, [1., 0., 0., 1.]);
            } else {
                assert_eq!(thumb.style.args[..5], [0., 1., 2., 0.25, 0.]);
            }
        });
    }
}

#[test]
fn a_padded_slider_knob_keeps_subpixel_placement_and_clips_the_outer_shadow() {
    for (value, x, shift, left, right) in [(0., -3., 0., 3., 0.), (0.5025, 47., 0.5, 0., 0.), (1., 97., 0., 0., 3.5)] {
        let source = format!(
            r##"state shown = false
            ZStack(alignment: .topLeading) {{ Slider({value}, knob: 17).frame(width: 117, height: 26) }}.frame(width: 240, height: 40)"##
        );
        shown(&source, |nodes| {
            let track = nodes.iter().find(|(_, n)| n.style.frame[2..] == [100., 2.]).unwrap().1.style.frame;
            let knob = &nodes.iter().find(|(_, n)| n.style.kind == 35).unwrap().1.style;
            assert_eq!(knob.flags, 1);
            assert_eq!(knob.frame, [track[0] - 8.5 + x, track[1] - 11., 23.5, 23.]);
            assert_eq!(knob.args, [17., shift, left, right, 0., 2.]);
        });
    }
}

#[test]
fn a_progress_fill_survives_a_buffered_range_disappearing() {
    let source = r##"state shown = false
        VStack { Slider(shown ? 1 : 0.25, lineWidth: 5).linear(["round": true, "ranges": [[0, 0.5]]]).tint("#ff0000").frame(width: 200, height: 12) }"##;
    let page = motion_tests::hosted(motion_tests::test_page(source));
    let id = open();
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let progress = |full| {
        let packet = motion_tests::packet(Some(full), None);
        assert_eq!(step(page, Some(&packet), Output::Host).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let locked = state.lock().unwrap();
        let nodes = &locked.previous.nodes;
        let (key, fill) = nodes.iter().find(|(_, n)| n.style.color == [1., 0., 0., 1.]).unwrap();
        assert_eq!(fill.style.frame[2], if full { 200. } else { 50. });
        assert!(nodes.iter().any(|(_, n)| n.children.last() == Some(key) && n.style.kind == 4));
        *key
    };
    let key = progress(false);
    assert_eq!(progress(true), key);
    assert_eq!(progress(false), key);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn text_reveal_keeps_its_glyphs_and_hands_both_directions_to_the_layer_clock() {
    for (from, to) in [(2, 11), (11, 0)] {
        let source = format!(
            r#"state shown = false
            VStack {{ Text("hello world").keyframes(reveal: [{from}, {to}], duration: 0.5).id("text") }}"#
        );
        let document = motion_tests::test_document(&source);
        let page = motion_tests::hosted(crate::page::host::tests::hosted_document(&document, 1));
        let id = open();
        assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        {
            let locked = state.lock().unwrap();
            let nodes = &locked.previous.nodes;
            let text = &nodes.iter().find(|(_, node)| node.style.kind == 9).unwrap().1;
            assert_eq!(text.name, "hello world");
            assert_ne!(text.style.flags & (1 << 14), 0);
            assert_eq!(text.style.args[2..5], [-1., f64::from(from), f64::from(to)]);
            assert_eq!(text.style.radii[2], 0.5);
        }
        drop(state);
        assert!(crate::free(id.id) && crate::free(page));
    }
}

#[test]
fn shadow_keyframes_reach_both_box_and_content_layers_before_the_delay() {
    for (path, kind) in [(true, 3), (false, 7)] {
        let source = format!(r##"state shown = false
            ZStack {{
                Rect().frame(width: 40, height: 4).fill("#ff0000")
                    .shadow(color: "#000000", radius: 4, x: 0, y: 0, opacity: 0, path: {path})
                    .keyframes(shadowOpacity: [0, 0.7, 0], times: [0, 0.35, 1], duration: 0.7, delay: 0.12)
            }}"##);
        shown(&source, |nodes| {
            let shadow = &nodes.iter().find(|(_, n)| n.style.kind == kind).unwrap().1;
            assert_eq!(shadow.style.args[..4], [0., 0., 4., 0.12]);
            let (motion, part) = shadow.looped.as_deref().unwrap();
            let rows = motion.rows(*part);
            assert_eq!(rows[0][1..3], [16., 3.]);
            assert_eq!(rows[2][1..3], [0.35, 0.7]);
        });
    }
}

#[test]
fn text_pushes_only_when_its_letters_change_including_an_empty_label() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PUSHES: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn record(_: usize, event: u32, _: u64, _: u64, _: u32, style: &super::Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        if event == 12 && style.radii[2..] == [1., 0.22] {
            PUSHES.fetch_add(1, Ordering::Relaxed);
        }
        true
    }
    let source = r#"state shown = false
        ZStack { Text(shown ? "" : "Weak").contentTransition("push").id("title")
                 Text(shown ? "After" : "Before") }"#;
    let page = crate::page::host::tests::hosted_document(&motion_tests::test_document(source), 1);
    let id = open();
    let mut original = None;
    for (show, total) in [(false, 0), (true, 1), (true, 1), (false, 2)] {
        let packet = motion_tests::packet(Some(show), None);
        assert_eq!(step(page, Some(&packet), Output::Advance).state, crate::DONE);
        assert!(present(id.id, page, 2., 0, record).is_some());
        let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
        let locked = state.lock().unwrap();
        let (key, text) = locked.previous.nodes.iter().find(|(_, n)| n.style.kind == 9 && matches!(n.name.as_str(), "" | "Weak")).unwrap();
        assert_eq!(*key, *original.get_or_insert(*key));
        if show { assert_eq!(text.style.frame[3], 0.); }
        assert_eq!(PUSHES.load(Ordering::Relaxed), total);
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn anchored_loops_keep_media_time_and_plain_loops_start_at_commit() {
    let source = r##"state shown = false
        ZStack {
            Rect().fill("#ff0000").frame(width: 10, height: 2)
                .keyframes(rotation: [0, 360], duration: 1.5, repeat: true, since: shown ? 0.123456789 : 0)
            Rect().frame(width: 10, height: 2).keyframes(opacity: [0, 1], duration: 1)
        }"##;
    shown(source, |nodes| {
        for (kind, start) in [(6, 0.123456789), (5, 0.)] {
            let (_, node) = nodes.iter().find(|(_, n)| n.style.kind == kind && n.looped.is_some()).unwrap();
            assert_eq!(node.style.radii[2..], [1., start]);
        }
    });
}

#[test]
fn only_whole_layer_materials_share_the_image_mask_with_their_children() {
    for (edge, whole, scale) in [("", false, 1.), ("material", false, 2.), ("layer", true, 2.)] {
        let source = format!(r##"state shown = false
            VStack {{
                ZStack {{ Rect().frame(width: 20, height: 20).fill("#ff0000") }}
                    .frame(width: 50, height: 50).backdrop(material: "light", edge: "{edge}").mask(image: "cut")
                ZStack {{}}.frame(width: 60, height: 20).backdrop(material: "light", edge: "{edge}").mask("capsule")
            }}"##);
        shown(&source, |nodes| {
            assert_eq!(nodes.iter().filter(|(_, n)| n.style.kind == 40).count(), 2);
            assert_eq!(nodes.iter().any(|(_, n)| n.style.kind == 18), whole);
            let (_, shape) = nodes.iter().find(|(_, n)| n.style.kind == 14).unwrap();
            assert_eq!(shape.style.args[5], scale);
        });
    }
}

#[test]
fn a_stack_keeps_one_transform_for_both_children_while_raised_and_lowered() {
    let source = r##"state shown = false
        VStack {
            ZStack {
                Rect().frame(width: 18, height: 12).fill("#ff0000")
                Rect().frame(width: 12, height: 12).fill("#00ff00")
            }.scale(shown ? 1.035 : 1).zIndex(shown ? 1 : 0)
            Rect().frame(width: 10, height: 10).fill("#0000ff")
        }.background("#888888")"##;
    let page = motion_tests::hosted(motion_tests::test_page(source));
    let id = open();
    let state = crate::find::<Mutex<Presenter>>(id.id).unwrap();
    let raise = |shown| {
        assert_eq!(step(page, Some(&motion_tests::packet(Some(shown), None)), Output::Host).state, crate::DONE);
        assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
        let locked = state.lock().unwrap();
        let nodes = &locked.previous.nodes;
        let (key, stack) = nodes.iter().find(|(_, n)| n.style.kind == 6 && n.children.len() == 2).unwrap();
        assert_eq!(stack.style.radii[0], if shown { 1. } else { 0. });
        if shown {
            let (_, parent) = nodes.iter().find(|(_, n)| n.children.contains(key)).unwrap();
            assert_eq!(parent.children.len(), 2);
            assert_eq!(parent.children.last(), Some(key));
        }
        *key
    };
    let key = raise(false);
    assert_eq!(raise(true), key);
    assert_eq!(raise(false), key);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn one_sided_stacks_expose_the_anchor_without_shifting_their_fill() {
    let source = r##"state shown = false
        ZStack {
            Rect().frame(width: 100, height: 4).fill("#ff0000").anchor(.leading)
                .scale(x: 0.5).backface(false)
        }"##;
    shown(source, |nodes| {
        let (id, fill) = nodes.iter().find(|(_, n)| n.style.kind == 28).unwrap();
        let (_, stack) = nodes.iter().find(|(_, n)| n.style.kind == 6 && n.children.contains(id)).unwrap();
        assert_ne!(stack.style.flags & 256, 0);
        assert_eq!(stack.style.color[..2], [0., 0.5]);
        let turn = super::leaving::turn_of(&stack.style);
        assert_eq!(turn.a, 0.5);
        assert_eq!(turn.d, 1.);
        let [x, y, ..] = fill.style.frame;
        near([turn.a * x + turn.tx, turn.d * y + turn.ty], [x, y]);
    });
}
