use crate::binary::DecodeProfile;
use crate::display::{Affine, Command, Effect, Grid, Op, PathSource, Scene, Stage, Step, Swap, Theme};
use crate::document::decode;
use crate::layout::box_model::Size;
use crate::layout::engine::TextAnswer;
use crate::layout::page::{PageLayout, TextHost, TextItem};
use crate::layout::tree::Kind;
use crate::model::{Frame, Trust};
use crate::session::{Event, Input, Session};

const NAPS_PAGE: &str = include_str!("../../../tests/fixtures/scene-naps.txt");
const EXITS_PAGE: &str = include_str!("../../../tests/fixtures/scene-exits.txt");
const CUTS_PAGE: &str = include_str!("../../../tests/fixtures/scene-cuts.txt");
const MOVES_PAGE: &str = include_str!("../../../tests/fixtures/scene-moves.txt");
const FRAME: f64 = 1.0 / 60.0;
const EPS: f64 = 1e-9;

struct FractionalLines;

impl TextHost for FractionalLines {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let size = Size { width: item.text.len() as f64 * 7.3, height: 16.6 };
        TextAnswer { size, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 16.0, height: 16.0 }
    }
}

fn hex_bytes(text: &str) -> Vec<u8> {
    let hex = text.trim();
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPS || a.to_bits() == b.to_bits()
}

fn frames_close(a: Frame, b: Frame) -> bool {
    close(a.x, b.x) && close(a.y, b.y) && a.width.to_bits() == b.width.to_bits() && a.height.to_bits() == b.height.to_bits()
}

fn normalize_frame(frame: &mut Frame, other: Frame) {
    assert!(frames_close(*frame, other), "frame mismatch: {frame:?} vs {other:?}");
    frame.x = other.x;
    frame.y = other.y;
}

fn op_frame(op: &mut Op) -> &mut Frame {
    match op {
        Op::Fill { frame, .. }
        | Op::Corners { frame, .. }
        | Op::Stroke { frame, .. }
        | Op::Text { frame, .. }
        | Op::Picture { frame, .. }
        | Op::Vector { frame, .. } => frame,
    }
}

fn normalize_op(op: &mut Op, mut other: Op) {
    normalize_frame(op_frame(op), *op_frame(&mut other));
}

fn resolve_command(scene: &Scene, command: Command) -> (Command, String) {
    let mut command = command;
    let mut extra = String::new();
    match &mut command.step {
        Step::Shade { gradient, .. } => {
            let g = scene.gradients[std::mem::take(gradient) as usize];
            let s = g.stops.start as usize;
            let e = s + g.stops.count as usize;
            extra = format!("{:?}:{:?}", g.shape, &scene.stops[s..e]);
        }
        Step::Border { stroke, .. } if stroke.dash.count > 0 => {
            let s = stroke.dash.start as usize;
            let e = s + stroke.dash.count as usize;
            stroke.dash.start = 0;
            extra = format!("{:?}", &scene.dashes[s..e]);
        }
        Step::Path { path, stroke, .. } => {
            let p = match &scene.paths[std::mem::take(path) as usize] {
                PathSource::Text(text) => format!("T:{text}"),
                PathSource::Drawn { verbs, points, whole } => {
                    format!("D:{whole}:{:?}:{:?}", verbs.count, points.count)
                }
            };
            let d = if let Some(stroke) = stroke && stroke.dash.count > 0 {
                let s = stroke.dash.start as usize;
                let e = s + stroke.dash.count as usize;
                stroke.dash.start = 0;
                format!("{:?}", &scene.dashes[s..e])
            } else {
                String::new()
            };
            extra = format!("{p}|{d}");
        }
        Step::Group { effect, .. } => match effect {
            Effect::Mask { operand, .. } => {
                extra = format!("{:?}", scene.masks[std::mem::take(operand) as usize]);
            }
            Effect::Project { matrix, .. } => {
                extra = format!("{:?}", scene.matrices[std::mem::take(matrix) as usize]);
            }
            _ => {}
        },
        _ => {}
    }
    (command, extra)
}

