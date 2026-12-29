use super::{
    page::{PageLayout, fingerprint},
    tree::{Kind, NIL},
};
use crate::{
    hashing::Map,
    identity::InstanceId,
    model::Value,
    session::{Event, Input, Session},
    values::{Result, Values},
};

const LOAD_MORE: u16 = 217;
const THRESHOLD: f64 = 1500.;

#[derive(Default)]
struct Gate {
    in_flight: Option<Vec<u64>>,
    saw_loading: bool,
}

struct Offer {
    id: Option<String>,
    threshold: f64,
    has_more: bool,
    loading: bool,
    token: u64,
}

struct Group {
    id: Option<String>,
    threshold: f64,
    has_more: bool,
    loading: bool,
    tokens: Vec<u64>,
    changed: bool,
}

struct Scroll {
    id: InstanceId,
    gate: Gate,
}

struct Target {
    id: InstanceId,
    scroll: InstanceId,
    token: Option<u64>,
}

#[derive(Default)]
pub(crate) struct LoadMore {
    used: Option<bool>,
    seen: Option<[u64; 5]>,
    source_shape: Option<[u64; 3]>,
    indices: Vec<usize>,
    gates: Map<String, Gate>,
    scrolls: Vec<Scroll>,
    targets: Vec<Target>,
    asked: Vec<String>,
}

fn distinct(tokens: &[u64]) -> Vec<u64> {
    let mut seen = Vec::new();
    for token in tokens {
        if !seen.contains(token) {
            seen.push(*token);
        }
    }
    seen
}

impl Gate {
    fn fires(&mut self, group: &Group, remaining: f64) -> bool {
        if group.changed {
            self.in_flight = None;
        } else if !group.loading && !self.saw_loading && let Some(before) = &mut self.in_flight {
            if *before == group.tokens {
                return false;
            }
            if distinct(before) == distinct(&group.tokens) {
                before.clone_from(&group.tokens);
                return false;
            }
        }
        if group.loading {
            self.saw_loading = true;
            return false;
        }
        if std::mem::take(&mut self.saw_loading) || self.in_flight.as_ref() != Some(&group.tokens) {
            self.in_flight = None;
        }
        if self.in_flight.is_some() || !group.has_more || remaining > group.threshold {
            return false;
        }
        self.in_flight = Some(group.tokens.clone());
        true
    }
}

impl Offer {
    fn read(values: Values<'_>, value: Value) -> Result<Option<Self>> {
        let Value::Record(id) = value else { return Ok(None) };
        let (keys, items) = values.record(id)?;
        let mut offer = Self { id: None, threshold: THRESHOLD, has_more: true, loading: false, token: fingerprint(values, Value::Null)? };
        for (&key, &item) in keys.iter().zip(items) {
            match values.string(key)? {
                "enabled" if !values.truth(item)? => return Ok(None),
                "id" => {
                    if let Value::String(text) = item {
                        offer.id = Some(values.string(text)?.to_owned());
                    }
                }
                "threshold" => offer.threshold = values.double(item).unwrap_or(THRESHOLD),
                "hasMore" => offer.has_more = values.truth(item)?,
                "loading" => offer.loading = values.truth(item)?,
                "token" => offer.token = fingerprint(values, item)?,
                _ => {}
            }
        }
        Ok(Some(offer))
    }
}

impl LoadMore {
    fn settle(&mut self, found: Vec<(InstanceId, InstanceId)>) {
        let mut previous: Vec<Option<Scroll>> = std::mem::take(&mut self.scrolls).into_iter().map(Some).collect();
        let mut used: Vec<InstanceId> = Vec::new();
        for (_, scroll) in &found {
            if !used.contains(scroll) {
                used.push(*scroll);
            }
        }
        for (index, &id) in used.iter().enumerate() {
            let kept = previous.iter().position(|old| old.as_ref().is_some_and(|old| old.id == id));
            let gone = previous.get(index).and_then(Option::as_ref).is_some_and(|old| !used.contains(&old.id));
            let from = kept.or(gone.then_some(index));
            let gate = from.and_then(|at| previous[at].take()).map(|old| old.gate).unwrap_or_default();
            self.scrolls.push(Scroll { id, gate });
        }
        let known = std::mem::take(&mut self.targets);
        self.targets.extend(found.into_iter().map(|(id, scroll)| {
            let token = known.iter().find(|old| old.id == id && old.scroll == scroll).and_then(|old| old.token);
            Target { id, scroll, token }
        }));
    }
}

impl PageLayout {
    pub fn asks_for_more(&self) -> bool {
        !self.load_more.asked.is_empty()
    }

    pub fn take_more_requests(&mut self) -> Vec<String> {
        std::mem::take(&mut self.load_more.asked)
    }

    fn loading_scroll(&self, element: u32) -> Option<u32> {
        let tree = &self.layout.tree;
        let along = matches!(tree.n(element).kind, Kind::HScroll | Kind::HList | Kind::HStack);
        let (mut at, mut nearest) = (element, None);
        while at != NIL {
            let kind = tree.n(at).kind;
            if kind == Kind::Scroll && !along {
                return Some(at);
            }
            if matches!(kind, Kind::Scroll | Kind::HScroll) && !tree.is_pager(at) && nearest.is_none() {
                nearest = Some(at);
            }
            at = tree.n(at).parent;
        }
        nearest
    }

