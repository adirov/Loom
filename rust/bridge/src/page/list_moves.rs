use super::{frame::Writer, input::integer, library};
use loom_runtime::{model::{Frame, SlotId}, page::Page, session::Input};
use std::collections::{HashMap, HashSet};

type Key = (u64, Vec<u8>);
type Source = (u32, Option<String>);
type Rows = HashMap<Key, Place>;

struct Place {
    instance: u32,
    identity: u64,
    top: f64,
    offset: f64,
    clip: Frame,
}

fn visible(page: &Page<'_>, slot: u32, field: Option<&str>) -> Option<Rows> {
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
        let Some((top, offset, clip)) = snapshot.layout.visible_row_place(list, index as usize, placed) else { continue };
        let id = session.instances().get(parent as usize)?.identity.0;
        let mut encoded = Writer(Vec::new());
        encoded.value(session.values(), key, 0)?;
        rows.insert((id, encoded.0), Place { instance: at.try_into().ok()?, identity: row.identity.0, top, offset, clip });
    }
    Some(rows)
}

#[derive(Default)]
pub(super) struct Moves {
    by_source: HashMap<Source, (Rows, HashSet<Vec<u8>>)>,
}

impl Moves {
    pub(super) fn capture(&mut self, page: &Page<'_>, slot: Input<'_>, field: Input<'_>, keys: &[Input<'_>], out: &mut Writer) -> Option<()> {
        let slot = integer(slot)?;
        let field = match field { Input::Null => None, Input::Text(name) => Some(name), _ => return None };
        let source = (slot, field.map(str::to_owned));
        if !self.by_source.contains_key(&source) {
            let rows = visible(page, slot, field)?;
            for row in rows.values() { out.u32(row.instance)?; out.put(&row.identity.to_le_bytes())?; }
            self.by_source.insert(source.clone(), (rows, HashSet::new()));
        }
        let (_, moved) = self.by_source.get_mut(&source)?;
        for &key in keys {
            let mut encoded = Writer(Vec::new());
            library::input(&mut encoded, key)?;
            moved.insert(encoded.0);
        }
        Some(())
    }

    pub(super) fn present(&mut self, page: &Page<'_>, throughout: bool, out: &mut Writer) -> Option<()> {
        for ((slot, field), (old, moved)) in self.by_source.drain() {
            let new = visible(page, slot, field.as_deref())?;
            let offsets: HashMap<_, _> = new.iter().map(|((list, _), place)| (*list, place.offset)).collect();
            let mut keys: Vec<_> = old.keys().chain(new.keys().filter(|key| !old.contains_key(*key))).collect();
            keys.sort_unstable_by_key(|key| old.get(*key).or_else(|| new.get(*key)).map(|place| place.instance));
            for key in keys {
                let before = old.get(key);
                let after = new.get(key);
                let shift = before.zip(after).map_or(0., |(a, b)| a.top - b.top);
                let explicit = moved.contains(&key.1);
                let travels = explicit && (before.is_none() || after.is_none() || shift.abs() > 0.001);
                let fade = travels && (throughout || before.is_none() || after.is_none());
                let slide = !fade && shift.abs() > 0.001;
                let lift = explicit && after.is_some() && !throughout;
                if !fade && !slide && !lift { continue; }
                let flags = u8::from(fade && before.is_some()) | (u8::from(fade && after.is_some()) << 1) | (u8::from(slide) << 2) | (u8::from(lift) << 3);
                out.byte(flags)?;
                out.put(&before.map_or(u64::MAX, |p| p.identity).to_le_bytes())?;
                out.u32(after.map_or(u32::MAX, |p| p.instance))?;
                let adjust = before.map_or(0., |p| p.offset - offsets.get(&key.0).copied().unwrap_or(p.offset));
                let clip = before.or(after)?.clip;
                out.floats(&[shift, adjust, clip.x, clip.y, clip.width, clip.height])?;
            }
        }
        Some(())
    }
}
