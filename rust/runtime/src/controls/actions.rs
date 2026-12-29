use super::{
    Point,
    batch::{Change, Controls, Pinch, Target},
    keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
    step_slider::StepSlider,
    text_actions::ON_TEXT_ACTION,
    wheel::Phase,
    widgets::{Control, Kind, SegmentSelection, Slider, ToggleChoice, ToggleWrite, toggle_write},
};
use crate::{
    model::{ActionId, SlotId, Trust, Value},
    session::{EvaluatedProperty, Event, Input, Session},
    values::{Error, Result},
};
use std::ops::Range;

const ON_LINK: u16 = 68;
const LINK_HANDLER: &str = "link";
const FLAGS: [u32; 4] = [SHIFT, COMMAND, OPTION, CONTROL];
const NAMES: [&str; 4] = ["shift", "cmd", "option", "ctrl"];

const fn combinations() -> [[Input<'static>; 4]; 16] {
    let mut all = [[Input::Null; 4]; 16];
    let mut i = 0;
    while i < 16 {
        let mut pos = 0;
        let mut j = 0;
        while j < 4 {
            if i & (1 << j) != 0 {
                all[i][pos] = Input::Text(NAMES[j]);
                pos += 1;
            }
            j += 1;
        }
        i += 1;
    }
    all
}

fn modifiers(flags: u32) -> Input<'static> {
    static ALL: [[Input<'static>; 4]; 16] = combinations();
    let mut key = 0usize;
    for (index, flag) in FLAGS.iter().enumerate() {
        key |= usize::from(flags & flag != 0) << index;
    }
    Input::List(&ALL[key][..key.count_ones() as usize])
}

fn phase(value: Phase) -> Input<'static> {
    Input::Text(match value {
        Phase::None => "",
        Phase::Began => "began",
        Phase::Ended => "ended",
        Phase::Cancelled => "cancelled",
        Phase::MayBegin | Phase::Changed => "changed",
    })
}

#[derive(Clone, Copy, Default)]
pub struct Tap {
    pub local: Point,
    pub window: Point,
    pub modifiers: u32,
}

enum Call {
    SwipeDrag {
        instance: u32,
        report: usize,
    },
    Reveal {
        instance: u32,
        text: usize,
    },
    Link {
        instance: Option<u32>,
        link: usize,
    },
    Focus(SlotId, String),
    LeaveHovered,
    LeaveFocused,
    Write(SlotId, Input<'static>),
    WriteList(SlotId, usize),
    RunList(u32, usize),
    Run {
        instance: u32,
        property: u16,
        arguments: Range<usize>,
    },
}

#[derive(Default)]
pub struct Actions {
    calls: Vec<Call>,
    reveal_ids: Vec<String>,
    swipe_reports: Vec<[(&'static str, Input<'static>); 4]>,
    arguments: Vec<Input<'static>>,
    pub(super) links: Vec<String>,
    pub(crate) unhandled_link: Option<String>,
    lists: Vec<List>,
    leave_focused: bool,
    pub(super) chose: Vec<ToggleChoice>,
}

enum List {
    Range([Input<'static>; 2]),
    Ids(Vec<String>),
}

fn properties<'a>(s: &'a Session<'_>, id: u32) -> Result<&'a [EvaluatedProperty]> {
    s.instances()
        .get(id as usize)
        .and_then(|i| i.properties.slice(s.properties()))
        .ok_or(Error::InvalidReference)
}

pub(super) fn property(props: &[EvaluatedProperty], key: u16) -> Option<&EvaluatedProperty> {
    props.iter().find(|p| p.key == key)
}

fn slot(props: &[EvaluatedProperty]) -> Option<SlotId> {
    property(props, 37).and_then(|p| p.binding)
}

fn action(props: &[EvaluatedProperty], key: u16) -> Option<ActionId> {
    property(props, key).and_then(|p| p.action)
}

fn number(s: &Session<'_>, props: &[EvaluatedProperty], key: u16) -> Option<f64> {
    property(props, key)
        .and_then(|p| s.values().double(p.value))
        .filter(|v| !v.is_nan())
}

fn holder(s: &Session<'_>, text: u32, key: u16) -> Result<Option<u32>> {
    let mut around = Some(text);
    while let Some(id) = around {
        if action(properties(s, id)?, key).is_some() {
            return Ok(Some(id));
        }
        around = s.instances()[id as usize].parent.filter(|parent| *parent < id);
    }
    Ok(None)
}

fn link_call(s: &Session<'_>, text: u32, link: usize) -> Result<Option<Call>> {
    let instance = holder(s, text, ON_LINK)?;
    Ok((instance.is_some() || s.has_handler(LINK_HANDLER)).then_some(Call::Link { instance, link }))
}

pub(crate) fn answers_link(session: &Session<'_>, text: u32) -> Result<bool> {
    Ok(link_call(session, text, 0)?.is_some())
}

impl Actions {
    pub(crate) fn leave_focused(&mut self) {
        self.leave_focused = true;
    }

    fn call(&mut self, instance: u32, property: u16, args: &[Input<'static>]) {
        let from = self.arguments.len();
        self.arguments.extend_from_slice(args);
        self.calls.push(Call::Run {
            instance,
            property,
            arguments: from..self.arguments.len(),
        });
    }

    fn send(
        &mut self,
        s: &Session<'_>,
        instance: u32,
        key: u16,
        expected: ActionId,
        args: &[Input<'static>],
    ) -> Result<()> {
        if action(properties(s, instance)?, key) != Some(expected) {
            return Err(Error::InvalidReference);
        }
        self.call(instance, key, args);
        Ok(())
    }

    fn current(&self, s: &Session<'_>, props: &[EvaluatedProperty]) -> Result<f64> {
        let Some(slot) = slot(props) else {
            return Ok(number(s, props, 30).unwrap_or_default());
        };
        for call in self.calls.iter().rev() {
            if let Call::Write(id, value) = call
                && *id == slot
            {
                return Ok(match value {
                    Input::Bool(v) => u8::from(*v) as f64,
                    Input::Double(v) => *v,
                    Input::Int(v) => *v as f64,
                    _ => 0.,
                });
            }
        }
        let value = s
            .state()
            .get(slot.0 as usize)
            .ok_or(Error::InvalidReference)?;
        Ok(s.values().double(*value).unwrap_or_default())
    }

    fn change(&mut self, id: u32, props: &[EvaluatedProperty], value: Input<'static>) {
        if let Some(slot) = slot(props) {
            self.calls.push(Call::Write(slot, value));
        }
        if action(props, 36).is_some() {
            self.call(id, 36, &[value]);
        }
    }

    fn change_list(&mut self, id: u32, props: &[EvaluatedProperty], key: u16, value: List) {
        let list = self.lists.len();
        self.lists.push(value);
        if let Some(slot) = property(props, key).and_then(|p| p.binding) {
            self.calls.push(Call::WriteList(slot, list));
        }
        if action(props, 36).is_some() {
            self.calls.push(Call::RunList(id, list));
        }
    }

    fn choose(&mut self, s: &Session<'_>, id: u32, t: Target, side: bool, pressed: Control) -> Result<()> {
        let props = properties(s, id)?;
        if property(props, 37).is_some_and(|p| p.binding.is_some()) {
            return Ok(());
        }
        let controlled = match property(props, 240) {
            Some(p) => s.values().truth(p.value)?,
            None => false,
        };
        self.chose.extend(ToggleChoice::new(t.identity, side, controlled, t.control.disabled, pressed.disabled));
        Ok(())
    }

    fn activate(
        &mut self,
        s: &Session<'_>,
        id: u32,
        t: Target,
        local: Option<Point>,
        turning: Option<bool>,
        tap: &mut impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        let c = t.control;
        if !c.can_activate() {
            return Ok(());
        }
        let props = properties(s, id)?;
        if c.kind == Kind::Toggle {
            let next = if let Some(turn) = turning {
                turn
            } else if let Some(shown) = t.chosen {
                !shown
            } else {
                self.current(s, props)? == 0.
            };
            self.choose(s, id, t, next, c)?;
            match toggle_write(c, next, true) {
                ToggleWrite::Binding(b) => self.change(id, props, Input::Bool(b)),
                ToggleWrite::Change(b) => {
                    self.change(id, props, Input::Bool(b));
                    return Ok(());
                }
                ToggleWrite::Tap => (),
            }
        }
        if c.kind == Kind::PieChart && !c.disabled {
            return Ok(());
        }
        if action(props, 35).is_none() {
            return Ok(());
        }
        if let Some(p) = property(props, 231)
            && s.values().truth(p.value)?
        {
            let point = tap(id, local, c.tap_on_press);
            self.call(
                id,
                35,
                &[
                    Input::Double(point.local.x),
                    Input::Double(point.local.y),
                    Input::Double(point.window.x),
                    Input::Double(point.window.y),
                    modifiers(point.modifiers),
                ],
            );
        } else {
            self.call(id, 35, &[]);
        }
        Ok(())
    }

    fn open_link(&mut self, s: &Session<'_>, text: u32, link: usize) -> Result<()> {
        match link_call(s, text, link)? {
            Some(call) => self.calls.push(call),
            None => self.unhandled_link = self.links.get(link).cloned(),
        }
        Ok(())
    }

    pub(crate) fn follow_link(&mut self, session: &mut Session<'_>, instance: u32, target: String) -> Result<()> {
        self.links = vec![target];
        let open = Change::OpenLink { instance, link: 0 };
        self.dispatch(session, &[], &[open], |_, _, _| Tap::default())?;
        Ok(())
    }

    fn report_uncovered(&mut self, s: &Session<'_>, text: u32, [width, height]: [f64; 2]) -> Result<()> {
        use Input::{Double, Null, Text};
        if let Some(id) = holder(s, text, ON_TEXT_ACTION)? {
            self.call(
                id,
                ON_TEXT_ACTION,
                &[Text("reveal"), Text("spoiler"), Null, Double(0.), Double(0.), Double(width), Double(height)],
            );
        }
        Ok(())
    }

    fn adjust(&mut self, s: &Session<'_>, id: u32, t: Target, direction: i32) -> Result<()> {
        if !t.control.busy && !t.control.disabled {
            if let Some(value) = self.adjustment(s, id, t.control.kind, direction)? {
                self.change(id, properties(s, id)?, value);
            }
        }
        Ok(())
    }

    pub fn slider_value(&self, s: &Session<'_>, id: u32, kind: Kind, value: f64) -> Result<Option<Input<'static>>> {
        let props = properties(s, id)?;
        match kind {
            Kind::Slider => Ok(Slider {
                min: number(s, props, 31).unwrap_or(0.),
                max: number(s, props, 32).unwrap_or(1.),
                step: number(s, props, 128),
            }.value(value, self.current(s, props)?, false).map(Input::Double)),
            Kind::StepSlider => Ok(match property(props, 65).map(|p| p.value) {
                Some(Value::List(steps)) if steps.count > 0 => Some(Input::Int(StepSlider::index(value, steps.count as usize) as i64)),
                _ => None,
            }),
            _ => Ok(None),
        }
    }

    pub fn adjustment(&self, s: &Session<'_>, id: u32, kind: Kind, direction: i32) -> Result<Option<Input<'static>>> {
        let props = properties(s, id)?;
        let current = self.current(s, props)?;
        match kind {
            Kind::Slider => {
                let slider = Slider {
                    min: number(s, props, 31).unwrap_or(0.),
                    max: number(s, props, 32).unwrap_or(1.),
                    step: number(s, props, 128),
                };
                return Ok(slider.adjust(current, direction).map(Input::Double));
            }
            Kind::StepSlider => {
                if let Some(Value::List(steps)) = property(props, 65).map(|p| p.value) {
                    let count = steps.count as usize;
                    let index = StepSlider::index(current, count);
                    let next = StepSlider::index(index as f64 + direction as f64, count);
                    if next != index {
                        return Ok(Some(Input::Int(next as i64)));
                    }
                }
            }
            _ => (),
        }
        Ok(None)
    }

    fn collect(
        &mut self,
        s: &Session<'_>,
        targets: &[Target],
        changes: &[Change],
        mut tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        use Input::{Bool, Double};
        self.calls.clear();
        if std::mem::take(&mut self.leave_focused) {
            self.calls.push(Call::LeaveFocused);
        }
        self.reveal_ids.clear();
        self.swipe_reports.clear();
        self.arguments.clear();
        self.lists.clear();
        let target = |id: u32| {
            targets
                .get(id as usize)
                .copied()
                .ok_or(Error::InvalidReference)
        };
        let mut previous_focus = None;
        for &change in changes {
            match change {
                Change::SwipeDrag { instance, report } => {
                    if action(properties(s, instance)?, 138).is_some() {
                        let index = self.swipe_reports.len();
                        self.swipe_reports.push(report.fields());
                        self.calls.push(Call::SwipeDrag {
                            instance,
                            report: index,
                        });
                    }
                }
                Change::RevealOption(choice) => {
                    if let Some(id) = choice.action_id(s)? {
                        let text = self.reveal_ids.len();
                        self.reveal_ids.push(id);
                        self.calls.push(Call::Reveal {
                            instance: choice.instance,
                            text,
                        });
                    }
                }
                Change::Pick { instance, index } => {
                    let t = target(instance)?;
                    let props = properties(s, instance)?;
                    let Some(Value::List(steps)) = property(props, 65).map(|p| p.value) else {
                        continue;
                    };
                    let count = steps.count as usize;
                    let waits = t.control.busy && t.control.kind != Kind::StepSlider;
                    if index >= count || waits || t.control.disabled {
                        continue;
                    }
                    let value = Input::Int(index as i64);
                    if t.control.kind == Kind::Segments {
                        let overlapping = match property(props, 224) {
                            Some(p) => s.values().truth(p.value)?,
                            None => false,
                        };
                        let current = self.current(s, props)?;
                        if SegmentSelection::index(current, count, overlapping) != Some(index) {
                            self.change(instance, props, value);
                        }
                        if action(props, 35).is_some() {
                            self.call(instance, 35, &[value]);
                        }
                    } else if t.control.kind == Kind::StepSlider {
                        self.change(instance, props, value);
                    }
                }
                Change::Swipe {
                    instance,
                    action,
                    direction,
                } => {
                    self.send(
                        s,
                        instance,
                        157,
                        action,
                        &[Input::Int(i64::from(direction))],
                    )?;
                }
                Change::ContextMenu {
                    instance,
                    action,
                    local,
                    window,
                    segment,
                } => {
                    let props = properties(s, instance)?;
                    let args = [
                        Double(local.x),
                        Double(local.y),
                        Double(window.x),
                        Double(window.y),
                        Input::Int(segment.map_or(-1, |i| i as i64)),
                    ];
                    let show = match property(props, 230) {
                        Some(p) => s.values().truth(p.value)?,
                        None => false,
                    };
                    self.send(s, instance, 61, action, if show { &args } else { &[] })?;
                }
                Change::Turn {
                    instance,
                    toggle,
                    side,
                    local,
                } => {
                    let pressed = target(instance)?;
                    self.activate(s, instance, pressed, Some(local), Some(side), &mut tap)?;
                    if toggle != instance {
                        self.choose(s, toggle, target(toggle)?, side, pressed.control)?;
                    }
                }
                Change::Slider { instance, value } => {
                    self.change(instance, properties(s, instance)?, Double(value))
                }
                Change::ChartRange { instance, range } => {
                    self.change_list(instance, properties(s, instance)?, 209, List::Range(range.map(Double)));
                }
                Change::ChartSeries { instance, visible } => {
                    let props = properties(s, instance)?;
                    let ids = crate::display::ChartSource::read(s.values(), props)?.ids()?.into_iter().enumerate();
                    let shown = ids.filter(|(at, _)| visible[at / 64] >> (at % 64) & 1 != 0);
                    self.change_list(instance, props, 210, List::Ids(shown.map(|(_, id)| id).collect()));
                }
                Change::ChartZoom { instance, x, index } => {
                    if action(properties(s, instance)?, 212).is_some() {
                        self.call(instance, 212, &[Double(x), Input::Int(index as i64)]);
                    }
                }
                Change::ChartZoomOut { instance } => {
                    if action(properties(s, instance)?, 213).is_some() {
                        self.call(instance, 213, &[]);
                    }
                }
                Change::Scrub {
                    instance,
                    action,
                    phase,
                    value,
                } => self.send(
                    s,
                    instance,
                    171,
                    action,
                    &[Input::Text(phase.name()), value.map_or(Input::Null, Double)],
                )?,
                Change::EndSwitchPreview { .. }
                | Change::TouchColor { .. }
                | Change::TouchTitles { .. }
                | Change::Preview { .. }
                | Change::SwitchPreview { .. } => (),
                Change::Pinch {
                    kind,
                    instance,
                    action,
                    amount,
                    local,
                    ended,
                    cancelled,
                } => self.send(
                    s,
                    instance,
                    match kind {
                        Pinch::Magnify => 232,
                        Pinch::Rotate => 233,
                    },
                    action,
                    &[
                        Double(amount),
                        Bool(ended),
                        Double(local.x),
                        Double(local.y),
                        Bool(cancelled),
                    ],
                )?,
                Change::DoubleTap {
                    instance,
                    action,
                    local,
                } => self.send(
                    s,
                    instance,
                    200,
                    action,
                    &[Double(local.x), Double(local.y)],
                )?,
                Change::Activate { instance, local } => {
                    self.activate(s, instance, target(instance)?, local, None, &mut tap)?
                }
                Change::Adjust {
                    instance,
                    direction,
                } => self.adjust(s, instance, target(instance)?, direction)?,
                Change::Hold { instance, action } => self.send(s, instance, 117, action, &[])?,
                Change::OpenLink { instance, link } => self.open_link(s, instance, link as usize)?,
                Change::Uncover { instance, size } => self.report_uncovered(s, instance, size)?,
                Change::PressHandler {
                    instance,
                    action,
                    pressed,
                    local,
                } => self.send(
                    s,
                    instance,
                    234,
                    action,
                    &[Bool(pressed), Double(local.x), Double(local.y)],
                )?,
                Change::Hover {
                    instance,
                    action,
                    inside,
                    local,
                } => {
                    if let Some(p) = local {
                        self.send(
                            s,
                            instance,
                            160,
                            action,
                            &[Bool(inside), Double(p.x), Double(p.y)],
                        )?;
                    } else {
                        self.send(s, instance, 160, action, &[Bool(inside)])?;
                    }
                }
                Change::Drag {
                    instance,
                    action,
                    report: r,
                } => self.send(
                    s,
                    instance,
                    74,
                    action,
                    &[
                        Double(r.translation.x),
                        Double(r.translation.y),
                        Bool(r.ended),
                        Double(r.grab.x),
                        Double(r.grab.y),
                        Double(r.velocity.x),
                        Double(r.velocity.y),
                        Bool(r.began),
                        modifiers(r.modifiers),
                    ],
                )?,
                Change::Wheel {
                    instance,
                    action,
                    delta,
                    local,
                    phase: p,
                    momentum,
                    time,
                    precise,
                    modifiers: flags,
                    inverted,
                } => {
                    self.send(
                        s,
                        instance,
                        235,
                        action,
                        &[
                            Double(delta.x),
                            Double(delta.y),
                            phase(p),
                            Bool(momentum != Phase::None),
                            Double(local.x),
                            Double(local.y),
                            Double(time),
                            Bool(precise),
                            modifiers(flags),
                            Bool(inverted),
                            phase(momentum),
                        ],
                    )?;
                }
                Change::Focus(id) => {
                    let Some(slot) = super::focus::focused_slot(s)? else {
                        continue;
                    };
                    let name = if let Some(id) = id
                        && target(id)?.control.kind == Kind::Field
                    {
                        super::focus::field_id(s, id)?
                    } else {
                        None
                    };
                    let last = if let Some(Call::Focus(_, text)) =
                        previous_focus.and_then(|i| self.calls.get(i))
                    {
                        text.as_str()
                    } else if let Some(Value::String(id)) = s.state().get(slot.0 as usize) {
                        s.values().string(*id)?
                    } else {
                        ""
                    };
                    if let Some(value) = super::focus::published(name, last) {
                        previous_focus = Some(self.calls.len());
                        self.calls.push(Call::Focus(slot, value.into()));
                    }
                }
                Change::RemoveToken { instance, id } => {
                    if action(properties(s, instance)?, 167).is_some() {
                        self.call(instance, 167, &[id.map_or(Input::Null, Input::Int)]);
                    }
                }
                Change::LeaveHovered => self.calls.push(Call::LeaveHovered),
                Change::RowSwipe(_)
                | Change::ChooseToken { .. }
                | Change::Finger(_)
                | Change::Scroll { .. }
                | Change::ScrollByKey { .. }
                | Change::PressLook(_)
                | Change::HoverContent(_)
                | Change::HoverColor(_)
                | Change::SearchHoverAgain
                | Change::Consumed => (),
            }
        }
        Ok(())
    }

    pub(crate) fn dispatch_accessibility(
        &mut self,
        session: &mut Session<'_>,
        targets: &[Target],
        controls: &mut Controls,
        change: Change,
        tap: Tap,
    ) -> Result<bool> {
        const ON_ACCESSIBILITY_PRESS: u16 = 223;
        const ON_ACCESSIBILITY_ADJUST: u16 = 255;
        let change = match change {
            Change::Activate { instance, .. } | Change::Pick { instance, .. }
                if session.trust() == Trust::App
                    && action(properties(session, instance)?, ON_ACCESSIBILITY_PRESS).is_some() =>
            {
                session.step(&[Event::UserActivation {
                    instance,
                    property: ON_ACCESSIBILITY_PRESS,
                    arguments: &[],
                }])?;
                return Ok(true);
            }
            Change::Adjust {
                instance,
                direction,
            } => {
                if action(properties(session, instance)?, ON_ACCESSIBILITY_ADJUST).is_some() {
                    session.step(&[Event::UserActivation {
                        instance,
                        property: ON_ACCESSIBILITY_ADJUST,
                        arguments: &[Input::Bool(direction > 0)],
                    }])?;
                    return Ok(true);
                }
                let target = targets
                    .get(instance as usize)
                    .ok_or(Error::InvalidReference)?;
                let Some(change) = controls.adjust(instance, target.identity, direction) else {
                    return Ok(false);
                };
                change
            }
            Change::Activate { instance, local: Some(local) } => {
                let kept = targets.get(instance as usize).and_then(|target| controls.kept_side(target.identity));
                kept.map_or(change, |side| Change::Turn { instance, toggle: instance, side: !side, local })
            }
            change => change,
        };
        let dispatched = self.dispatch_input(session, targets, &[change], true, |_, _, _| tap)?;
        self.keep_sides(controls);
        Ok(dispatched)
    }

    pub(super) fn keep_sides(&mut self, controls: &mut Controls) {
        for choice in self.chose.drain(..) {
            controls.switch_choices.retain(|old| old.id != choice.id);
            controls.switch_choices.push(choice);
        }
    }

    pub fn dispatch(
        &mut self,
        session: &mut Session<'_>,
        targets: &[Target],
        changes: &[Change],
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<bool> {
        self.dispatch_input(session, targets, changes, false, tap)
    }

    pub(super) fn dispatch_input(
        &mut self,
        session: &mut Session<'_>,
        targets: &[Target],
        changes: &[Change],
        direct: bool,
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<bool> {
        self.collect(session, targets, changes, tap)?;
        if self.calls.is_empty() {
            return Ok(false);
        }
        let ids: Vec<_> = self.reveal_ids.iter().map(|id| [Input::Text(id)]).collect();
        let links: Vec<_> = self.links.iter().map(|link| [Input::Text(link)]).collect();
        let reports: Vec<_> = self
            .swipe_reports
            .iter()
            .map(|fields| [Input::Record(fields)])
            .collect();
        let items: Vec<_> = self
            .lists
            .iter()
            .map(|list| match list {
                List::Range(range) => range.to_vec(),
                List::Ids(ids) => ids.iter().map(|id| Input::Text(id)).collect(),
            })
            .collect();
        let lists: Vec<_> = items.iter().map(|items| [Input::List(items)]).collect();
        let events: Vec<_> = self
            .calls
            .iter()
            .map(|c| match c {
                Call::SwipeDrag { instance, report } => Event::ActivateWith {
                    instance: *instance,
                    property: 138,
                    arguments: &reports[*report],
                },
                Call::Reveal { instance, text } => Event::ActivateWith {
                    instance: *instance,
                    property: 138,
                    arguments: &ids[*text],
                },
                Call::Link { instance: Some(instance), link } => Event::ActivateWith {
                    instance: *instance,
                    property: ON_LINK,
                    arguments: &links[*link],
                },
                Call::Link { instance: None, link } => Event::Handler(LINK_HANDLER, &links[*link]),
                Call::Write(slot, value) => Event::Set(*slot, *value),
                Call::WriteList(slot, list) => Event::Set(*slot, lists[*list][0]),
                Call::RunList(instance, list) => Event::ActivateWith {
                    instance: *instance,
                    property: 36,
                    arguments: &lists[*list],
                },
                Call::Focus(slot, value) => Event::Set(*slot, Input::Text(value)),
                Call::LeaveHovered => Event::LeaveHovered,
                Call::LeaveFocused => Event::LeaveFocused,
                Call::Run { instance, property, arguments } if direct && matches!(*property, 35 | 36 | 68 | 200 | 234) => Event::UserActivation {
                    instance: *instance,
                    property: *property,
                    arguments: &self.arguments[arguments.clone()],
                },
                Call::Run {
                    instance,
                    property,
                    arguments,
                } => Event::ActivateWith {
                    instance: *instance,
                    property: *property,
                    arguments: &self.arguments[arguments.clone()],
                },
            })
            .collect();
        session.step(&events)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::DecodeProfile, document::decode, model::Trust};

    #[test]
    fn toggle_changes_use_the_latest_binding_and_capture_row_locals() {
        let bytes = b"4c4f4f4d0400050007656e61626c6564047365656e036f6e650374776f0002010102060000050102000101000502000201020201000b0401000312040200020102020b030201000102020903000104040800031e01012403002502000003000200010023030100100002270006020503050428010002000100000001020300000700"
            .chunks_exact(2)
            .map(|hex| u8::from_str_radix(std::str::from_utf8(hex).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        let mut s =
            Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let mut targets = vec![Target::default(); s.instances().len()];
        let id = s
            .instances()
            .iter()
            .rposition(|i| {
                i.properties
                    .slice(s.properties())
                    .unwrap()
                    .iter()
                    .any(|p| p.key == 36)
            })
            .unwrap();
        let c = &mut targets[id].control;
        c.kind = Kind::Toggle;
        c.binding = true;
        c.change = true;
        let mut actions = Actions::default();
        let change = Change::Activate {
            instance: id as u32,
            local: None,
        };
        for (count, expected) in [
            (1, "[two, 1, true, true]"),
            (2, "[two, 1, true, true]"),
            (1, "[two, 1, false, false]"),
        ] {
            assert!(
                actions
                    .dispatch(
                        &mut s,
                        &targets,
                        &[change; 2][..count],
                        |_, _, _| unreachable!()
                    )
                    .unwrap()
            );
            assert_eq!(s.values().text(s.state()[1]).unwrap(), expected);
        }
        let revision = s.revision();
        assert!(
            !actions
                .dispatch(
                    &mut s,
                    &targets,
                    &[Change::Consumed],
                    |_, _, _| unreachable!()
                )
                .unwrap()
        );
        assert_eq!(s.revision(), revision);
    }
}