fn assert_scenes_match(kept: &Scene, fresh: &Scene, label: &str) {
    assert_eq!(kept.wake, fresh.wake, "wake mismatch at {label}");
    assert_eq!(kept.commands.len(), fresh.commands.len(), "command count mismatch at {label}");
    for (idx, (&a, &b)) in kept.commands.iter().zip(&fresh.commands).enumerate() {
        let (mut ca, ea) = resolve_command(kept, a);
        let (cb, eb) = resolve_command(fresh, b);
        assert_eq!(ea, eb, "table mismatch at cmd {idx} ({label})");
        match (&mut ca.step, cb.step) {
            (Step::Shadow { shell: sa, .. }, Step::Shadow { shell: sb, .. })
            | (Step::Fill { shell: sa, .. }, Step::Fill { shell: sb, .. })
            | (Step::Shade { shell: sa, .. }, Step::Shade { shell: sb, .. })
            | (Step::Border { shell: sa, .. }, Step::Border { shell: sb, .. }) => {
                normalize_frame(&mut sa.frame, sb.frame);
            }
            (Step::Path { frame: fa, .. }, Step::Path { frame: fb, .. })
            | (Step::Control { frame: fa, .. }, Step::Control { frame: fb, .. }) => {
                normalize_frame(fa, fb);
            }
            (Step::Content(oa), Step::Content(ob)) => normalize_op(oa, ob),
            (Step::Group { effect: Effect::Clip(sa), .. }, Step::Group { effect: Effect::Clip(sb), .. }) => {
                normalize_frame(&mut sa.frame, sb.frame);
            }
            (
                Step::Group { effect: Effect::Mask { bounds: ba, .. }, .. },
                Step::Group { effect: Effect::Mask { bounds: bb, .. }, .. },
            ) => {
                normalize_frame(ba, bb);
            }
            _ => {}
        }
        if let (Step::Group { effect: Effect::Transform(a), .. }, Step::Group { effect: Effect::Transform(b), .. }) = (&mut ca.step, cb.step) {
            let place = |by: Affine| [by.a, by.b, by.c, by.d, by.tx, by.ty];
            assert!(place(*a).iter().zip(place(b)).all(|(x, y)| (x - y).abs() < 1e-7), "turned at cmd {idx} ({label})");
            *a = b;
        }
        assert_eq!(ca, cb, "command mismatch at cmd {idx} ({label})");
    }
    let near = |a: [f64; 2], b: [f64; 2]| close(a[0], b[0]) && close(a[1], b[1]);
    assert_eq!(kept.loops.len(), fresh.loops.len(), "loops at {label}");
    assert!(kept.loops.iter().zip(&fresh.loops).all(|(a, b)| (a.0, &a.1) == (b.0, &b.1) && near(a.2, b.2)), "loops at {label}");
    assert_eq!(kept.turn_origins.len(), fresh.turn_origins.len(), "turns at {label}");
    assert!(kept.turn_origins.iter().zip(&fresh.turn_origins).all(|(a, b)| a.0 == b.0 && near(a.1, b.1)), "turns at {label}");
    assert_eq!(kept.swaps.table.len(), fresh.swaps.table.len(), "swaps at {label}");
    for (&a, &b) in kept.swaps.table.iter().zip(&fresh.swaps.table) {
        assert!(near(a.base, b.base) && frames_close(a.shell.frame, b.shell.frame), "swap place at {label}");
        assert_eq!(a.snapshot.is_some(), b.snapshot.is_some());
        assert_eq!(Swap { base: b.base, shell: b.shell, snapshot: b.snapshot, ..a }, b, "swap at {label}");
    }
}

struct Shown<'a> {
    page: PageLayout,
    session: Session<'a>,
    scene: Scene,
    size: Size,
    calm: bool,
}

impl<'a> Shown<'a> {
    fn open(bytes: &'a [u8], skip_keep: bool) -> Self {
        let document = decode(bytes, DecodeProfile::Bundled).unwrap();
        let mut page = PageLayout::default();
        page.row_keep = Some(6.0);
        let session = Session::open(document, Trust::App).unwrap();
        let mut scene = Scene::default();
        scene.skip_keep = skip_keep;
        Self { page, session, scene, size: Size { width: 420.0, height: 480.0 }, calm: false }
    }

    fn wheel(&mut self, by: f64) {
        let count = self.session.instances().len();
        let found = (0..count)
            .filter_map(|i| self.page.element(i))
            .find(|&e| self.page.layout.n(e).kind == Kind::Scroll);
        if let Some(scroll) = found {
            self.page.scroll_by(scroll, by);
        }
    }

