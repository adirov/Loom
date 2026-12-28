use super::{Page, Surface};
use crate::{
    access::{self, AccessHost},
    controls::{
        Point,
        characters::Characters,
        hit::HitWalk,
        input_keys::digit,
        keyboard::SHIFT,
        pickers::{TimeKey, TimeValue, time_key},
        typing::{Outcome, Report, Typed},
    },
    layout::{page::TextHost, tree::Kind},
    session::Event,
    values::{Error, Result},
};

const ON_CHANGE: u16 = 36;
const BINDING: u16 = 37;

impl Page<'_> {
    pub fn types_time(&self) -> bool {
        self.focus().is_some_and(|instance| self.layout.time_field(instance).is_some())
    }

    pub(super) fn is_time(&self, instance: u32) -> bool {
        self.session.instances().get(instance as usize).is_some_and(|node| node.kind == Kind::TimePicker as u8)
    }

    pub(super) fn time_part(
        &mut self,
        instance: u32,
        point: Point,
        host: &mut impl TextHost,
    ) -> Result<Option<usize>> {
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        if scene.targets.get(instance as usize).is_none_or(|target| target.control.disabled) {
            return Ok(None);
        }
        let Some(point) = HitWalk::default().local_point(&scene.tree, scene.root, instance, point) else {
            return Ok(None);
        };
        Ok(access::time_layout(&self.session, &self.layout, instance, host)?.and_then(|layout| layout.field(point)))
    }

    pub(super) fn aim_time(
        &mut self,
        part: usize,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Outcome<'static>> {
        if self.layout.time_entry().is_some_and(|entry| entry.select(part)) {
            self.show_time(surface, host)?;
        }
        Ok(Outcome { handled: true, ..Outcome::default() })
    }

    pub(super) fn type_time(
        &mut self,
        instance: u32,
        input: Typed<'_>,
        rules: &impl Characters,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Outcome<'static>> {
        let place = instance as usize;
        let targets = self.interaction.as_ref().ok_or(Error::PageFault)?.view.targets();
        let busy = targets.get(instance as usize).is_some_and(|target| target.control.busy);
        let mut outcome = Outcome::default();
        let Some(entry) = self.layout.time_entry() else { return Ok(outcome) };
        match input {
            Typed::Key { code, flags, .. } if digit(code).is_none() => {
                match time_key(code, flags & SHIFT != 0, busy, true) {
                    TimeKey::Move(right) => {
                        outcome.handled = true;
                        if entry.select(entry.neighbor(right)) {
                            self.show_time(surface, host)?;
                        }
                    }
                    TimeKey::Leave => {
                        self.move_focus(None, surface, host)?;
                        (outcome.handled, outcome.left) = (true, true);
                    }
                    _ => {}
                }
            }
            Typed::Text(text) | Typed::Paste(text) => {
                let typed = entry.type_text(text, busy, true, rules).map_err(|_| Error::InvalidReference)?;
                if let Some(time) = typed {
                    outcome.handled = true;
                    outcome.reports.push((place, Report::Time(time)));
                    if self.reports_edits {
                        return Ok(outcome);
                    }
                    let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
                    let captured = state.controls.capture(&mut self.session);
                    let identity = self.session.instances()[instance as usize].identity;
                    self.change_time(instance, time)?;
                    let stays = self.session.instances().get(instance as usize).is_some_and(|node| node.identity == identity);
                    if stays && access::shown_time(&self.session, instance)? != time {
                        self.host_changed = true;
                    } else {
                        self.present_with_field(surface, host, false, None, Some(captured))?;
                        self.leave_unseen_focus(host)?;
                    }
                }
            }
            _ => {}
        }
        Ok(outcome)
    }

    fn change_time(&mut self, instance: u32, time: TimeValue) -> Result<()> {
        let node = self.session.instances().get(instance as usize).ok_or(Error::InvalidReference)?;
        let props = node.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)?;
        let binding = props.iter().find(|p| p.key == BINDING).and_then(|p| p.binding);
        let changes = props.iter().any(|p| p.key == ON_CHANGE && p.action.is_some());
        time.with_record(|value| {
            let value = [value];
            let set = binding.map(|slot| Event::Set(slot, value[0]));
            let change = changes.then_some(Event::ActivateWith { instance, property: ON_CHANGE, arguments: &value });
            let events: Vec<_> = set.into_iter().chain(change).collect();
            if events.is_empty() {
                return Ok(());
            }
            self.session.step_with_more(&mut self.layout, &events).map(|_| ())
        })
    }

    fn show_time(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        self.layout.redraw();
        let state = self.interaction.as_ref();
        let captured = state.map(|state| state.controls.capture_instances(self.session.instances()));
        self.present_with_field(surface, host, false, None, captured)
    }
}
