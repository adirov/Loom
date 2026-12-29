use super::page::{Bound, PageLayout};
use super::tree::{Kind, NIL};
use super::window::leading_offset;
use crate::identity::InstanceId;
use crate::model::{SlotId, Value};
use crate::session::{EvaluatedProperty, Event, Input, Kept, Session};
use crate::values::{Error, Result};
use std::collections::HashMap;
use std::ops::Range;

const SCROLL_BINDING: u16 = 228;
const GEOMETRY_BINDING: u16 = 229;
const ON_CHANGE: u16 = 36;
const FIELDS: usize = 10;
const SCROLL_NAMES: [&str; FIELDS] = [
    "contentHeight",
    "contentWidth",
    "fromBottom",
    "fromTrailing",
    "height",
    "rootX",
    "rootY",
    "width",
    "x",
    "y",
];
const PLAIN: [usize; 4] = [4, 5, 6, 7];

pub(super) struct Target {
    identity: InstanceId,
    element: u32,
    scroll: Option<SlotId>,
    geometry: Option<SlotId>,
    published: Option<[f64; FIELDS]>,
    previous: Option<[f64; FIELDS]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Measured {
    Position(f64),
    Frame([f64; FIELDS], bool),
}

pub(super) struct Report {
    element: u32,
    writes: [Option<(SlotId, Measured)>; 2],
    argument: Measured,
}

fn holds(session: &Session<'_>, reports: &[Report], slot: SlotId, measured: Measured) -> bool {
    let sent = reports.iter().rev().flat_map(|report| report.writes.iter().rev().flatten());
    if let Some((_, last)) = sent.into_iter().find(|write| write.0 == slot) {
        return *last == measured;
    }
    let same = |old: Value, new: Input<'_>| match (old, new) {
        (Value::Int(old), Input::Int(new)) => old == new,
        (Value::Double(old), Input::Double(new)) => old == new,
        _ => false,
    };
    match (session.state().get(slot.0 as usize), measured) {
        (Some(&old), Measured::Position(v)) => same(old, number(v)),
        (Some(&Value::Record(id)), Measured::Frame(values, scrolls)) => {
            let (new, len) = fields(&values, scrolls);
            let values = session.values();
            values.record(id).is_ok_and(|(keys, old)| {
                keys.len() == len
                    && new[..len].iter().zip(keys).zip(old).all(|((&(name, new), &key), &old)| {
                        same(old, new) && values.string(key).is_ok_and(|key| key == name)
                    })
            })
        }
        _ => false,
    }
}

fn number(v: f64) -> Input<'static> {
    if !v.is_finite() {
        Input::Int(0)
    } else if v == v.round() && v.abs() < 1e15 {
        Input::Int(v as i64)
    } else {
        Input::Double(v)
    }
}

fn fields(values: &[f64; FIELDS], scrolls: bool) -> ([(&'static str, Input<'static>); FIELDS], usize) {
    let mut out = [("", Input::Null); FIELDS];
    if scrolls {
        for at in 0..FIELDS {
            out[at] = (SCROLL_NAMES[at], number(values[at]));
        }
        (out, FIELDS)
    } else {
        for (dst, &at) in PLAIN.iter().enumerate() {
            out[dst] = (SCROLL_NAMES[at], number(values[at]));
        }
        (out, PLAIN.len())
    }
}

fn slots(props: &[EvaluatedProperty]) -> [Option<SlotId>; 2] {
    [SCROLL_BINDING, GEOMETRY_BINDING].map(|key| {
        let prop = props.iter().rev().find(|p| p.key == key)?;
        prop.binding.or(match prop.value {
            Value::Int(slot) => u32::try_from(slot).ok().map(SlotId),
            _ => None,
        })
    })
}