    fn draw(&mut self, time: f64) {
        self.session.show(&mut self.page, &mut FractionalLines, self.size).unwrap();
        let stage = Stage { reduces_motion: self.calm, ..Stage::at(time) };
        self.page.scene_at(stage, self.size, Grid::default(), &mut self.scene);
        assert!(self.scene.is_complete());
    }
}

#[test]
fn kept_scene_subtrees_match_fresh_across_non_dyadic_scrolls_and_updates() {
    for (name, raw) in [("naps", NAPS_PAGE), ("exits", EXITS_PAGE), ("cuts", CUTS_PAGE), ("moves", MOVES_PAGE), ("loops", MOVES_PAGE)] {
        let bytes = hex_bytes(raw);
        let mut kept = Shown::open(&bytes, false);
        let mut fresh = Shown::open(&bytes, true);
        for shown in [&mut kept, &mut fresh] {
            shown.page.set_native_loops(name == "loops");
        }
        let mut time = 0.0;
        let mut seed = 19_u64;
        let mut next = |limit: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % limit
        };
        let mut total_kept = 0usize;
        let mut last = (0, Vec::new());
        let mut total_cmds = 0usize;
        for round in 0..240 {
            time += FRAME;
            let choice = next(18);
            let row = if choice == 8 { next(16) as i64 } else { 0 };
            for shown in [&mut kept, &mut fresh] {
                match choice {
                    0..=6 => {
                        let deltas = [37.3, -51.7, 12.6, -88.4, 24.9, -19.1, 63.7];
                        shown.wheel(deltas[choice as usize]);
                    }
                    7 => {
                        if name == "moves" || name == "loops" {
                            shown.session.step(&[Event::Handler(if round % 2 == 0 { "paint" } else { "count" }, &[])]).unwrap();
                        } else if name == "naps" {
                            shown.session.step(&[Event::Handler("paint", &[])]).unwrap();
                        } else {
                            shown.session.step(&[Event::Handler("toggle", &[])]).unwrap();
                        }
                    }
                    8 => {
                        if name != "exits" && name != "cuts" {
                            shown.session.step(&[Event::Handler("pick", &[Input::Int(row)])]).unwrap();
                        } else {
                            shown.session.step(&[Event::Handler("bump", &[Input::Int(row)])]).unwrap();
                        }
                    }
                    9 => {
                        let dark = round % 2 == 0;
                        shown.page.wear(Theme::standard(dark), &shown.session).unwrap();
                    }
                    10 => {
                        shown.calm = !shown.calm;
                    }
                    11 => {
                        shown.size.height = 420.0 + (round % 3) as f64 * 60.0;
                    }
                    12 if name != "exits" && name != "cuts" => _ = shown.session.step(&[Event::Handler("grow", &[Input::Int(round as i64 % 9)])]).unwrap(),
                    _ => {}
                }
                shown.draw(time);
            }
            assert_eq!(fresh.scene.kept_commands(), 0);
            assert_scenes_match(&kept.scene, &fresh.scene, &format!("{name} round {round} choice {choice}"));
            let ranges = kept.scene.kept_since(last.0);
            let expected = if kept.scene.turn() == last.0 { 0 } else { kept.scene.kept_commands() };
            let in_ranges: usize = ranges.iter().map(|range| range.count as usize).sum();
            assert!(in_ranges <= expected && (in_ranges > 0 || expected < 8), "{name} round {round}: {in_ranges} of {expected}");
            for (range, at) in ranges.iter().flat_map(|range| (0..range.count).map(move |at| (range, at))) {
                let [now, before] = [kept.scene.commands[(range.first + at) as usize], last.1[(range.before + at) as usize]];
                assert_eq!((now.element, now.instance), (before.element, before.instance));
                assert_eq!(std::mem::discriminant(&now.step), std::mem::discriminant(&before.step));
            }
            assert!(ranges.is_sorted_by(|a, b| a.first + a.count <= b.first));
            assert!(kept.scene.kept_since(kept.scene.turn().wrapping_sub(2)).is_empty());
            last = (kept.scene.turn(), kept.scene.commands.clone());
            total_kept += kept.scene.kept_commands();
            total_cmds += kept.scene.commands.len();
        }
        assert!(total_kept > 0, "{name}: expected kept commands > 0 (total_cmds={total_cmds})");
    }
}

