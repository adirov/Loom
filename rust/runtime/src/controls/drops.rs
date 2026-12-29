use super::{batch::Target, hit::HitNode};
use crate::{
    identity::InstanceId,
    model::{Frame, Trust, Value},
    session::{Event, Input, Instance},
    values::{Result, Values},
};
use loom_motion::{Rect, modal::intersection};
use std::ops::{BitOr, BitOrAssign};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropKinds(u8);

impl DropKinds {
    pub const NONE: Self = Self(0);
    pub const FILES: Self = Self(1);
    pub const IMAGE: Self = Self(2);
    pub const TEXT: Self = Self(4);
    pub const ALL: Self = Self(7);
    const NAMES: [(&'static str, Self); 3] = [
        ("files", Self::FILES),
        ("image", Self::IMAGE),
        ("text", Self::TEXT),
    ];

    pub fn bits(self) -> u8 { self.0 }

    pub fn from_bits(bits: u8) -> Option<Self> { (bits & !Self::ALL.0 == 0).then_some(Self(bits)) }

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::NAMES
            .into_iter()
            .filter(move |&(_, kind)| self.overlaps(kind))
            .map(|(name, _)| name)
    }

    fn separated(text: &str) -> Self {
        text.split([',', ' ']).fold(Self::NONE, |mask, name| mask | Self::named(name))
    }

    pub fn parse(value: Input<'_>) -> Self {
        let kinds = match value {
            Input::Text(text) => Self::separated(text),
            Input::List(items) => items.iter().fold(Self::NONE, |mask, item| match item {
                Input::Text(name) => mask | Self::named(name),
                _ => mask,
            }),
            _ => Self::NONE,
        };
        kinds.or_all()
    }

    fn or_all(self) -> Self {
        if self.is_empty() { Self::ALL } else { self }
    }

    fn named(name: &str) -> Self {
        match name {
            "files" | "file" => Self::FILES,
            "image" | "images" => Self::IMAGE,
            "text" | "string" => Self::TEXT,
            _ => Self::NONE,
        }
    }

    pub(super) fn read(values: Values<'_>, value: Value) -> Result<Self> {
        let mut kinds = Self::NONE;
        match value {
            Value::List(items) => {
                for &item in values.list(items)? {
                    if let Value::String(id) = item {
                        kinds |= Self::named(values.string(id)?);
                    }
                }
            }
            Value::String(id) => kinds = Self::separated(values.string(id)?),
            _ => (),
        }
        Ok(kinds.or_all())
    }
}

impl Default for DropKinds {
    fn default() -> Self {
        Self::ALL
    }
}

