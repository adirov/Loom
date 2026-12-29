use super::{frame::Writer, input::integer, library};
use loom_runtime::{model::{Frame, SlotId}, page::Page, session::Input};
use std::collections::{HashMap, HashSet};

type Key = (u64, Vec<u8>);
type Source = (u32, Option<String>);
type Rows = HashMap<Key, Place>;

struct Place {
    instance: u32,
    identity: u64,
    start: f64,
    across: bool,
    clip: Frame,
}

fn visible(page: &Page<'_>, slot: u32, field: Option<&str>) -> Option<(Rows, Vec<u32>)> {
    let snapshot = page.snapshot().ok()?;
    let session = snapshot.session;
    let lists = session.bound_lists(SlotId(slot), field).ok()?;
    if !lists.iter().all(|&at| snapshot.layout.element(at as usize).is_some_and(|e| snapshot.layout.can_follow_row_moves(e))) { return None; }
    let mut rows = HashMap::new();
    for (at, row) in session.instances().iter().enumerate() {
        let Some(parent) = row.parent.filter(|p| lists.contains(p)) else { continue };
        let (Some(index), Some(key)) = (row.row_index, row.row_key) else { continue };
        let list = snapshot.layout.element(parent as usize)?;
        let Some(placed) = snapshot.layout.element(at) else { continue };
        let Some((start, _, clip, across)) = snapshot.layout.visible_row_motion(list, index as usize, placed) else { continue };
        let id = session.instances().get(parent as usize)?.identity.0;
        let mut encoded = Writer(Vec::new());
        encoded.value(session.values(), key, 0)?;
        rows.insert((id, encoded.0), Place { instance: at.try_into().ok()?, identity: row.identity.0, start, across, clip });
    }
    Some((rows, lists))
}

#[derive(Default)]
pub(super) struct Moves {
    by_source: HashMap<Source, Captured>,
}

#[derive(Default)]
struct Captured {
    rows: Rows,
    moved: HashSet<Vec<u8>>,
    edges: HashMap<Key, f64>,
}

impl Moves {
    pub(super) fn capture(&mut self, page: &mut Page<'_>, slot: Input<'_>, field: Input<'_>, keys: &[Input<'_>], enters: bool, out: &mut Writer) -> Option<()> {
        let slot = integer(slot)?;
        let field = match field { Input::Null => None, Input::Text(name) => Some(name), _ => return None };
        let source = (slot, field.map(str::to_owned));
        if !self.by_source.contains_key(&source) {
            let (rows, lists) = visible(page, slot, field)?;
            for row in rows.values() { out.u32(row.instance)?; out.put(&row.identity.to_le_bytes())?; }
            page.begin_host_list_moves(&lists);
            self.by_source.insert(source.clone(), Captured { rows, ..Captured::default() });
        }
        let captured = self.by_source.get_mut(&source)?;
        let mut lists = Vec::new();
        if enters {
            let snapshot = page.snapshot().ok()?;
            for at in snapshot.session.bound_lists(SlotId(slot), field).ok()? {
                let id = snapshot.session.instances().get(at as usize)?.identity;
                let list = snapshot.layout.element(at as usize)?;
                if snapshot.layout.layout.tree.is_lazy(list) { lists.push((id, list)); }
            }
        }
        for &key in keys {
            let mut encoded = Writer(Vec::new());
            library::input(&mut encoded, key)?;
            if !captured.moved.insert(encoded.0.clone()) { continue; }
            for &(id, list) in &lists {
                let name = (id.0, encoded.0.clone());
                if captured.rows.contains_key(&name) { continue; }
                if let Ok(Some(index)) = page.with_session(|s| s.lazy_index_in(id, key, None))
                    && let Some(edge) = page.snapshot().ok()?.layout.row_entry_edge(list, index as usize)
                {
                    captured.edges.insert(name, edge);
                }
            }
        }
        Some(())
    }

    pub(super) fn present(&mut self, page: &mut Page<'_>, throughout: bool, offscreen: bool, out: &mut Writer) -> Option<()> {
        page.end_host_list_moves();
        for ((slot, field), Captured { rows: old, moved, edges }) in self.by_source.drain() {
            let (new, _) = visible(page, slot, field.as_deref())?;
            let mut keys: Vec<_> = old.keys().chain(new.keys().filter(|key| !old.contains_key(*key))).collect();
            keys.sort_unstable_by_key(|key| old.get(*key).or_else(|| new.get(*key)).map(|place| place.instance));
            for key in keys {
                let before = old.get(key);
                let after = new.get(key);
                let origin = before.map(|p| p.start).or_else(|| edges.get(key).copied());
                let shift = origin.zip(after).map_or(0., |(start, b)| start - b.start);
                let explicit = moved.contains(&key.1);
                let travels = explicit && (before.is_none() || after.is_none() || shift.abs() > 0.001);
                let fade = travels && (throughout || offscreen && (before.is_none() || after.is_none()));
                let slide = !fade && shift.abs() > 0.001;
                let lift = explicit && after.is_some() && !throughout;
                if !fade && !slide && !lift { continue; }
                let flags = u8::from(fade && before.is_some()) | (u8::from(fade && after.is_some()) << 1) | (u8::from(slide) << 2) | (u8::from(lift) << 3);
                out.byte(flags | (u8::from(after.is_some_and(|p| p.across)) << 4))?;
                out.put(&before.map_or(u64::MAX, |p| p.identity).to_le_bytes())?;
                out.u32(after.map_or(u32::MAX, |p| p.instance))?;
                let clip = before.or(after)?.clip;
                out.floats(&[shift, clip.x, clip.y, clip.width, clip.height])?;
            }
        }
        Some(())
    }
}
