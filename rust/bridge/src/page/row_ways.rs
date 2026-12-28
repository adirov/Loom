use super::{frame::Writer, input::integer, library};
use loom_runtime::{identity::InstanceId, page::Page, session::Input};
use std::collections::HashMap;

#[derive(PartialEq, Eq, Hash)]
enum Place {
    Nth(u32),
    Key(Vec<u8>),
}

#[derive(Default)]
struct Stop {
    next: HashMap<(u32, Place), usize>,
    row: Option<InstanceId>,
}

pub(super) fn rows(page: &Page<'_>, ways: &[Input<'_>]) -> Option<Vec<Option<InstanceId>>> {
    let mut stops = vec![Stop::default()];
    let mut ends = Vec::with_capacity(ways.len());
    for &way in ways {
        let Input::List(steps) = way else { return None };
        if let &[Input::Int(slot)] = steps {
            ends.push(Err(InstanceId(slot as u64)));
            continue;
        }
        let mut at = 0;
        for step in steps.chunks(3) {
            let &[node, nth, key] = step else { return None };
            let place = if matches!(nth, Input::Int(-1)) {
                let mut bytes = Writer(Vec::new());
                library::input(&mut bytes, key)?;
                Place::Key(bytes.0)
            } else {
                Place::Nth(integer(nth)?)
            };
            let new = stops.len();
            at = *stops[at].next.entry((integer(node)?, place)).or_insert(new);
            if at == new {
                stops.push(Stop::default());
            }
        }
        ends.push(Ok(at));
    }
    let session = page.snapshot().ok()?.session;
    let mut reached = HashMap::from([(None, 0)]);
    let mut passed = HashMap::<_, u32>::new();
    for (at, item) in session.instances().iter().enumerate() {
        let Some(&stop) = reached.get(&item.parent) else { continue };
        let nth = passed.entry((item.parent, item.node.0)).or_default();
        let next = &stops[stop].next;
        let mut found = next.get(&(item.node.0, Place::Nth(*nth)));
        *nth += 1;
        if let (None, Some(key)) = (found, item.row_key) {
            let mut bytes = Writer(Vec::new());
            bytes.value(session.values(), key, 0)?;
            found = next.get(&(item.node.0, Place::Key(bytes.0)));
        }
        if let Some(&found) = found
            && stops[found].row.is_none()
        {
            stops[found].row = Some(item.identity);
            reached.insert(Some(at.try_into().ok()?), found);
        }
    }
    let live = |id| session.instances().iter().find(|item| item.identity == id).map(|item| item.identity);
    Some(ends.into_iter().map(|end| end.map_or_else(live, |end| stops[end].row)).collect())
}
