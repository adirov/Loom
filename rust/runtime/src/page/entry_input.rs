use super::{Page, Surface};
use crate::{
    access::AccessHost,
    controls::{
        Point,
        characters::Characters,
        hit::HitWalk,
        input_keys::navigation,
        key_entry::{Action, Entry, Style, desktop_key, markers},
        keyboard::SHIFT,
        typing::{Outcome, Press, Report, Typed},
    },
    layout::{page::TextHost, tree::Kind},
    model::{Frame, Value},
    session::Instance,
    values::{Error, Result},
};

const TEXT: u16 = 0;
const MARKERS: u16 = 66;

impl Page<'_> {
    pub fn entry_frame(&mut self) -> Option<Frame> {
        let instance = self.focus().filter(|&instance| self.is_entry(instance))?;
        Some(self.control_frame(instance).unwrap_or_default())
    }

    pub(super) fn focus(&self) -> Option<u32> {
        self.interaction.as_ref().and_then(|state| state.controls.focus)
    }

    pub(super) fn is_entry(&self, instance: u32) -> bool {
        self.session.instances().get(instance as usize).is_some_and(|node| node.kind == Kind::KeyEntry as u8)
    }

    pub(super) fn field_place(&self, instance: u32) -> usize {
        let is_picker = |node: &&Instance| [Kind::TimePicker as u8, Kind::KeyEntry as u8].contains(&node.kind);
        self.session.instances()[..instance as usize].iter().filter(is_picker).count()
    }

    pub fn turn_entry(&mut self) -> Vec<(usize, Report<'static>)> {
        let next = self.focus().filter(|&instance| self.is_entry(instance));
        let next = next.map(|instance| (instance, self.session.instances()[instance as usize].identity));
        let Some(state) = &mut self.interaction else { return Vec::new() };
        let before = std::mem::replace(&mut state.entry, next.map(|(_, identity)| identity));
        if before == state.entry {
            return Vec::new();
        }
        let left = before.and_then(|identity| {
            self.session.instances().iter().position(|node| node.identity == identity).map(|at| (at as u32, false))
        });
        let entered = next.map(|(instance, _)| (instance, true));
        let turned = left.into_iter().chain(entered);
        turned.map(|(instance, on)| (self.field_place(instance), Report::Entry(Action::Focus(on)))).collect()
    }

    pub(super) fn point_entry(&mut self, instance: u32, kind: &'static str, press: Press, was_focused: bool) -> Result<Outcome<'static>> {
        let mut outcome = Outcome { handled: true, ..Outcome::default() };
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        if kind == "click" {
            state.entry_clicks = press.clicks;
        }
        let clicks = state.entry_clicks;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let control = scene.targets.get(instance as usize).ok_or(Error::InvalidReference)?.control;
        let at = HitWalk::default().point_inside(&scene.tree, scene.root, instance, press.point);
        if let Some(at) = at.filter(|_| !control.disabled && !control.busy) {
            let action = Action::Pointer { kind, at, clicks, shift: press.extends, was_focused };
            outcome.reports.push((self.field_place(instance), Report::Entry(action)));
        }
        Ok(outcome)
    }

    pub(super) fn type_entry<'t>(
        &mut self,
        instance: u32,
        input: Typed<'t>,
        rules: &impl Characters,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Outcome<'t>> {
        let action = match input {
            Typed::Drag(press) => return self.point_entry(instance, "drag", press, true),
            Typed::Text(text) | Typed::Replace { text, marked: None, .. } => Action::Text("insert", text),
            Typed::Paste(text) => Action::Text("paste", text),
            Typed::Key { code, letter, flags } => match navigation(code).or(letter) {
                Some("c") => return Ok(Outcome { copied: self.entry(instance, rules)?.0.copied(), ..Outcome::default() }),
                Some("a" | "x") if letter == Some("a") => Action::Command("selectAll", false),
                Some(name) => desktop_key(name, flags),
                None => Action::Ignored,
            },
            _ => Action::Ignored,
        };
        if action == Action::Pass {
            self.move_focus(None, surface, host)?;
            return Ok(Outcome { handled: true, left: true, ..Outcome::default() });
        }
        let (entry, busy) = self.entry(instance, rules)?;
        let action = entry.action(action, busy);
        if action == Action::Ignored {
            return Ok(Outcome::default());
        }
        let place = self.field_place(instance);
        if action == Action::Submit {
            let reports = vec![(place, Report::Submit(entry.text().to_owned()))];
            return Ok(Outcome { handled: true, reports, ..Outcome::default() });
        }
        let copied = (action == Action::Command("cut", false)).then(|| entry.copied()).flatten();
        let reports = vec![(place, Report::Entry(action))];
        Ok(Outcome { handled: true, copied, reports, ..Outcome::default() })
    }

    fn entry(&self, instance: u32, rules: &impl Characters) -> Result<(Entry, bool)> {
        let node = self.session.instances().get(instance as usize).ok_or(Error::InvalidReference)?;
        let props = node.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)?;
        let values = self.session.values();
        let last = |key| props.iter().rev().find(|p| p.key == key && p.action.is_none()).map_or(Value::Null, |p| p.value);
        let mut text = String::new();
        values.write_text(last(TEXT), &mut text)?;
        let state = self.interaction.as_ref().ok_or(Error::PageFault)?;
        let control = state.view.targets().get(instance as usize).ok_or(Error::InvalidReference)?.control;
        let style = Style { text: &text, markers: markers(values, last(MARKERS))?, locked: control.disabled, ..Style::default() };
        let mut entry = Entry::default();
        entry.show(rules, style).map_err(|_| Error::InvalidReference)?;
        Ok((entry, control.busy))
    }
}
