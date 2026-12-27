use super::{
    batch::Target,
    drops::{
        DropContents, DropKinds, DropShield, DropShieldPlan, DropTargets, accepts, chain,
        is_shielded, lands,
    },
    hit::HitNode,
};
use crate::{
    identity::InstanceId,
    model::{Frame, NodeId, TableRange},
    session::Instance,
};

const OUTER: u32 = 0;
const INNER: u32 = 1;
const PLAIN: u32 = 2;
const LEAF: u32 = 3;
const TEXT: u32 = 4;
const OFF: u32 = 5;

fn id(index: u32) -> InstanceId {
    InstanceId(u64::from(index) + 100)
}

fn ids(indices: &[u32]) -> Vec<InstanceId> {
    indices.iter().map(|&index| id(index)).collect()
}

fn page() -> (Vec<HitNode>, Vec<Target>, Vec<Instance>) {
    let parents = [
        None,
        Some(OUTER),
        Some(INNER),
        Some(PLAIN),
        Some(INNER),
        Some(INNER),
    ];
    let nodes = parents
        .iter()
        .map(|&parent| HitNode {
            parent,
            ..HitNode::default()
        })
        .collect();
    let mut targets: Vec<_> = (0..6)
        .map(|index| Target {
            identity: id(index),
            ..Target::default()
        })
        .collect();
    targets[OUTER as usize].on_drop = true;
    targets[INNER as usize].on_drop_hover = true;
    targets[INNER as usize].drop_kinds = DropKinds::FILES | DropKinds::IMAGE;
    targets[TEXT as usize].on_drop = true;
    targets[TEXT as usize].drop_kinds = DropKinds::TEXT;
    targets[OFF as usize].on_drop = true;
    targets[OFF as usize].control.disabled = true;
    let nothing = TableRange { start: 0, count: 0 };
    let instances = parents
        .iter()
        .enumerate()
        .map(|(index, &parent)| Instance {
            identity: id(index as u32),
            row_key: None,
            row_index: None,
            node: NodeId(index as u32),
            kind: 0,
            parent,
            properties: nothing,
            locals: nothing,
        })
        .collect();
    (nodes, targets, instances)
}

#[test]
fn only_enabled_views_with_a_handler_for_the_content_take_a_drop() {
    let (_, targets, _) = page();
    let takers = |takes: fn(&Target, DropKinds) -> bool, kinds| {
        (0..6)
            .filter(|&index| takes(&targets[index as usize], kinds))
            .collect::<Vec<u32>>()
    };
    assert_eq!(takers(accepts, DropKinds::FILES), [OUTER, INNER]);
    assert_eq!(takers(accepts, DropKinds::TEXT), [OUTER, TEXT]);
    let both = DropKinds::IMAGE | DropKinds::TEXT;
    assert_eq!(takers(accepts, both), [OUTER, INNER, TEXT]);
    assert_eq!(takers(lands, both), [OUTER, TEXT]);
    assert_eq!(takers(accepts, DropKinds::NONE), []);
}

#[test]
fn the_chain_runs_from_the_outermost_target_and_skips_other_parents() {
    let (nodes, targets, _) = page();
    let chain = |from, kinds| chain(&nodes, &targets, from, kinds);
    assert_eq!(chain(Some(LEAF), DropKinds::FILES), ids(&[OUTER, INNER]));
    assert_eq!(chain(Some(TEXT), DropKinds::TEXT), ids(&[OUTER, TEXT]));
    assert_eq!(chain(None, DropKinds::ALL), []);
    assert_eq!(chain(Some(99), DropKinds::ALL), []);
}

#[test]
fn moving_leaves_the_innermost_target_first_and_enters_the_outermost_first() {
    let (_, _, instances) = page();
    let mut held = DropTargets::default();
    let mut go = |to: &[u32]| {
        let change = held.change(&ids(to), &instances);
        held.hold(ids(to));
        (change.left, change.entered)
    };
    assert_eq!(go(&[OUTER, INNER]), (vec![], vec![OUTER, INNER]));
    assert_eq!(go(&[OUTER, INNER]), (vec![], vec![]));
    assert_eq!(go(&[OUTER, TEXT]), (vec![INNER], vec![TEXT]));
    assert_eq!(go(&[]), (vec![TEXT, OUTER], vec![]));
    assert!(held.is_empty());
}

