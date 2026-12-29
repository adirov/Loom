use loom_runtime::display::{Scene, Step};
use loom_runtime::hashing::Map;
use loom_runtime::identity::InstanceId;
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::Value;
use loom_runtime::session::{EvaluatedProperty, Session};
use loom_runtime::values::Values;
use std::ops::Range;

pub const CONTENT: usize = 0;
pub const BELOW: usize = 1;
pub const ABOVE: usize = 2;
pub const COUNT: usize = 3;

pub type Hidden = u32;

const BELOW_NATIVES: u16 = 237;
const ABOVE_NATIVES: u16 = 201;
const PAGER: u16 = 192;

pub fn splits(key: u16) -> bool {
    matches!(key, BELOW_NATIVES | ABOVE_NATIVES)
}

#[derive(Clone, Copy, Default)]
pub enum Raised {
    InScrolls,
    OutsideScrolls,
    #[default]
    OutsideLists,
}

#[derive(Clone, Copy, Default, PartialEq, PartialOrd)]
enum Scrolls {
    #[default]
    No,
    Across,
    Down,
}

impl Scrolls {
    fn of(kind: u8, is_pager: bool, raised: Raised) -> Self {
        match (raised, Kind::from_code(kind)) {
            (Raised::OutsideLists, Some(Kind::HList)) => Self::Across,
            (Raised::OutsideLists, Some(Kind::HScroll)) if !is_pager => Self::Across,
            (Raised::OutsideLists, Some(Kind::List)) => Self::Down,
            (Raised::OutsideLists | Raised::OutsideScrolls, Some(Kind::Scroll | Kind::HScroll)) => Self::Down,
            _ => Self::No,
        }
    }
}

fn shown(values: Values<'_>, props: &[EvaluatedProperty], key: u16) -> Option<Value> {
    let last = props.iter().rev().find(|p| p.action.is_none() && p.key == key)?;
    (values.truth(last.value) == Ok(true)).then_some(last.value)
}

fn leaves_scrolls(values: Values<'_>, value: Value) -> bool {
    let Value::Record(id) = value else { return false };
    values.record(id).is_ok_and(|(keys, fields)| {
        let named = |key: &_| values.string(*key) == Ok("inScroll");
        keys.iter().position(named).is_some_and(|at| values.truth(fields[at]) == Ok(true))
    })
}

#[derive(Default)]
pub struct Planes {
    routes: Vec<u64>,
    known: Map<u32, (usize, Scrolls)>,
    raised: Raised,
}

impl Planes {
    pub fn new(routes: Vec<u64>, raised: Raised) -> Self {
        Self { routes, raised, ..Self::default() }
    }

    pub fn of(&mut self, session: &Session<'_>, instance: u32, path: &mut Vec<u32>) -> usize {
        let mut next = Some(instance);
        let (mut plane, mut scrolls) = (CONTENT, Scrolls::No);
        while let Some(index) = next.filter(|_| path.len() <= session.instances().len()) {
            if let Some(&known) = self.known.get(&index) {
                (plane, scrolls) = known;
                break;
            }
            let Some(item) = session.instances().get(index as usize) else { break };
            path.push(index);
            next = item.parent;
        }
        while let Some(index) = path.pop() {
            let item = &session.instances()[index as usize];
            let route = self.routes.iter().position(|&identity| identity == item.identity.0);
            if plane < COUNT
                && let Some(route) = route
            {
                plane = COUNT + 2 * route;
            }
            let hosted = plane >= COUNT && (plane - COUNT).is_multiple_of(2);
            let props = item.properties.slice(session.properties()).unwrap_or_default();
            let shown = |key| shown(session.values(), props, key);
            if plane == CONTENT || hosted {
                let above = shown(ABOVE_NATIVES).is_some_and(|value| match scrolls {
                    Scrolls::No => true,
                    Scrolls::Across => leaves_scrolls(session.values(), value),
                    Scrolls::Down => false,
                });
                if hosted {
                    plane += usize::from(above);
                } else {
                    plane = if above { ABOVE } else { usize::from(shown(BELOW_NATIVES).is_some()) };
                }
                let own = Scrolls::of(item.kind, shown(PAGER).is_some(), self.raised);
                scrolls = if own > scrolls { own } else { scrolls };
            }
            self.known.insert(index, (plane, scrolls));
        }
        plane
    }
}