impl PageLayout {
    pub(super) fn follow_targets(
        &mut self,
        session: &Session<'_>,
        fresh: &[Range<usize>],
    ) -> Result<()> {
        if !self.doc_has_targets {
            return Ok(());
        }
        for instance in fresh.iter().flat_map(|range| &session.instances()[range.clone()]) {
            let props = instance.properties.slice(session.properties());
            if slots(props.ok_or(Error::InvalidReference)?) != [None; 2] {
                return self.find_targets(session, &[]);
            }
        }
        if !self.targets.is_empty() {
            let bound = &self.bound;
            self.targets.retain(|target| {
                bound
                    .get(target.element as usize)
                    .is_some_and(|b| b.instance != u32::MAX && b.identity == target.identity)
            });
        }
        Ok(())
    }

    pub(super) fn find_targets(&mut self, session: &Session<'_>, kept: &[Kept]) -> Result<()> {
        if !self.doc_has_targets {
            self.targets.clear();
            return Ok(());
        }
        let mut old = std::mem::take(&mut self.targets);
        let instances = session.instances();
        let use_index = old.len() > 8;
        let place = |bound: &[Bound], target: &Target| bound[target.element as usize].instance as usize;
        if !use_index {
            let (mut next, mut kept) = (0, kept.iter().peekable());
            while let Some(instance) = instances.get(next) {
                let index = next;
                if let Some(rows) = kept.next_if(|rows| rows.start == index) {
                    next += rows.count;
                    let first = self.targets.len();
                    let bound = &self.bound;
                    self.targets.extend(old.extract_if(.., |target| (index..next).contains(&place(bound, target))));
                    self.targets[first..].sort_unstable_by_key(|target| place(bound, target));
                    continue;
                }
                next += 1;
                let props = instance
                    .properties
                    .slice(session.properties())
                    .ok_or(Error::InvalidReference)?;
                let [scroll, geometry] = slots(props);
                if scroll.is_none() && geometry.is_none() {
                    continue;
                }
                let known = old.iter().position(|t| t.identity == instance.identity);
                let (published, previous) = known.map_or((None, None), |at| {
                    let target = old.swap_remove(at);
                    (target.published, target.previous)
                });
                self.targets.push(Target {
                    identity: instance.identity,
                    element: self.element(index).ok_or(Error::InvalidReference)?,
                    scroll,
                    geometry,
                    published,
                    previous,
                });
            }
            return Ok(());
        }
        let mut old: Vec<Option<Target>> = old.into_iter().map(Some).collect();
        let by_place = if !kept.is_empty() {
            let bound = &self.bound;
            let mut order: Vec<usize> = (0..old.len()).collect();
            order.sort_unstable_by_key(|&i| place(bound, old[i].as_ref().unwrap()));
            order
        } else {
            Vec::new()
        };
        let mut place_cursor = 0;
        let mut by_identity: Option<HashMap<InstanceId, usize>> = None;
        let (mut next, mut kept) = (0, kept.iter().peekable());
        while let Some(instance) = instances.get(next) {
            let index = next;
            if let Some(rows) = kept.next_if(|rows| rows.start == index) {
                next += rows.count;
                let bound = &self.bound;
                while place_cursor < by_place.len() {
                    let idx = by_place[place_cursor];
                    let Some(target) = old[idx].as_ref() else {
                        place_cursor += 1;
                        continue;
                    };
                    let at = place(bound, target);
                    if at >= next {
                        break;
                    }
                    if at >= index {
                        self.targets.push(old[idx].take().unwrap());
                    }
                    place_cursor += 1;
                }
                continue;
            }
            next += 1;
            let props = instance
                .properties
                .slice(session.properties())
                .ok_or(Error::InvalidReference)?;
            let [scroll, geometry] = slots(props);
            if scroll.is_none() && geometry.is_none() {
                continue;
            }
            let map = by_identity.get_or_insert_with(|| {
                let mut map = HashMap::with_capacity(old.len());
                for (i, target) in old.iter().enumerate() {
                    if let Some(target) = target {
                        map.entry(target.identity).or_insert(i);
                    }
                }
                map
            });
            let (published, previous) = map
                .remove(&instance.identity)
                .and_then(|at| old[at].take())
                .map_or((None, None), |target| (target.published, target.previous));
            self.targets.push(Target {
                identity: instance.identity,
                element: self.element(index).ok_or(Error::InvalidReference)?,
                scroll,
                geometry,
                published,
                previous,
            });
        }
        Ok(())
    }