#[test]
fn a_removed_target_is_not_reported_but_holds_the_drag_until_the_next_move() {
    let (_, _, instances) = page();
    let mut held = DropTargets::default();
    held.hold(ids(&[OUTER, TEXT]));
    let change = held.change(&[], &instances[..TEXT as usize]);
    assert_eq!((change.left, change.entered), (vec![OUTER], vec![]));
    assert!(!held.is_empty());
    assert!(held.change(&ids(&[OUTER]), &instances[..1]).is_empty());
}

#[test]
fn contents_keep_their_files_and_set_their_kinds() {
    let all = DropContents::new(vec!["/a".into()], true, Some("hi".into()), "drag".into());
    assert_eq!(all.kinds, DropKinds::ALL);
    assert_eq!(
        all.kinds.names().collect::<Vec<_>>(),
        ["files", "image", "text"]
    );
    let empty_text = DropContents::new(Vec::new(), false, Some(String::new()), String::new());
    assert_eq!(empty_text.kinds, DropKinds::TEXT);
    let image = DropContents::new(Vec::new(), true, None, String::new());
    assert_eq!((image.kinds, image.text.as_str()), (DropKinds::IMAGE, ""));
    let nothing = DropContents::new(Vec::new(), false, None, String::new());
    assert!(nothing.kinds.is_empty());
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

const BOUNDS: Frame = Frame {
    x: 0.,
    y: 0.,
    width: 100.,
    height: 80.,
};

#[test]
fn the_shield_covers_every_drop_target_inside_the_view() {
    let mut plan = DropShieldPlan::default();
    assert_eq!(plan.shield(BOUNDS), None);
    plan.cover(frame(-10., 20., 50., 40.), DropKinds::FILES);
    let first = DropShield {
        area: frame(0., 20., 40., 40.),
        kinds: DropKinds::FILES,
    };
    assert_eq!(plan.shield(BOUNDS), Some(first));
    plan.cover(frame(60., 10., 10., 10.), DropKinds::TEXT);
    let both = DropShield {
        area: frame(0., 10., 70., 50.),
        kinds: DropKinds::FILES | DropKinds::TEXT,
    };
    assert_eq!(plan.shield(BOUNDS), Some(both));
}

#[test]
fn there_is_no_shield_for_targets_outside_the_view_or_without_a_size() {
    for covered in [
        frame(200., 0., 20., 20.),
        frame(100., 0., 20., 20.),
        frame(10., 10., 0., 20.),
        frame(10., 10., 20., 0.),
        frame(0., 80., 20., 20.),
    ] {
        let mut plan = DropShieldPlan::default();
        plan.cover(covered, DropKinds::FILES);
        assert_eq!(plan.shield(BOUNDS), None, "{covered:?}");
    }
    let mut turned = DropShieldPlan::default();
    turned.cover(frame(40., 50., -30., -20.), DropKinds::FILES);
    let area = turned.shield(BOUNDS).map(|shield| shield.area);
    assert_eq!(area, Some(frame(10., 30., 30., 20.)));
    let mut wide = DropShieldPlan::default();
    wide.cover(frame(-10., 0., 40., 100.), DropKinds::FILES);
    let area = wide.shield(frame(0.1, 0., -20., 100.)).unwrap().area;
    assert_eq!(area, frame(-10., 0., (0.1 - 20.) + 20. + 10., 100.));
}

#[test]
fn only_shown_enabled_drop_targets_need_the_shield() {
    let (mut nodes, targets, _) = page();
    let shielded = |nodes: &[HitNode], is_shown| {
        (0..6)
            .filter(|&at| is_shielded(&nodes[at], &targets[at], is_shown))
            .collect::<Vec<_>>()
    };
    let expected = [OUTER as usize, INNER as usize, TEXT as usize];
    assert_eq!(shielded(&nodes, true), expected);
    assert_eq!(shielded(&nodes, false), [0usize; 0]);
    nodes[INNER as usize].hidden = true;
    assert_eq!(shielded(&nodes, true), [OUTER as usize, TEXT as usize]);
}
