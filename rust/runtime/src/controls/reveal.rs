use super::swipe::{Buttons, Motion, Resume, Run};
use crate::{
    builtins::color::Color,
    model::Value,
    session::EvaluatedProperty,
    values::{Result, Values},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Paint {
    Rgba(u32),
    Token(String),
    Expression(String),
}

impl Paint {
    fn parse(text: &str) -> Option<Self> {
        Some(match Color::parse(text)? {
            Color::Token(name) => Self::Token(name.into()),
            Color::Rgba(c) => Self::Rgba(c),
            _ => Self::Expression(text.into()),
        })
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub color: Option<Paint>,
    pub icon_color: Option<Paint>,
    pub text_color: Option<Paint>,
    pub destructive: bool,
    pub fill: bool,
    pub close_on_update: bool,
    pub animation_group: Option<String>,
}

impl Item {
    pub fn group(&self) -> &str {
        self.animation_group.as_deref().unwrap_or(&self.id)
    }

    pub fn read(values: Values<'_>, value: Value) -> Result<Option<Self>> {
        let Value::Record(record) = value else {
            return Ok(None);
        };
        let (keys, entries) = values.record(record)?;
        let mut item = Self::default();
        let mut title = None;
        for (&key, &v) in keys.iter().zip(entries) {
            let string = || match v {
                Value::String(s) => values.string(s).map(Some),
                _ => Ok(None),
            };
            match values.string(key)? {
                "id" => item.id = values.text(v)?,
                "title" => title = Some(values.text(v)?),
                "icon" => item.icon = string()?.unwrap_or_default().into(),
                "color" => item.color = string()?.and_then(Paint::parse),
                "iconColor" => item.icon_color = string()?.and_then(Paint::parse),
                "textColor" => item.text_color = string()?.and_then(Paint::parse),
                "destructive" => item.destructive = values.truth(v)?,
                "fill" => item.fill = values.truth(v)?,
                "closeOnUpdate" => item.close_on_update = values.truth(v)?,
                "animationGroup" => item.animation_group = string()?.map(String::from),
                _ => (),
            }
        }
        item.title = title.unwrap_or_else(|| item.id.clone());
        Ok(Some(item))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Side {
    pub allowed: bool,
    pub entries: Option<crate::model::TableRange>,
}

#[derive(Clone, Copy, Default)]
pub struct Offer {
    pub pills: bool,
    pub edge: Option<f64>,
    pub drag: bool,
    pub trailing_inset: f64,
    pub leading: Side,
    pub trailing: Side,
    pub surface: Surface,
}

#[derive(Clone, Copy)]
pub struct Surface {
    pub color: Value,
    pub inset: f64,
    pub radius: f64,
}

impl Default for Surface {
    fn default() -> Self {
        Self { color: Value::Null, inset: 3., radius: 14. }
    }
}

impl Offer {
    pub fn read(values: Values<'_>, props: &[EvaluatedProperty]) -> Result<Option<Self>> {
        let mut record = None;
        let mut action = false;
        for p in props {
            match p.key {
                58 if values.truth(p.value)? => return Ok(None),
                137 => {
                    if let Value::Record(id) = p.value {
                        record = Some(id)
                    }
                }
                138 => action = p.action.is_some(),
                _ => (),
            }
        }
        let Some(id) = record.filter(|_| action) else {
            return Ok(None);
        };
        let mut offer = Self::default();
        let (keys, entries) = values.record(id)?;
        for (&key, &value) in keys.iter().zip(entries) {
            let side = || -> Result<Side> {
                Ok(Side {
                    allowed: values.truth(value)?,
                    entries: match value {
                        Value::List(r) => Some(r),
                        _ => None,
                    },
                })
            };
            match values.string(key)? {
                "leading" => offer.leading = side()?,
                "trailing" => offer.trailing = side()?,
                "style" => offer.pills = matches!(value, Value::String(id) if values.string(id)? == "pills"),
                "edge" => offer.edge = values.double(value),
                "drag" => offer.drag = values.truth(value)?,
                "trailingInset" => offer.trailing_inset = values.double(value).unwrap_or(0.).max(0.),
                "surface" => offer.surface.color = value,
                "surfaceInset" => offer.surface.inset = values.double(value).unwrap_or(3.),
                "surfaceRadius" => offer.surface.radius = values.double(value).unwrap_or(14.),
                _ => (),
            }
        }
        Ok(Some(offer))
    }

    pub fn offered(self) -> bool {
        [self.leading, self.trailing].into_iter().any(|side| {
            if self.drag {
                side.allowed
            } else {
                side.entries.is_some_and(|e| e.count != 0)
            }
        })
    }

    pub(crate) fn option_sides(self, values: Values<'_>) -> Result<u8> {
        if self.drag {
            return Ok(u8::from(self.leading.allowed) | (u8::from(self.trailing.allowed) << 1));
        }
        let mut mask = 0;
        for (side, bit) in [(self.leading, 1), (self.trailing, 2)] {
            if let Some(r) = side.entries
                && values
                    .list(r)?
                    .iter()
                    .any(|v| matches!(v, Value::Record(_)))
            {
                mask |= bit;
            }
        }
        Ok(mask)
    }

    pub fn side(self, direction: f64, rtl: bool) -> Side {
        if (direction > 0.) != rtl {
            self.leading
        } else {
            self.trailing
        }
    }

    pub fn options(
        self,
        values: Values<'_>,
        direction: f64,
        rtl: bool,
        out: &mut Vec<Item>,
    ) -> Result<()> {
        out.clear();
        if let Some(r) = self.side(direction, rtl).entries {
            for &v in values.list(r)? {
                if let Some(item) = Item::read(values, v)? {
                    out.push(item);
                }
            }
            if rtl {
                out.reverse();
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub(crate) instance: u32,
    pub(crate) identity: crate::identity::InstanceId,
    pub(crate) revision: u64,
    pub(crate) option: u32,
}

pub struct Snapshot<'a> {
    values: Values<'a>,
    instance: u32,
    identity: crate::identity::InstanceId,
    revision: u64,
    rtl: bool,
    offer: Offer,
}

impl<'a> Snapshot<'a> {
    pub fn pills(&self) -> bool { self.offer.pills }

    pub fn trailing_inset(&self) -> f64 { self.offer.trailing_inset }

    pub fn surface(&self) -> Result<Option<(Paint, f64, f64)>> {
        let Surface { color, inset, radius } = self.offer.surface;
        let Value::String(color) = color else {
            return Ok(None);
        };
        Ok(Paint::parse(self.values.string(color)?).map(|paint| (paint, inset, radius)))
    }

    pub(crate) fn at(
        session: &'a crate::session::Session<'_>,
        instance: u32,
        rtl: bool,
    ) -> Result<Option<Self>> {
        let Some(row) = session.instances().get(instance as usize) else {
            return Ok(None);
        };
        let props = row
            .properties
            .slice(session.properties())
            .ok_or(crate::values::Error::InvalidReference)?;
        Ok(Offer::read(session.values(), props)?
            .filter(|offer| offer.offered())
            .map(|offer| Self {
                values: session.values(),
                instance,
                identity: row.identity,
                revision: session.revision(),
                rtl,
                offer,
            }))
    }

    pub fn options(&self, direction: f64, out: &mut Vec<Item>) -> Result<()> {
        self.offer.options(self.values, direction, self.rtl, out)
    }

    pub(crate) fn sides(&self) -> Result<[Vec<Item>; 2]> {
        let mut sides = [Vec::new(), Vec::new()];
        self.options(1., &mut sides[0])?;
        self.options(-1., &mut sides[1])?;
        Ok(sides)
    }

    pub fn row(
        &self,
        gesture: Gesture,
        measure: impl FnOnce(&[Item], bool) -> loom_motion::SwipeParameters,
    ) -> Result<Option<Row<loom_motion::SwipeMotion>>> {
        if gesture.identity != self.identity
            || gesture.phase != super::wheel::Phase::Began
            || self.offer.drag
        {
            return Ok(None);
        }
        let mut options = Vec::new();
        self.options(gesture.direction, &mut options)?;
        if options.is_empty() {
            return Ok(None);
        }
        let run = Run::new(
            gesture.direction,
            gesture.time,
            loom_motion::SwipeMotion::default(),
        );
        let mut row = Row::new(self.instance, options, run);
        row.identity = Some(self.identity);
        let parameters = measure(
            &row.options,
            row.primary().is_some_and(|item| item.destructive),
        );
        row.run.configure(parameters, false);
        Ok(Some(row))
    }

    pub fn choose(&self, direction: f64, index: usize) -> Result<Option<Choice>> {
        if self.offer.drag {
            return Ok(None);
        }
        let Some(entries) = self.offer.side(direction, self.rtl).entries else {
            return Ok(None);
        };
        let mut records = self.values.list(entries)?.iter().filter_map(|v| match v {
            Value::Record(id) => Some(*id),
            _ => None,
        });
        let selected = if self.rtl {
            records.nth_back(index)
        } else {
            records.nth(index)
        };
        Ok(selected.map(|option| Choice {
            instance: self.instance,
            identity: self.identity,
            revision: self.revision,
            option,
        }))
    }
}

impl Choice {
    pub(crate) fn action_id(self, s: &crate::session::Session<'_>) -> Result<Option<String>> {
        if s.revision() != self.revision
            || s.instances()
                .get(self.instance as usize)
                .is_none_or(|i| i.identity != self.identity)
        {
            return Ok(None);
        }
        let values = s.values();
        let (keys, fields) = values.record(self.option)?;
        for (&key, &value) in keys.iter().zip(fields) {
            if values.string(key)? == "id" {
                return values.text(value).map(Some);
            }
        }
        Ok(Some(String::new()))
    }
}

impl super::batch::Scene<'_> {
    pub fn reveal_options<'s>(
        &self,
        session: &'s crate::session::Session<'_>,
        instance: u32,
    ) -> Result<Option<Snapshot<'s>>> {
        let Some(t) = self.targets.get(instance as usize) else {
            return Ok(None);
        };
        if t.reveal_edge.is_none()
            || t.control.disabled
            || session
                .instances()
                .get(instance as usize)
                .is_none_or(|i| i.identity != t.identity)
        {
            return Ok(None);
        }
        Snapshot::at(session, instance, t.rtl)
    }

    pub fn reveal_hit(
        &self,
        walk: &mut super::hit::HitWalk,
        point: super::Point,
        accepts_drag: bool,
    ) -> Option<super::hit::Hit> {
        walk.first(&self.tree, self.root, point, |h| {
            let Some(t) = self.targets.get(h.instance as usize) else {
                return false;
            };
            t.reveal_edge.is_some_and(|edge| {
                !t.control.disabled
                    && (accepts_drag || !t.reveal_drag)
                    && super::swipe::edge_claims(Some(edge), || {
                        (h.point.x, self.tree.nodes[h.instance as usize].frame.width)
                    })
            })
        })
        .filter(|h| !self.targets[h.instance as usize].control.busy)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    Fill,
    Update,
    Close,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Update {
    Keep,
    Ended,
    Close,
    Replace { close: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gesture {
    pub instance: u32,
    pub identity: crate::identity::InstanceId,
    pub rtl: bool,
    pub phase: super::wheel::Phase,
    pub direction: f64,
    pub translation: f64,
    pub time: f64,
}

impl Gesture {
    pub fn options<'s>(
        self,
        session: &'s crate::session::Session<'_>,
    ) -> Result<Option<Snapshot<'s>>> {
        let id = if session
            .instances()
            .get(self.instance as usize)
            .is_some_and(|i| i.identity == self.identity)
        {
            self.instance
        } else if let Some(index) = session
            .instances()
            .iter()
            .position(|i| i.identity == self.identity)
        {
            index as u32
        } else {
            return Ok(None);
        };
        Snapshot::at(session, id, self.rtl)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowIcon {
    pub name: std::sync::Arc<str>,
    pub size: loom_motion::Size,
    pub offset: f64,
    pub flipped: bool,
}

#[derive(Clone, Debug)]
pub struct RowState {
    pub identity: crate::identity::InstanceId,
    pub active: bool,
    pub rtl: bool,
    pub direction: f64,
    pub time: f64,
    pub motion: loom_motion::SwipeMotion,
    pub awaits_update: bool,
    pub delivered: bool,
    pub tracking: bool,
    pub pressed: Option<usize>,
    pub highlighted: bool,
    pub deadline: Option<f64>,
    pub samples: Vec<(f64, f64)>,
    pub icons: Vec<Option<RowIcon>>,
    pub needs_icons: bool,
}

impl Row<loom_motion::SwipeMotion> {
    pub(crate) fn state(&self, identity: crate::identity::InstanceId, active: bool, rtl: bool) -> RowState {
        RowState {
            identity,
            active,
            rtl,
            direction: self.run.direction,
            time: self.run.time,
            motion: self.run.motion.clone(),
            awaits_update: self.run.awaits_update,
            delivered: self.delivered,
            tracking: self.buttons.tracking,
            pressed: self.buttons.pressed,
            highlighted: self.highlighted.is_some(),
            deadline: self.close_deadline,
            samples: self.run.samples.all().to_vec(),
            icons: Vec::new(),
            needs_icons: false,
        }
    }

    pub(crate) fn restore(&mut self, state: RowState, animated: bool) {
        self.run = Run::new(state.direction, state.time, state.motion);
        self.run.awaits_update = state.awaits_update;
        for (time, translation) in state.samples {
            self.run.samples.add(translation, time);
        }
        self.delivered = state.delivered;
        self.buttons.tracking = state.tracking;
        self.buttons.pressed = state.pressed.filter(|&index| index < self.options.len());
        self.highlighted = self.buttons.pressed.filter(|_| state.highlighted);
        self.close_deadline = state.deadline;
        self.animated_close = animated;
    }
}

pub struct Row<M> {
    identity: Option<crate::identity::InstanceId>,
    pub instance: Option<u32>,
    pub buttons: Buttons,
    pub(crate) highlighted: Option<usize>,
    close_deadline: Option<f64>,
    animated_close: bool,
    pub options: Vec<Item>,
    pub run: Run<M>,
    pub delivered: bool,
    pub delivering: bool,
    pub refills: bool,
    pub completion: Option<u32>,
}

impl<M: Motion> Row<M> {
    pub fn new(instance: u32, options: Vec<Item>, run: Run<M>) -> Self {
        let count = options.len();
        Self {
            identity: None,
            instance: Some(instance),
            highlighted: None,
            close_deadline: None,
            animated_close: false,
            buttons: Buttons {
                active: true,
                count,
                options: count,
                ..Default::default()
            },
            options,
            run,
            delivered: false,
            delivering: false,
            refills: false,
            completion: None,
        }
    }

    pub(super) fn attached_to(&self, identity: crate::identity::InstanceId) -> bool {
        self.instance.is_some() && self.identity == Some(identity)
    }

    pub fn primary(&self) -> Option<&Item> {
        if self.run.direction > 0. {
            self.options.first()
        } else {
            self.options.last()
        }
    }

    pub fn configure(&mut self, parameters: impl FnOnce(bool) -> M::Parameters, animated: bool) {
        let destructive = self.primary().is_some_and(|item| item.destructive);
        self.run.configure(parameters(destructive), animated);
    }

    pub fn begin(&mut self) {
        self.close_deadline = None;
        self.run.begin();
        self.buttons.pressed = None;
        self.highlighted = None;
        self.delivered = false;
        self.buttons.tracking = true;
    }

    pub fn track(&mut self, gesture: Gesture, reduce_motion: bool) -> bool {
        use super::wheel::Phase;
        if let Some(identity) = self.identity {
            if identity != gesture.identity || self.instance.is_none() {
                return false;
            }
            self.instance = Some(gesture.instance);
        } else if self.instance != Some(gesture.instance) {
            return false;
        }
        match gesture.phase {
            Phase::Began => {
                self.begin();
                self.run.samples.add(0., gesture.time);
            }
            Phase::Changed if self.buttons.tracking => {
                self.run.drag(
                    gesture.translation,
                    None,
                    gesture.time,
                    gesture.time,
                    reduce_motion,
                );
            }
            Phase::Ended | Phase::Cancelled if self.buttons.tracking => {
                self.buttons.tracking = false;
                return self.run.lift(
                    gesture.translation,
                    None,
                    gesture.time,
                    gesture.time,
                    gesture.phase == Phase::Cancelled,
                    !reduce_motion,
                );
            }
            _ => (),
        }
        false
    }

    pub fn resume(&mut self, direction: f64, now: f64) -> Resume {
        if self.delivering {
            Resume::Refused
        } else {
            self.run.resume(direction, now)
        }
    }

    pub fn close(&mut self, now: f64, animated: bool) {
        self.buttons.tracking = false;
        self.completion = None;
        self.close_deadline = None;
        self.buttons.pressed = None;
        self.highlighted = None;
        self.run.close(now, animated);
    }

    pub fn deliver(&mut self, index: usize, busy: bool, has_action: bool) -> Option<Delivery> {
        if self.delivered
            || self.run.awaits_update
            || self.run.motion.filling()
            || busy
            || self.instance.is_none()
            || !has_action
        {
            return None;
        }
        let option = self.options.get(index)?;
        self.delivered = true;
        self.delivering = true;
        Some(if option.fill {
            self.refills = false;
            self.buttons.tracking = false;
            Delivery::Fill
        } else if option.close_on_update {
            self.run.awaits_update = true;
            Delivery::Update
        } else {
            Delivery::Close
        })
    }

    pub(crate) fn activate(&mut self, delivery: Delivery, width: f64, now: f64, animated: bool) {
        self.animated_close = animated;
        match delivery {
            Delivery::Close => self.close(now, animated),
            Delivery::Update => self.close_deadline = Some(now + super::swipe::UPDATE_TIMEOUT),
            Delivery::Fill => {
                self.run.fill(width, now, animated);
                self.tick(now);
            }
        }
    }

    pub(crate) fn tick(&mut self, now: f64) {
        let now = now.max(self.run.time);
        self.run.catch_up(now);
        if self.run.motion.filling() && self.run.motion.at_rest() && self.close_deadline.is_none() {
            self.close_deadline = Some(now + super::swipe::FILL_HOLD);
        }
        if self.close_deadline.is_some_and(|time| now >= time) {
            self.close(now, self.animated_close);
        }
    }

    pub(crate) fn moving(&self) -> bool {
        self.close_deadline.is_some() || !self.run.motion.at_rest()
    }

    pub fn finish_delivery(&mut self) {
        self.delivering = false;
    }

    pub fn close_after_update(&self, active: bool) -> bool {
        active && self.run.awaits_update
    }

    pub fn update(
        &mut self,
        lists_changed: bool,
        items: &mut Vec<Item>,
        active: bool,
        now: impl FnOnce() -> f64,
    ) -> Update {
        if !lists_changed {
            return Update::Keep;
        }
        if self.options.len() != items.len()
            || self
                .options
                .iter()
                .zip(items.iter())
                .any(|(a, b)| a.group() != b.group() || a.destructive != b.destructive)
        {
            return Update::Ended;
        }
        let close = self.close_after_update(active);
        if self.options == *items {
            return if close { Update::Close } else { Update::Keep };
        }
        self.run.catch_up(now());
        std::mem::swap(&mut self.options, items);
        self.buttons.pressed = None;
        self.highlighted = None;
        Update::Replace { close }
    }
}