#[test]
fn a_fixed_transform_is_skipped_while_another_row_animates() {
    let bytes = hex_bytes(include_str!("../../../tests/fixtures/display-effects.txt"));
    let (mut kept, mut fresh) = (Shown::open(&bytes, false), Shown::open(&bytes, true));
    for shown in [&mut kept, &mut fresh] {
        shown.draw(0.);
    }
    let turned = kept.scene.visited.iter().copied()
        .find(|e| kept.page.poses.get(e).is_some_and(|pose| pose.rotation != 0.)).unwrap();
    for tick in 1..=3 {
        for shown in [&mut kept, &mut fresh] {
            if tick == 3 {
                shown.session.step(&[Event::Handler("change", &[])]).unwrap();
            }
            shown.draw(tick as f64 * FRAME);
        }
        assert_scenes_match(&kept.scene, &fresh.scene, "fixed transform");
        assert!(fresh.scene.visited.contains(&turned));
        let visits = kept.scene.visited.iter().filter(|&&e| e == turned).count();
        assert_eq!(visits, usize::from(tick == 3), "tick {tick}");
    }
}

#[test]
fn a_kept_item_skips_its_condition_when_the_list_scrolls() {
    let bytes = hex_bytes(include_str!("../../../tests/fixtures/kept-walk.txt"));
    let [kept, fresh] = [false, true].map(|skip_keep| {
        let mut shown = Shown::open(&bytes, skip_keep);
        shown.size.height = 240.;
        shown.draw(0.);
        shown.wheel(6.);
        shown.draw(1.);
        shown.wheel(6.);
        shown.draw(1. + FRAME);
        shown
    });
    let groups = |shown: &Shown<'_>| shown.scene.visited.iter()
        .filter(|&&e| shown.page.layout.n(e).kind == Kind::Group).count();
    assert!(groups(&kept) < groups(&fresh), "{} of {} groups visited", groups(&kept), groups(&fresh));
}

#[test]
fn a_kept_item_matches_a_fresh_walk_after_its_condition_changes() {
    use crate::model::SlotId;

    let bytes = hex_bytes(include_str!("../../../tests/fixtures/kept-walk.txt"));
    let (mut kept, mut fresh) = (Shown::open(&bytes, false), Shown::open(&bytes, true));
    let mut reused = 0;
    for (tick, gone) in [None, None, Some(true), None, Some(false), None].into_iter().enumerate() {
        for shown in [&mut kept, &mut fresh] {
            shown.size.height = 240.;
            if let Some(value) = gone {
                shown.session.step(&[Event::Set(SlotId(2), Input::Bool(value))]).unwrap();
            }
            shown.wheel(6.);
            shown.draw(tick as f64);
        }
        assert_scenes_match(&kept.scene, &fresh.scene, &format!("item at {tick}"));
        reused += kept.scene.seen.iter().filter(|entry| {
            kept.page.layout.n(entry.element).kind == Kind::Group && !kept.scene.visited.contains(&entry.element)
        }).count();
    }
    assert!(reused > 0);
}

#[test]
fn rows_that_only_move_in_their_list_are_kept() {
    let bytes = hex_bytes(MOVES_PAGE);
    let (mut kept, mut fresh) = (Shown::open(&bytes, false), Shown::open(&bytes, true));
    for turn in 0..8 {
        for shown in [&mut kept, &mut fresh] {
            shown.page.set_native_loops(true);
            if turn > 3 {
                shown.session.step(&[Event::Handler("grow", &[Input::Int(turn % 2 - 1)])]).unwrap();
            }
            shown.draw(2. + turn as f64 * FRAME);
        }
        assert_scenes_match(&kept.scene, &fresh.scene, &format!("turn {turn}"));
        let (held, all) = (kept.scene.kept_commands(), kept.scene.commands.len());
        assert!(turn < 4 || held * 4 > all, "turn {turn}: {held} of {all}");
    }
}

#[test]
fn a_kept_line_without_a_dash_does_not_need_the_dash_of_another() {
    let page = concat!(
        "4c4f4f4d04000700066d61726b656407233030303066660a4d322035204c33382035086f726967696e616c072366663030303002",
        "676f0001010200020101000100010101000001071100050a0003500b000314140005021500030459000602030803040013000001",
        "000f000126010001010200020a0003500b0003140102110006500005037e00050414000505150003040a0003500b000314000200",
        "000104000003010003140a0003780b0003780203050601060000000700",
    );
    let bytes = hex_bytes(page);
    let [kept, fresh] = [false, true].map(|skip_keep| {
        let mut shown = Shown::open(&bytes, skip_keep);
        shown.draw(0.0);
        shown.session.step(&[Event::Handler("go", &[])]).unwrap();
        shown.draw(FRAME);
        shown.scene
    });
    assert!(kept.kept_commands() > 0 && kept.dashes.is_empty());
    assert_scenes_match(&kept, &fresh, "the dash is gone");
}

