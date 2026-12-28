use super::{
    Point,
    batch::{Change, Input, Scene, Target},
    hit::{Hit, HitWalk, NativeCover},
};
use crate::{
    identity::InstanceId,
    layout::page::TextPress,
    model::Value,
    session::{EvaluatedProperty, Session},
    values::{Result, Values},
};

const ID: u16 = 48;
const SLACK: f64 = 4.;

#[derive(Debug, PartialEq)]
pub struct Link {
    pub text: InstanceId,
    pub instance: u32,
    pub size: [f64; 2],
    pub target: TextPress,
}

struct Pressed {
    link: Link,
    at: Point,
    clicks: u32,
}

#[derive(Default)]
pub(super) struct LinkPress {
    held: Option<Pressed>,
    is_answered: bool,
    opened: Vec<String>,
    pub tapped: Option<Box<super::text_actions::TextActionHit>>,
}

impl LinkPress {
    pub fn begin_batch(&mut self) {
        self.opened.clear();
        self.tapped = None;
    }

    pub fn follow(&mut self, input: &Input<'_>) {
        match input {
            Input::Press { .. } | Input::ClickPress { .. } | Input::CancelPress => {
                self.held = None;
                self.is_answered = false;
            }
            Input::Release { .. } => self.is_answered = self.held.is_some(),
            _ => {}
        }
    }

    pub fn takes_press(&self) -> bool {
        self.held.is_some() || self.is_answered
    }

    pub fn uncovers(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.link.target == TextPress::Hidden)
    }

    pub fn opened(&mut self) -> Vec<String> {
        std::mem::take(&mut self.opened)
    }

    pub fn route(
        &mut self,
        input: &Input<'_>,
        changes: &mut Vec<Change>,
        mut find: impl FnMut(Point, bool) -> Option<Link>,
    ) -> bool {
        match *input {
            Input::Press { point: at } => self.press(at, 1, find),
            Input::ClickPress { point: at, clicks } => self.press(at, clicks, find),
            Input::Release {
                point, cancelled, ..
            } => {
                if let Some(Pressed { link, at, clicks }) = self.held.take()
                    && !cancelled
                    && (link.target == TextPress::Hidden
                        || clicks == 1 && (point.x - at.x).hypot(point.y - at.y) < SLACK)
                    && let Some(now) = find(point, false)
                    && now.text == link.text
                    && match (&now.target, &link.target) {
                        (TextPress::Action(a), TextPress::Action(b)) => a.is_same(Some(b)),
                        (a, b) => a == b,
                    }
                {
                    let Link { instance, size, target, .. } = now;
                    changes.push(match target {
                        TextPress::Hidden => Change::Uncover { instance, size },
                        TextPress::Action(action) => {
                            self.tapped = Some(action);
                            return false;
                        }
                        TextPress::Link(address) => {
                            self.opened.push(address);
                            Change::OpenLink { instance, link: self.opened.len() as u32 - 1 }
                        }
                    });
                }
            }
            Input::DragBegin { point } => {
                return self.held.as_ref().is_some_and(|held| held.at == point)
                    || find(point, true).is_some();
            }
            Input::MovePress { point, .. } => {
                if let Some(held) = &mut self.held && (point.x - held.at.x).hypot(point.y - held.at.y) >= SLACK {
                    held.clicks = 0;
                }
            }
            Input::DoubleTap { .. } => return self.takes_press(),
            _ => {}
        }
        false
    }

    fn press(&mut self, at: Point, clicks: u32, mut find: impl FnMut(Point, bool) -> Option<Link>) {
        self.held = find(at, true).map(|link| Pressed { link, at, clicks });
    }
}

pub(super) fn text_at(scene: &Scene<'_>, walk: &mut HitWalk, point: Point, pressing: bool) -> Option<Hit> {
    if pressing && scene.bar_at(walk, point).is_some() {
        return None;
    }
    let mut first = |takes: fn(&Target) -> bool| {
        let mut cover = NativeCover::new(scene.tree.nodes.iter().any(|node| node.above_natives));
        walk.first(&scene.tree, scene.root, point, |hit| {
            !cover.hides(scene.tree.nodes, scene.targets, hit.instance, |_| true)
                && scene.targets.get(hit.instance as usize).is_some_and(takes)
        })
        .filter(|hit| !scene.targets[hit.instance as usize].control.busy)
    };
    if pressing && first(|target| target.takes_press_first).is_some() {
        return None;
    }
    first(|target| target.takes_text)
}

pub(super) fn occluder<'a>(session: &'a Session<'_>) -> Result<Option<&'a str>> {
    if session.trust() != crate::model::Trust::App {
        return Ok(None);
    }
    let Some(meta @ Value::Record(_)) = session.document().meta else {
        return Ok(None);
    };
    match session.values().lookup(meta, "textInteractionOccluder")? {
        Value::String(name) => Ok(Some(session.values().string(name)?).filter(|name| !name.is_empty())),
        _ => Ok(None),
    }
}

pub(crate) fn is_named(values: Values<'_>, props: &[EvaluatedProperty], id: &str) -> Result<bool> {
    match props.iter().rev().find(|p| p.key == ID && p.action.is_none()).map(|p| p.value) {
        Some(Value::String(name)) => Ok(values.string(name)? == id),
        _ => Ok(false),
    }
}