impl BitOr for DropKinds {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for DropKinds {
    fn bitor_assign(&mut self, other: Self) {
        *self = *self | other;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropContents {
    pub kinds: DropKinds,
    pub files: Vec<String>,
    pub text: String,
    pub board: String,
}

impl DropContents {
    pub fn new(files: Vec<String>, has_image: bool, text: Option<String>, board: String) -> Self {
        let mut kinds = DropKinds::NONE;
        if !files.is_empty() {
            kinds |= DropKinds::FILES;
        }
        if has_image {
            kinds |= DropKinds::IMAGE;
        }
        if text.is_some() {
            kinds |= DropKinds::TEXT;
        }
        Self {
            kinds,
            files,
            text: text.unwrap_or_default(),
            board,
        }
    }

    pub(crate) fn report<T>(
        &self,
        calls: &[DropCall],
        trust: Trust,
        run: impl FnOnce(&[Event<'_>]) -> T,
    ) -> T {
        const ON_DROP: u16 = 184;
        const ON_DROP_HOVER: u16 = 185;
        let kinds: Vec<_> = self.kinds.names().map(Input::Text).collect();
        let files: Vec<_> = self.files.iter().map(|file| Input::Text(file)).collect();
        let kinds = Input::List(&kinds);
        let revealed = [Input::List(&files), Input::Text(&self.text)];
        let [files, text] = revealed;
        let dropped = [kinds, files, text, Input::Text(&self.board)];
        let [files, text] = if trust >= Trust::App {
            revealed
        } else {
            [Input::List(&[]), Input::Text("")]
        };
        let entered = [Input::Bool(true), kinds, files, text];
        let left = [Input::Bool(false), kinds, files, text];
        let events: Vec<_> = calls
            .iter()
            .map(|&call| {
                let (instance, property, arguments) = match call {
                    DropCall::Dropped(instance) => (instance, ON_DROP, &dropped),
                    DropCall::Left(instance) => (instance, ON_DROP_HOVER, &left),
                    DropCall::Entered(instance) => (instance, ON_DROP_HOVER, &entered),
                };
                Event::ActivateWith {
                    instance,
                    property,
                    arguments,
                }
            })
            .collect();
        run(&events)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropCall {
    Dropped(u32),
    Left(u32),
    Entered(u32),
}

pub fn accepts(target: &Target, kinds: DropKinds) -> bool {
    (target.on_drop || target.on_drop_hover)
        && !target.control.disabled
        && target.drop_kinds.overlaps(kinds)
}

pub fn lands(target: &Target, kinds: DropKinds) -> bool {
    target.on_drop && accepts(target, kinds)
}

pub fn chain(
    nodes: &[HitNode],
    targets: &[Target],
    from: Option<u32>,
    kinds: DropKinds,
) -> Vec<InstanceId> {
    let mut chain = Vec::new();
    let mut next = from;
    while let Some(index) = next {
        let (Some(node), Some(target)) = (nodes.get(index as usize), targets.get(index as usize))
        else {
            break;
        };
        if accepts(target, kinds) {
            chain.push(target.identity);
        }
        next = node.parent.filter(|&parent| parent < index);
    }
    chain.reverse();
    chain
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DropChange {
    pub left: Vec<u32>,
    pub entered: Vec<u32>,
}

impl DropChange {
    pub fn is_empty(&self) -> bool {
        self.left.is_empty() && self.entered.is_empty()
    }

    pub(crate) fn calls(&self, dropped: Option<u32>, targets: &[Target]) -> Vec<DropCall> {
        let hears = |&instance: &u32| {
            targets
                .get(instance as usize)
                .is_some_and(|target| target.on_drop_hover)
        };
        let left = self.left.iter().copied().filter(hears);
        let entered = self.entered.iter().copied().filter(hears);
        dropped
            .map(DropCall::Dropped)
            .into_iter()
            .chain(left.map(DropCall::Left))
            .chain(entered.map(DropCall::Entered))
            .collect()
    }
}

#[derive(Debug, Default)]
pub struct DropTargets {
    held: Vec<InstanceId>,
}

impl DropTargets {
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn change(&self, chain: &[InstanceId], instances: &[Instance]) -> DropChange {
        let place = |id: &InstanceId| {
            let at = instances
                .iter()
                .position(|instance| instance.identity == *id)?;
            u32::try_from(at).ok()
        };
        let missing_from = |other: &[InstanceId], id: &&InstanceId| !other.contains(id);
        let left = self.held.iter().rev().filter(|id| missing_from(chain, id));
        let entered = chain.iter().filter(|id| missing_from(&self.held, id));
        DropChange {
            left: left.filter_map(place).collect(),
            entered: entered.filter_map(place).collect(),
        }
    }

    pub fn hold(&mut self, chain: Vec<InstanceId>) {
        self.held = chain;
    }
}

pub fn is_shielded(node: &HitNode, target: &Target, is_shown: bool) -> bool {
    is_shown && (target.on_drop || target.on_drop_hover) && !target.control.disabled && !node.hidden
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropShield {
    pub area: Frame,
    pub kinds: DropKinds,
}

#[derive(Debug)]
pub struct DropShieldPlan {
    covered: Option<Rect>,
    kinds: DropKinds,
}

impl Default for DropShieldPlan {
    fn default() -> Self {
        Self {
            covered: None,
            kinds: DropKinds::NONE,
        }
    }
}

fn upright(frame: Frame) -> Rect {
    let rect = Rect::new(frame.x, frame.y, frame.width, frame.height);
    Rect::new(rect.min_x(), rect.min_y(), rect.width(), rect.height())
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.min_x().min(b.min_x()), a.min_y().min(b.min_y()));
    let (right, bottom) = (a.max_x().max(b.max_x()), a.max_y().max(b.max_y()));
    Rect::new(x, y, right - x, bottom - y)
}

impl DropShieldPlan {
    pub fn cover(&mut self, frame: Frame, kinds: DropKinds) {
        let frame = upright(frame);
        self.kinds |= kinds;
        self.covered = Some(self.covered.map_or(frame, |covered| union(covered, frame)));
    }

    pub fn shield(&self, bounds: Frame) -> Option<DropShield> {
        let area = intersection(self.covered?, upright(bounds))?;
        (area.width() > 0. && area.height() > 0.).then_some(DropShield {
            area: Frame {
                x: area.min_x(),
                y: area.min_y(),
                width: area.width(),
                height: area.height(),
            },
            kinds: self.kinds,
        })
    }
}