#[test]
fn delayed_path_replicas_match_slow_path_and_share_path_entry() {
    use crate::display::effects::{Effects, Replicas};
    use std::sync::Arc;

    let bytes = hex_bytes(include_str!("../../../tests/fixtures/display-effects.txt"));
    let make = || {
        let doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
        let mut session = Session::open(doc, Trust::App).unwrap();
        let mut page = PageLayout::default();
        let size = Size { width: 420.0, height: 420.0 };
        session.show(&mut page, &mut FractionalLines, size).unwrap();
        let count = session.instances().len();
        let elements: Vec<u32> = (0..count).filter_map(|i| page.element(i)).collect();
        let keys = elements
            .iter()
            .find_map(|&e| page.effects.get(&e)?.motions.as_ref()?.keyframes.clone())
            .unwrap();
        let child = *elements.iter().find(|&&e| page.layout.n(e).kind == Kind::Circle).unwrap();
        let root = page.root();
        let mut parent_fx = Effects::default();
        parent_fx.extra_mut().replicas = Some(Box::new(Replicas {
            count: 30,
            offset: [0.0, 0.0],
            rotation: 12.0,
            scale: 1.0,
            opacity_step: 0.0,
            delay: 0.025,
        }));
        let mut child_fx = Effects::default();
        child_fx.extra_mut().path = Some(Arc::from("M30 1A29 29 0 1 1 30 59A29 29 0 1 1 30 1"));
        child_fx.original_size = true;
        child_fx.extra_mut().line.get_or_insert_default().trim = Some([0.0, 0.0333]);
        child_fx.motions = Some(crate::display::motion::Motions {
            keyframes: Some(keys),
            ..Default::default()
        });
        page.layout.tree.set_children(root, &[child]);
        page.layout.tree.put(root, Frame { x: 0.0, y: 0.0, width: 60.0, height: 60.0 });
        page.layout.tree.put(child, Frame { x: 0.0, y: 0.0, width: 60.0, height: 60.0 });
        page.paints[child as usize].border = 2.0;
        page.effects.insert(root, Arc::new(parent_fx));
        page.effects.insert(child, Arc::new(child_fx));
        page.layout.tree.forget_reach(child);
        page.layout.tree.forget_reach(root);
        page
    };
    let mut fast_page = make();
    let mut slow_page = make();
    let mut fast = Scene::default();
    let mut slow = Scene::default();
    slow.skip_fast_replica = true;
    let size = Size { width: 420.0, height: 420.0 };
    for step in 0..30 {
        let t = step as f64 * FRAME;
        fast_page.scene_at(Stage::at(t), size, Grid::default(), &mut fast);
        slow_page.scene_at(Stage::at(t), size, Grid::default(), &mut slow);
        assert_scenes_match(&fast, &slow, &format!("replica step {step}"));
        assert_eq!(fast.paths.len(), 1);
        assert_eq!(slow.paths.len(), 30);
    }
}

#[test]
fn a_blur_touching_the_clip_has_no_ink_inside() {
    let clip = Frame { x: 0., y: 0., width: 40., height: 40. };
    let radius = 4.;
    let spread = 3. * radius;
    for scale in [1., 2.] {
        for pixels in [-1., 0., 1.] {
            let gap = spread + pixels / scale;
            for (x, y) in [(-16. - gap, 8.), (40. + gap, 8.), (8., -16. - gap), (8., 40. + gap)] {
                let room = Frame { x, y, width: 16., height: 16. };
                let reached = super::touches_margin(room, clip, spread);
                let inked = super::widened_clip(room, spread);
                assert_eq!(super::overlaps(inked, clip), !super::empty(super::crossing(inked, clip)));
                assert_eq!(reached, pixels <= 0.);
                assert_eq!(super::ink_outside_clip(inked, clip, spread, reached), pixels >= 0.);
            }
        }
    }
}