#[derive(Default)]
pub struct Runs(Vec<(Range<usize>, usize)>);

impl Runs {
    pub fn read(&mut self, session: &Session<'_>, scene: Option<&Scene>, scrolled: &[(InstanceId, usize)]) {
        self.read_presented(session, scene, scrolled, &[]);
    }

    pub fn read_presented(&mut self, session: &Session<'_>, scene: Option<&Scene>, scrolled: &[(InstanceId, usize)], presented: &[(u64, bool, usize)]) {
        self.0.clear();
        let Some(scene) = scene else { return };
        if scrolled.is_empty() && presented.is_empty() && !session.document().tree.properties.iter().any(|property| splits(property.key)) {
            return;
        }
        let mut routes: Vec<_> = scrolled.iter().map(|part| part.0.0).collect();
        let scrolled_plane = |i: usize| (COUNT + scrolled[i].1).min(Hidden::BITS as usize - 1);
        let mut targets = Vec::new();
        if !presented.is_empty() {
            targets.extend((0..scrolled.len()).map(|i| [scrolled_plane(i); 2]));
        }
        for &(root, foreground, plane) in presented {
            if let Some(index) = routes.iter().position(|id| *id == root) {
                targets[index][usize::from(foreground)] = plane;
            } else {
                routes.push(root);
                targets.push([plane; 2]);
            }
        }
        let (mut planes, mut path) = (Planes::new(routes, Raised::default()), Vec::new());
        for (at, command) in scene.commands.iter().enumerate() {
            let plane = planes.of(session, command.instance, &mut path);
            let plane = if plane < COUNT {
                plane
            } else if presented.is_empty() {
                scrolled_plane((plane - COUNT) / 2)
            } else {
                targets[(plane - COUNT) / 2][(plane - COUNT) % 2]
            };
            match self.0.last_mut() {
                _ if plane == CONTENT => {}
                Some((run, last)) if run.end == at && *last == plane && !matches!(command.step, Step::Group { .. }) => run.end += 1,
                _ => self.0.push((at..at + 1, plane)),
            }
        }
    }

    pub fn has(&self, plane: usize) -> bool {
        self.0.iter().any(|run| run.1 == plane)
    }

    pub fn part(&self, hides: Hidden) -> Option<Part<'_>> {
        let part = Part { runs: &self.0, hides, origin: [0.; 2] };
        (part.hides(CONTENT) || self.0.iter().any(|run| part.hides(run.1))).then_some(part)
    }
}

#[derive(Clone, Copy)]
pub struct Part<'a> {
    runs: &'a [(Range<usize>, usize)],
    hides: Hidden,
    pub origin: [f64; 2],
}

impl Part<'_> {
    pub fn hides(&self, plane: usize) -> bool {
        self.hides >> plane & 1 != 0
    }

    pub fn cuts(&self, range: Range<usize>) -> bool {
        let next = self.runs.partition_point(|run| run.0.end <= range.start);
        self.runs.get(next).is_some_and(|run| run.0.start < range.end)
    }

    pub fn passes(&self, at: usize, step: Step) -> Option<usize> {
        let next = self.runs.partition_point(|run| run.0.end <= at);
        if let Some((run, plane)) = self.runs.get(next).filter(|run| run.0.start <= at) {
            if !self.hides(*plane) { return None; }
            if let Step::Group { end, .. } = step {
                let mut inside = self.runs[next + 1..].iter().take_while(|run| run.0.start < end as usize);
                if inside.any(|run| !self.hides(run.1)) { return None; }
            }
            return Some(run.end);
        }
        if !self.hides(CONTENT) {
            return None;
        }
        let end = if let Step::Group { end, .. } = step { (end as usize).max(at + 1) } else { at + 1 };
        let mut inside = self.runs[next..].iter().take_while(|run| run.0.start < end);
        inside.all(|run| self.hides(run.1)).then_some(end)
    }
}
