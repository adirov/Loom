use super::{CAPTURE, Node, Style, Tree, tree::Place};
use loom_runtime::{layout::tree::Kind, model::Frame, page::effects::Running};

const MOUNT: u64 = 1 << 55;
const MEDIA: u32 = 11;

pub(super) fn mount(
    running: &[Running],
    now: f64,
    resource: u64,
    shield: Option<Frame>,
    tree: &mut Tree,
    reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
    shielded: &std::cell::Cell<bool>,
) -> Option<()> {
    let mut owner = tree.nodes.iter().position(|(id, _)| *id == super::UPPER_ROOT)?;
    if let Some(canvas) = shield.filter(|_| !running.is_empty()) {
        let (place, id) = reserve(MOUNT, CAPTURE)?;
        let mut style = Style { kind: CAPTURE, ..Style::default() };
        style.rect(canvas);
        tree.nodes.get_mut(owner)?.1.children.push(id);
        owner = tree.nodes.len();
        tree.add(id, Node { identity: MOUNT, style, ..Node::default() }, place);
        shielded.set(true);
    }
    for effect in running.iter().filter(|effect| effect.number != 0) {
        let identity = MOUNT | effect.number & (MOUNT - 1);
        let (place, id) = reserve(identity, MEDIA)?;
        let mut style = Style { kind: MEDIA, flags: Kind::Media as u32, ..Style::default() };
        style.rect(effect.frame_at(now));
        tree.nodes.get_mut(owner)?.1.children.push(id);
        let instance = crate::page::host::effect_instance(effect.number);
        tree.add(id, Node { style, name: effect.name.clone(), resource, identity, instance, ..Node::default() }, place);
    }
    shielded.set(false);
    Some(())
}

#[cfg(test)]
pub(crate) fn mounted(handle: u64) -> Vec<(u32, String, [f64; 4], bool)> {
    let state = crate::find::<std::sync::Mutex<super::Presenter>>(handle).unwrap();
    let state = state.lock().unwrap();
    let nodes = &state.previous.nodes;
    let shield = nodes.iter().find(|(_, node)| node.identity == MOUNT && node.style.kind == CAPTURE);
    let upper = &nodes.iter().find(|(id, _)| *id == super::UPPER_ROOT).unwrap().1;
    nodes
        .iter()
        .filter(|(_, node)| node.identity & MOUNT != 0 && node.style.kind == MEDIA)
        .map(|(id, node)| {
            let is_shielded = shield.is_some_and(|(shield, node)| upper.children.contains(shield) && node.children.contains(id));
            assert!(is_shielded || upper.children.contains(id));
            (node.instance, node.name.clone(), node.style.frame, is_shielded)
        })
        .collect()
}
