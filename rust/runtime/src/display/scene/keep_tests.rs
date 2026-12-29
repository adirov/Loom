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
    grid: Grid,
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
        Self { page, session, scene, size: Size { width: 420.0, height: 480.0 }, grid: Grid::default(), calm: false }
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
        self.page.scene_at(stage, self.size, self.grid, &mut self.scene);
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
fn replay_of_a_complete_scene_reuses_each_retained_row_once() {
    let bytes = hex_bytes(MOVES_PAGE);
    let (mut kept, mut fresh) = (Shown::open(&bytes, false), Shown::open(&bytes, true));
    for shown in [&mut kept, &mut fresh] {
        shown.draw(0.);
        assert_eq!(shown.scene.replayed_rows, 0);
        shown.scene.repeat_rows();
    }
    let count = kept.scene.replayed_rows;
    assert!(count > 0);
    assert_eq!(fresh.scene.replayed_rows, 0);
    kept.scene.repeat_rows();
    assert_eq!(kept.scene.replayed_rows, count * 2);
    assert_scenes_match(&kept.scene, &fresh.scene, "whole frame");
}

#[test]
fn retained_mask_clips_follow_both_edges_and_expire_when_rows_move() {
    let bytes = hex_bytes(include_str!("../../../tests/fixtures/kept-walk.txt"));
    let mut shown = Shown::open(&bytes, false);
    shown.draw(0.);
    let page = &mut shown.page;
    let list = page.layout.tree.nodes.iter().position(|n| n.kind == Kind::ForEach && n.kids.len() >= 4).unwrap() as u32;
    let children = page.layout.tree.children(list);
    for (index, &child) in children.iter().enumerate() {
        let y = index as f32 * 20.;
        page.reaches[child as usize].sides = [0., y, 60., y + 16.];
    }
    let mut scene = Scene::default();
    scene.keeps = true;
    for top in [17., 18., 36., 37., 16., 17., -64., -62., 17.] {
        scene.turn_over(true);
        let range = scene.masked_window(page, list, top, top + 23.);
        assert_eq!(range, page.in_view(list, [0., top, 0., top + 23.]));
    }
    assert!(scene.replayed_rows > 0);
    let before = scene.replayed_rows;
    scene.turn_over(true);
    page.reaches[children[0] as usize].sides[3] = 18.;
    assert_eq!(scene.masked_window(page, list, 17., 40.), 0..3);
    assert_eq!(scene.replayed_rows, before);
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

const OFFSET_ROWS_PAGE: &str = concat!(
    "4c4f4f4d09002c00056974656d73067069636b656402647802647905676c696465067475726e6564067a6f6f6d656406736b",
    "657765640674696c746564046d6f7265066d61736b6564046461792005616e696d2003696e20046f75742005736b65772001",
    "790576616c756504617869730b7065727370656374697665026d2004636172640773757266616365046d7367200a746f704c",
    "656164696e670b6e756d657269635465787406616363656e74086475726174696f6e076f7061636974790672657065617405",
    "626c61636b07636f6e74656e740570686f746f08696e66696e6974790a6261636b67726f756e6405736869667405736c6964",
    "65047370696e047a6f6f6d04736b65770474696c740462756d70047665696c01031c1d1e000b010630030003020304030603",
    "08030a030c030e03100312031403160318031a031c031e03200322032403260328032a032c032e0330033203340336033803",
    "3a033c033e03400342034403460348034a034c034e03500352035403560358035a035c035e02030103031404030805030006",
    "03000703000803000903000a03000b01001d0101000102000300050c02000a020101040300050d02000a020300050e02000a",
    "02010105070106000302060508060004000000000000f43f07070003020300050f02000a020300051002000a020d01070003",
    "020605080c0003020003000004000000000000d03f0003020003000003000b06070d0000040108000511000390030c031213",
    "140801010200060508060109070702000a010300051502000a0205010a080400032007050003300902000003040604000300",
    "0605080800051607090005170701010200060508060102070700031407010102000605080601030707000308030005180200",
    "0a0209010102000605080801020003100600070900032409010102000605080801030003080600070900031005020000030c",
    "060400030a060505020000030c0604000308060505020000030c060400030606050502000003180604000300060501020101",
    "0202030109000302060002010a0500080300010100021900031a01000401010005010100060101000701010008010100091b",
    "01000a1c2d110006110005160a000398020b00032c130003102c0003182d000304000300030001022c0003282d0003080002",
    "0004020005190a000388040b0003388800020200011300000102110007110005160a0003e8020b000338130003102c01032d",
    "0003082b00049a9999999999c93f000300030001042c0003202d00031000020003020005190a000388040b00034c02040513",
    "00000106030001000105000100022c0003082d00030401080100022f01062e01070109030001000108000100022f01062e01",
    "07010b0100022c0003a0012d000308010c030001000109000100042c0003c0022d00030854010a4e010b010e020003020005",
    "190a000388040b00034c030a0d0f1300000110110006110005170a0003b8030b00033c130003102c0003102d000308000300",
    "0500010c9500051a2b00049a9999999999c93f2c00031c2d000310001100061100051b0a00031c0b00031c48000800049a99",
    "99999999e93f0603030204333333333333d33f0302022c0003a0012d0003140003000100010d000100000115120003110005",
    "1f0a010e0b0003200002000161000201170200034f0005202c0003dc012d0003100216180400061d0005210a00031c0b0003",
    "1c0204022c0003d4022d00031400020003020005190a000388040b00034c05121314191a130000011b11000611010f0a0003",
    "b8030b00033c130003142c01102d0111000300030001122c01132d0114001100061100051b0a0003380b000320130003102c",
    "0003fc022d00031400020003020005190a000388040b00034c031d1e1f13000001200f0001260115021c2113000001220f00",
    "0126011602112313000001240f000126011702072513000001260f000126011802032710000227010028010101280d000101",
    "00030001290c00020d0005220f000522012a0000020100030011000523012b2c082403002501012601022701032801042901",
    "052a00062b000700070000",
);

#[test]
fn offset_rows_are_kept_while_scrolling_and_match_fresh() {
    let bytes = hex_bytes(OFFSET_ROWS_PAGE);
    for (density, whole, frac) in [(1.0, 40.0, 13.3), (1.25, 40.0, 1.0), (1.5, 40.0, 1.0)] {
        let mut kept = Shown::open(&bytes, false);
        let mut fresh = Shown::open(&bytes, true);
        let grid = Grid { factor: 1.0, backing: density };
        for shown in [&mut kept, &mut fresh] {
            shown.grid = grid;
            shown.page.set_native_loops(true);
            shown.draw(0.0);
        }
        let mut time = 0.0;
        let mut kept_on_whole = 0usize;
        let mut cmds_on_whole = 0usize;
        for step in 0..6 {
            time += FRAME;
            let dy = if step % 2 == 0 { whole } else { -whole * 0.5 };
            for shown in [&mut kept, &mut fresh] {
                shown.wheel(dy);
                shown.draw(time);
            }
            assert_eq!(fresh.scene.kept_commands(), 0);
            assert_scenes_match(&kept.scene, &fresh.scene, &format!("density {density} whole {step}"));
            kept_on_whole += kept.scene.kept_commands();
            cmds_on_whole += kept.scene.commands.len();
        }
        assert!(
            kept_on_whole * 3 > cmds_on_whole,
            "density {density}: expected >33% kept on offset scroll, got {kept_on_whole} of {cmds_on_whole}"
        );
        time += FRAME;
        for shown in [&mut kept, &mut fresh] {
            shown.wheel(frac);
            shown.draw(time);
        }
        assert_scenes_match(&kept.scene, &fresh.scene, &format!("density {density} frac"));
    }

    let mut kept = Shown::open(&bytes, false);
    let mut fresh = Shown::open(&bytes, true);
    for shown in [&mut kept, &mut fresh] {
        shown.page.set_native_loops(true);
        shown.draw(0.0);
    }
    let mut time = 0.0;
    let steps: Vec<(&str, f64, Option<(&str, Vec<Input<'static>>)>, Option<bool>)> = vec![
        ("scroll-base", 60.0, None, None),
        ("set-offset", 20.0, Some(("shift", vec![Input::Int(2), Input::Int(28), Input::Int(9)])), None),
        ("after-set", 20.0, None, None),
        ("anim-start", 20.0, Some(("slide", vec![Input::Int(24)])), None),
        ("anim-mid", 20.0, None, None),
        ("anim-end", 20.0, None, None),
        ("rotate-on", 0.0, Some(("spin", vec![Input::Int(12)])), None),
        ("rotate-scroll", 20.0, None, None),
        ("scale-on", 0.0, Some(("zoom", vec![Input::Int(1)])), None),
        ("scale-scroll", 20.0, None, None),
        ("skew-on", 0.0, Some(("skew", vec![Input::Int(1)])), None),
        ("skew-scroll", 20.0, None, None),
        ("tilt-on", 0.0, Some(("tilt", vec![Input::Int(25)])), None),
        ("tilt-scroll", 20.0, None, None),
        ("clear-tilt", 0.0, Some(("tilt", vec![Input::Int(0)])), None),
        ("clear-skew", 0.0, Some(("skew", vec![Input::Int(0)])), None),
        ("clear-zoom", 0.0, Some(("zoom", vec![Input::Int(0)])), None),
        ("clear-spin", 0.0, Some(("spin", vec![Input::Int(0)])), None),
        ("swap-and-scroll", 20.0, Some(("bump", vec![])), None),
        ("mask-and-scroll", 20.0, Some(("veil", vec![])), None),
        ("rtl-on", 0.0, None, Some(true)),
        ("rtl-scroll", 20.0, None, None),
        ("ltr-restore", 0.0, None, Some(false)),
        ("ltr-scroll", 20.0, None, None),
    ];
    for (label, dy, event, rtl) in steps {
        time += if label == "anim-end" { 0.5 } else { FRAME };
        for shown in [&mut kept, &mut fresh] {
            if let Some(is_rtl) = rtl {
                shown.page.layout.right_to_left = is_rtl;
            }
            if let Some((name, ref args)) = event {
                shown.session.step(&[Event::Handler(name, args)]).unwrap();
            }
            if dy != 0.0 {
                shown.wheel(dy);
            }
            shown.draw(time);
        }
        assert_scenes_match(&kept.scene, &fresh.scene, label);
        if label == "rotate-scroll" || label == "scale-scroll" {
            let distorted: Vec<u32> = fresh
                .scene
                .visited
                .iter()
                .copied()
                .filter(|&e| {
                    fresh
                        .page
                        .poses
                        .get(&e)
                        .is_some_and(|p| p.rotation != 0.0 || p.scale != [1.0; 3])
                })
                .collect();
            assert!(!distorted.is_empty(), "{label}: expected distorted elements");
            for e in distorted {
                assert!(kept.scene.visited.contains(&e), "{label}: distorted element {e} must not be kept");
            }
        }
        if label == "rtl-scroll" {
            let flipped: Vec<u32> = fresh
                .scene
                .visited
                .iter()
                .copied()
                .filter(|&e| fresh.page.poses.get(&e).is_some_and(|p| p.flips))
                .collect();
            assert!(!flipped.is_empty(), "rtl-scroll: expected flipped elements");
            for e in flipped {
                assert!(kept.scene.visited.contains(&e), "rtl-scroll: flipped element {e} must not be kept");
            }
        }
    }
}

#[test]
fn random_offset_scrolls_and_updates_match_fresh() {
    let bytes = hex_bytes(OFFSET_ROWS_PAGE);
    let mut kept = Shown::open(&bytes, false);
    let mut fresh = Shown::open(&bytes, true);
    let densities = [1.0, 1.25, 1.5, 2.0];
    let whole_deltas = [120.0, -80.0, 40.0, -40.0, 20.0, -20.0, 12.0, -12.0];
    let frac_deltas = [37.3, -51.7, 1.0, -1.0, 0.8, -13.3, 24.9, -19.1];
    let mut time = 0.0;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |limit: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % limit
    };
    let mut last = (0u64, Vec::new());
    let mut scroll_kept = 0usize;
    let mut scroll_cmds = 0usize;
    for round in 0..2000 {
        time += FRAME;
        let choice = next(20);
        let arg0 = next(48) as i64;
        let arg1 = (next(30) as i64) - 10;
        let arg2 = (next(16) as i64) - 4;
        let density_pick = densities[next(densities.len() as u64) as usize];
        let is_whole_scroll = choice < 8;
        for shown in [&mut kept, &mut fresh] {
            match choice {
                0..=7 => shown.wheel(whole_deltas[choice as usize]),
                8..=11 => shown.wheel(frac_deltas[(choice - 8) as usize + (round % 2) * 4]),
                12 => {
                    shown.session.step(&[Event::Handler("shift", &[Input::Int(arg0), Input::Int(arg1), Input::Int(arg2)])]).unwrap();
                    if round % 2 == 0 {
                        shown.wheel(whole_deltas[round % whole_deltas.len()]);
                    }
                }
                13 => {
                    shown.session.step(&[Event::Handler("slide", &[Input::Int((round % 5) as i64 * 8)])]).unwrap();
                }
                14 => {
                    let angle = if round % 3 == 0 { 12 } else { 0 };
                    shown.session.step(&[Event::Handler("spin", &[Input::Int(angle)])]).unwrap();
                }
                15 => {
                    let zoom = i64::from(round % 3 == 0);
                    shown.session.step(&[Event::Handler("zoom", &[Input::Int(zoom)])]).unwrap();
                }
                16 => {
                    shown.session.step(&[Event::Handler("bump", &[])]).unwrap();
                }
                17 => {
                    shown.session.step(&[Event::Handler("veil", &[])]).unwrap();
                }
                18 => {
                    shown.grid = Grid { factor: 1.0, backing: density_pick };
                }
                _ => {
                    match round % 4 {
                        0 => shown.page.wear(Theme::standard(round % 8 == 0), &shown.session).unwrap(),
                        1 => shown.page.set_native_loops(round % 8 == 1),
                        2 => shown.size.height = 420.0 + (round % 3) as f64 * 60.0,
                        _ => shown.page.layout.right_to_left = round % 8 == 3,
                    }
                }
            }
            shown.draw(time);
        }
        assert_eq!(fresh.scene.kept_commands(), 0);
        assert_scenes_match(&kept.scene, &fresh.scene, &format!("offset round {round} choice {choice}"));
        let ranges = kept.scene.kept_since(last.0);
        for (range, at) in ranges.iter().flat_map(|range| (0..range.count).map(move |at| (range, at))) {
            let [now, before] = [kept.scene.commands[(range.first + at) as usize], last.1[(range.before + at) as usize]];
            assert_eq!((now.element, now.instance), (before.element, before.instance));
            assert_eq!(std::mem::discriminant(&now.step), std::mem::discriminant(&before.step));
        }
        assert!(ranges.is_sorted_by(|a, b| a.first + a.count <= b.first));
        last = (kept.scene.turn(), kept.scene.commands.clone());
        if is_whole_scroll {
            scroll_kept += kept.scene.kept_commands();
            scroll_cmds += kept.scene.commands.len();
        }
    }
    assert!(
        scroll_kept * 4 > scroll_cmds,
        "expected >25% kept across 2000 random offset steps, got {scroll_kept} of {scroll_cmds}"
    );
}