    fn geometry(&self, e: u32) -> [f64; FIELDS] {
        let tree = &self.layout.tree;
        let frame = self.projected_frame(e);
        let (mut x, mut y) = (frame.x, frame.y);
        let mut host = tree.host(e);
        while let Some(h) = host {
            let parent = self.projected_frame(h);
            x += parent.x;
            y += parent.y;
            host = tree.host(h);
        }
        let (offset, content) = (tree.offset(e), tree.content(e));
        let along = leading_offset(tree, e);
        [
            content.height,
            content.width,
            (tree.max_offset(e) - offset.y).max(0.0),
            (content.width - frame.width - along).max(0.0),
            frame.height,
            x,
            y,
            frame.width,
            along,
            offset.y,
        ]
    }

    fn unseen(&self, e: u32) -> bool {
        (self.layout.tree.n(e).parent == NIL && e != self.root()) || self.is_left_out(e, true)
    }

    pub(super) fn publish(&mut self, session: &mut Session<'_>) -> Result<bool> {
        let mut reports = std::mem::take(&mut self.scratch.reports);
        reports.clear();
        for at in 0..self.targets.len() {
            let e = self.targets[at].element;
            if self.unseen(e) {
                continue;
            }
            let now = self.geometry(e);
            let kind = self.layout.tree.n(e).kind;
            let position = if kind == Kind::HScroll { now[8] } else { now[9] };
            let target = &mut self.targets[at];
            let geometry = target.geometry.filter(|_| {
                if target.published == Some(now) {
                    target.previous = None;
                    return false;
                }
                if target.previous == Some(now) {
                    return false;
                }
                target.previous = target.published.replace(now);
                true
            });
            let frame = Measured::Frame(now, matches!(kind, Kind::Scroll | Kind::HScroll));
            let position = target.scroll.map(|slot| (slot, Measured::Position(position)));
            let writes = [position, geometry.map(|slot| (slot, frame))]
                .map(|write| write.filter(|&(slot, value)| !holds(session, &reports, slot, value)));
            if writes != [None; 2] {
                reports.push(Report {
                    element: e,
                    writes,
                    argument: position.map_or(frame, |(_, position)| position),
                });
            }
        }
        let changed = !reports.is_empty();
        let result = if changed { self.send(session, &reports) } else { Ok(()) };
        reports.clear();
        self.scratch.reports = reports;
        result?;
        Ok(changed)
    }

    fn send(&mut self, session: &mut Session<'_>, reports: &[Report]) -> Result<()> {
        let records: Vec<_> = reports
            .iter()
            .map(|report| match report.writes[1] {
                Some((_, Measured::Frame(values, scrolls))) => fields(&values, scrolls),
                _ => ([("", Input::Null); FIELDS], 0),
            })
            .collect();
        let input = |measured: Measured, at: usize| match measured {
            Measured::Position(v) => number(v),
            Measured::Frame(..) => Input::Record(&records[at].0[..records[at].1]),
        };
        let arguments: Vec<_> = reports.iter().enumerate().map(|(at, report)| [input(report.argument, at)]).collect();
        let mut events = Vec::with_capacity(3 * reports.len());
        for (at, report) in reports.iter().enumerate() {
            events.extend(report.writes.iter().flatten().map(|&(slot, measured)| Event::Set(slot, input(measured, at))));
        }
        for (report, arguments) in reports.iter().zip(&arguments) {
            let instance = self.instance_of(report.element);
            let found = session.instances().get(instance as usize).ok_or(Error::InvalidReference)?;
            let props = found.properties.slice(session.properties()).ok_or(Error::InvalidReference)?;
            if props.iter().any(|p| p.key == ON_CHANGE && p.action.is_some()) {
                events.push(Event::ActivateWith { instance, property: ON_CHANGE, arguments });
            }
        }
        session.step_measured(&events)?;
        self.note(session);
        Ok(())
    }
}