    fn remaining(&self, scroll: u32) -> f64 {
        let tree = &self.layout.tree;
        let (frame, content, offset) = (tree.n(scroll).frame, tree.content(scroll), tree.offset(scroll));
        if tree.n(scroll).kind == Kind::HScroll {
            let leads = tree.n(scroll).has(super::tree::bit::RTL) && !tree.is_pager(scroll);
            let shown = if leads { (content.width - frame.width).max(0.) - offset.x } else { offset.x };
            return content.width - shown - frame.width;
        }
        content.height - tree.scroll(scroll).map_or(0., |state| state.inset_bottom) - offset.y - frame.height
    }

    pub fn look_for_more(&mut self, session: &Session<'_>) -> Result<()> {
        let document = session.document();
        let used = *self.load_more.used.get_or_insert_with(|| {
            document.tree.properties.iter().any(|property| property.key == LOAD_MORE)
                && document.handlers.iter().any(|handler| document.constants.string(handler.name) == Some("loadMore"))
        });
        if !used {
            return Ok(());
        }
        self.track_more_requests(session)
    }

    pub(crate) fn track_more_requests(&mut self, session: &Session<'_>) -> Result<()> {
        let stamp = Some(self.stamp());
        if std::mem::replace(&mut self.load_more.seen, stamp) == stamp {
            return Ok(());
        }
        let shape = Some(self.shape());
        let source = |index: usize| {
            let properties = session.instances()[index].properties.slice(session.properties()).unwrap_or_default();
            properties.iter().rev().find(|p| p.key == LOAD_MORE).map(|p| p.value)
        };
        if self.load_more.source_shape != shape {
            self.load_more.indices.clear();
            self.load_more.indices.extend((0..session.instances().len()).filter(|&i| source(i).is_some()));
            self.load_more.source_shape = shape;
        }
        let mut found = Vec::new();
        let mut offers = Vec::new();
        for &index in &self.load_more.indices {
            let Some(value) = source(index).filter(|v| *v != Value::Null) else { continue };
            let Some(element) = self.element(index) else { continue };
            let Some(scroll) = self.loading_scroll(element) else { continue };
            let node = session.instances()[index].identity;
            let id = self.identity(scroll);
            let offer = Offer::read(session.values(), value)?;
            if self.load_more.indices.len() == 1 && let Some(offer) = &offer
                && offer.id.is_none() && !offer.loading
                && let [target] = self.load_more.targets.as_slice()
                && target.id == node && target.scroll == id && target.token == Some(offer.token)
                && let [source] = self.load_more.scrolls.as_slice()
                && source.id == id && source.gate.in_flight.is_none() && !source.gate.saw_loading
                && self.remaining(scroll) > offer.threshold
            {
                return Ok(());
            }
            found.push((node, id));
            offers.push((element, scroll, offer));
        }
        let mut tracker = std::mem::take(&mut self.load_more);
        if !found.iter().copied().eq(tracker.targets.iter().map(|target| (target.id, target.scroll))) {
            tracker.settle(found);
        }
        for scroll in &mut tracker.scrolls {
            let mut groups: Vec<Group> = Vec::new();
            let mut remaining = None;
            for (target, (element, place, offer)) in tracker.targets.iter_mut().zip(&mut offers) {
                if target.scroll != scroll.id {
                    continue;
                }
                let Some(offer) = offer.take() else {
                    target.token = None;
                    continue;
                };
                remaining.get_or_insert_with(|| (*place, self.remaining(*place)));
                let hidden = self.is_left_out(*element, true) || self.layout.tree.hidden_page(*element).is_some();
                let has_more = offer.has_more && !hidden;
                let known = target.token.filter(|_| hidden);
                let token = known.unwrap_or(offer.token);
                let changed = target.token.is_some_and(|old| old != token);
                target.token = Some(token);
                if let Some(group) = groups.iter_mut().find(|group| group.id == offer.id) {
                    let threshold = if group.has_more { group.threshold } else { 0. };
                    group.threshold = threshold.max(if has_more { offer.threshold } else { 0. });
                    group.has_more |= has_more;
                    group.loading |= offer.loading;
                    group.changed |= changed;
                    group.tokens.push(token);
                } else {
                    let (id, threshold, loading) = (offer.id, offer.threshold, offer.loading);
                    groups.push(Group { id, threshold, has_more, loading, tokens: vec![token], changed });
                }
            }
            let Some((place, remaining)) = remaining else { continue };
            for group in groups {
                let gate = match &group.id {
                    Some(id) => tracker.gates.entry(id.clone()).or_default(),
                    None => &mut scroll.gate,
                };
                if gate.fires(&group, remaining) {
                    if self.layout.tree.n(place).kind == Kind::Scroll {
                        let state = self.layout.tree.own_scroll(place);
                        state.loading_at_end = state.elastic && remaining < -state.inset_bottom;
                    }
                    tracker.asked.push(group.id.unwrap_or_else(|| "list".to_owned()));
                }
            }
        }
        self.load_more = tracker;
        Ok(())
    }
}

impl Session<'_> {
    pub fn step_with_more(&mut self, layout: &mut PageLayout, events: &[Event<'_>]) -> Result<()> {
        let asked = layout.take_more_requests();
        if asked.is_empty() {
            return self.step(events);
        }
        let ids: Vec<_> = asked.iter().map(|id| [Input::Text(id)]).collect();
        let requests = ids.iter().map(|id| Event::Handler("loadMore", id));
        let all: Vec<_> = requests.chain(events.iter().cloned()).collect();
        self.step(&all)
    }
}
