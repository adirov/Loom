use super::{Page, Surface};
use crate::{
    access::{AccessHost, has_secret_name},
    controls::{
        Point,
        code_entry::{CodeCells, CodeEntry, CodeKey, code_key},
        hit::HitWalk,
        input_keys::navigation,
        secret,
        typing::{Outcome, Report, Typed},
    },
    display::DecimalCharacters,
    layout::{page::TextHost, tree::Kind},
    model::Frame,
    session::{Event, Input},
    values::{Error, Result},
};

const ON_TAP: u16 = 35;
const ON_CHANGE: u16 = 36;
const BINDING: u16 = 37;
const TAB: u16 = 48;

impl Page<'_> {
    pub fn take_code_cells(&mut self, id: crate::identity::InstanceId, cells: &[Option<u8>]) -> Result<()> {
        self.layout.ensure_by_identity();
        let Some(element) = self.layout.live(id) else { return Ok(()) };
        let instance = self.layout.instance_of(element);
        if !self.is_code(instance) || crate::access::is_secret(&self.session, instance)?
            || crate::controls::field_capture::protected_ancestor(&self.session, instance as usize)
        {
            return Ok(());
        }
        let mut entry = self.layout.typed_code(&self.session, instance)?;
        if entry.cells().len() != cells.len() || !entry.cells().iter().flatten().eq(cells.iter().flatten()) {
            return Ok(());
        }
        if entry.cells() != cells {
            for (i, &digit) in cells.iter().enumerate() {
                entry.set(digit, i);
            }
            self.layout.keep_code(&self.session, instance, &entry);
            self.framed_at = None;
            self.show_rows_again();
        }
        Ok(())
    }

    pub fn code_caret(&mut self, offset: Option<usize>) -> Option<(usize, Frame)> {
        let instance = self.focus().filter(|&instance| self.is_code(instance))?;
        let entry = self.layout.typed_code(&self.session, instance).ok()?;
        let caret = offset.unwrap_or(entry.caret());
        let frame = self.control_frame(instance).ok()?;
        let cell = CodeCells::new(frame, entry.cells().len() as u8).frames().nth(entry.cell(caret))?;
        Some((caret, cell))
    }

    pub(super) fn is_code(&self, instance: u32) -> bool {
        self.session.instances().get(instance as usize).is_some_and(|node| node.kind == Kind::CodeField as u8)
    }

    pub(super) fn code_cell(&mut self, instance: u32, point: Point) -> Result<Option<usize>> {
        let count = self.layout.element(instance as usize).map_or(1, |e| self.layout.layout.tree.style(e).columns.max(1));
        let scene = self.interaction.as_mut().and_then(|state| state.view.scene()).ok_or(Error::PageFault)?;
        let node = scene.tree.nodes.get(instance as usize).ok_or(Error::InvalidReference)?;
        let frame = Frame { x: 0., y: 0., ..node.frame };
        let point = HitWalk::default().point_inside(&scene.tree, scene.root, instance, point);
        Ok(point.and_then(|point| CodeCells::new(frame, count).index(point)))
    }

    pub(super) fn acts_around(&self, instance: u32) -> bool {
        let instances = self.session.instances();
        let targets = self.interaction.as_ref().map_or(&[][..], |state| state.view.targets());
        let parent = |id: &u32| instances.get(*id as usize).and_then(|node| node.parent);
        std::iter::successors(parent(&instance), parent).any(|id| targets.get(id as usize).is_some_and(|target| target.control.interactive()))
    }

    pub(super) fn pick_cell(
        &mut self,
        instance: u32,
        cell: usize,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Outcome<'static>> {
        let mut entry = self.layout.typed_code(&self.session, instance)?;
        entry.focused = Some(cell);
        self.show_code(instance, &entry, surface, host)?;
        Ok(Outcome { handled: true, ..Outcome::default() })
    }

    pub(super) fn type_code(
        &mut self,
        mut instance: u32,
        input: Typed<'_>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Outcome<'static>> {
        let targets = self.interaction.as_ref().ok_or(Error::PageFault)?.view.targets();
        let control = targets.get(instance as usize).ok_or(Error::InvalidReference)?.control;
        let is_open = !control.disabled && !control.busy;
        let mut entry = self.layout.typed_code(&self.session, instance)?;
        let mut outcome = Outcome { handled: true, ..Outcome::default() };
        let digits = |text| CodeEntry::sanitized(&DecimalCharacters, text, usize::MAX).map_err(|_| Error::InvalidReference);
        match input {
            Typed::Key { code, letter, flags } => {
                let name = if code == TAB { Some("tab") } else { navigation(code).or(letter) };
                match code_key(name, flags, control.disabled, control.busy) {
                    CodeKey::Delete => {
                        let cell = entry.focused.unwrap_or_default();
                        let deletes = entry.set(None, cell);
                        entry.focused = Some(cell.saturating_sub(1));
                        if deletes {
                            self.tell_code(instance, &entry, "delete", surface, host, &mut outcome)?;
                        } else {
                            self.show_code(instance, &entry, surface, host)?;
                        }
                    }
                    CodeKey::Move(right) => {
                        let Some((next, submits)) = entry.move_focus(right) else { return Ok(outcome) };
                        entry.focused = Some(next);
                        self.show_code(instance, &entry, surface, host)?;
                        if submits && is_open {
                            self.submit_code(instance, entry, surface, host, &mut outcome)?;
                        }
                    }
                    CodeKey::Submit => self.submit_code(instance, entry, surface, host, &mut outcome)?,
                    CodeKey::Refuse => self.refuse_code(instance, &entry, surface, host, &mut outcome)?,
                    CodeKey::Close => {
                        self.move_focus(None, surface, host)?;
                        outcome.left = true;
                    }
                    CodeKey::Leave | CodeKey::Ignore => outcome.handled = false,
                }
            }
            Typed::Text(text) | Typed::Replace { text, marked: None, .. } if is_open && !text.is_empty() => {
                let digits = digits(text)?;
                if digits.is_empty() {
                    self.refuse_code(instance, &entry, surface, host, &mut outcome)?;
                }
                for digit in digits.bytes() {
                    let Some(cell) = entry.focused else { break };
                    entry.set(Some(digit - b'0'), cell);
                    let (next, submits) = entry.advance(cell);
                    entry.focused = Some(next.unwrap_or(cell));
                    let Some(at) = self.tell_code(instance, &entry, "type", surface, host, &mut outcome)? else { break };
                    instance = at;
                    entry = self.layout.typed_code(&self.session, instance)?;
                    if submits {
                        self.submit_code(instance, entry, surface, host, &mut outcome)?;
                        break;
                    }
                    let target = self.interaction.as_ref().and_then(|state| state.view.targets().get(instance as usize));
                    if target.is_none_or(|t| t.control.disabled) {
                        break;
                    }
                }
            }
            Typed::Paste(text) if is_open => {
                let digits = digits(text)?;
                if apply_paste(&mut entry, &digits)
                    && let Some(instance) = self.tell_code(instance, &entry, "paste", surface, host, &mut outcome)?
                {
                    let entry = self.layout.typed_code(&self.session, instance)?;
                    self.submit_code(instance, entry, surface, host, &mut outcome)?;
                }
            }
            Typed::Focus(..) => {}
            _ => outcome.handled = false,
        }
        Ok(outcome)
    }

    fn show_code(
        &mut self,
        instance: u32,
        entry: &CodeEntry,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        self.layout.keep_code(&self.session, instance, entry);
        let captured = self.interaction.as_ref().map(|state| state.controls.capture_instances(self.session.instances()));
        self.present_with_field(surface, host, false, None, captured)
    }

    fn refuse_code(
        &mut self,
        instance: u32,
        entry: &CodeEntry,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        outcome: &mut Outcome<'_>,
    ) -> Result<()> {
        outcome.refused = true;
        if let Some((element, cell)) = self.layout.element(instance as usize).zip(entry.focused) {
            self.layout.signs.shake_cell(element, cell);
        }
        self.show_code(instance, entry, surface, host)
    }

    pub(super) fn has_empty_cell(&mut self, instance: u32) -> Result<bool> {
        Ok(self.is_code(instance) && self.layout.typed_code(&self.session, instance)?.first_empty().is_some())
    }

    pub(super) fn shake_empty_cell(
        &mut self,
        instance: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let mut entry = self.layout.typed_code(&self.session, instance)?;
        entry.focused = entry.first_empty();
        self.refuse_code(instance, &entry, surface, host, &mut Outcome::default())
    }

    fn submit_code(
        &mut self,
        instance: u32,
        mut entry: CodeEntry,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        outcome: &mut Outcome<'_>,
    ) -> Result<()> {
        if let Some(cell) = entry.first_empty() {
            entry.focused = Some(cell);
            if let Some(element) = self.layout.element(instance as usize) {
                self.layout.signs.shake_cell(element, cell);
            }
            return self.show_code(instance, &entry, surface, host);
        }
        let code = entry.code();
        let sent = if has_secret_name(&self.session, instance)? { Input::Null } else { Input::Text(&code) };
        outcome.reports.push((instance as usize, Report::Submit(code.clone())));
        let identity = self.session.instances()[instance as usize].identity;
        if !self.run_field(instance, &[(ON_TAP, sent)], None, surface, host)? {
            self.rebind_code_reports(identity, outcome);
        }
        Ok(())
    }

    fn rebind_code_reports(&self, identity: crate::identity::InstanceId, outcome: &mut Outcome<'_>) -> Option<u32> {
        let Some(at) = self.layout.mounted_instance(identity) else {
            outcome.reports.clear();
            return None;
        };
        for (index, _) in &mut outcome.reports { *index = at as usize; }
        Some(at)
    }

    fn tell_code(
        &mut self,
        instance: u32,
        entry: &CodeEntry,
        kind: &'static str,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        outcome: &mut Outcome<'_>,
    ) -> Result<Option<u32>> {
        self.layout.keep_code(&self.session, instance, entry);
        let identity = self.session.instances()[instance as usize].identity;
        let code = entry.code();
        if self.layout.names_draft(&self.session, instance)? {
            self.layout.keep_draft(&self.session, instance, &code)?;
            self.layout.codes.iter_mut().filter(|typed| typed.identity == identity).for_each(|typed| typed.is_draft = true);
        }
        outcome.reports.push((instance as usize, Report::Code(code.clone(), kind)));
        let mut told = [("code", Input::Text(&code)), ("kind", Input::Text(kind))];
        if has_secret_name(&self.session, instance)? {
            told = secret::Report::new(&code, kind).fields();
        }
        let stayed = self.run_field(instance, &[(ON_CHANGE, Input::Record(&told))], Some(&code), surface, host)?;
        let current = if stayed { Some(instance) } else { self.rebind_code_reports(identity, outcome) };
        let Some(at) = current.filter(|&at| self.focus() == Some(at)) else { return Ok(None) };
        let target = self.interaction.as_ref().and_then(|state| state.view.targets().get(at as usize));
        Ok(target.filter(|t| !t.control.busy).map(|_| at))
    }

    pub fn write_host_field(&mut self, identity: crate::identity::InstanceId, text: &str, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        let Some(at) = self.layout.mounted_instance(identity) else { return Ok(false) };
        let item = self.session.instances().get(at as usize).ok_or(Error::InvalidReference)?;
        let kind = Kind::from_code(item.kind);
        if !matches!(kind, Some(Kind::TextField | Kind::SearchField | Kind::TokenField)) || !self.tab_visible(at) {
            return Ok(false);
        }
        self.session.step(&[])?;
        let draft;
        let text = if kind == Some(Kind::SearchField) && !crate::access::is_secret(&self.session, at)? {
            use crate::controls::{field::clean, search::query};
            draft = clean(text, false);
            let next = query(&draft);
            let changed = query(&self.layout.content(&self.session, at)?.0) != next;
            self.layout.keep_draft(&self.session, at, &draft)?;
            if let Some(e) = self.layout.element(at as usize) {
                self.layout.layout.tree.invalidate_from(e);
            }
            if !changed {
                self.run_field(at, &[], None, surface, host)?;
                return Ok(true);
            }
            next
        } else { text };
        self.run_field(at, &[(ON_CHANGE, Input::Text(text))], Some(text), surface, host)?;
        Ok(true)
    }

    pub(super) fn run_field(
        &mut self,
        instance: u32,
        actions: &[(u16, Input<'_>)],
        text: Option<&str>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let captured = self.interaction.as_mut().ok_or(Error::PageFault)?.controls.capture(&mut self.session);
        let node = self.session.instances().get(instance as usize).ok_or(Error::InvalidReference)?;
        let props = node.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)?;
        let identity = node.identity;
        let binding = props.iter().find(|p| p.key == BINDING).and_then(|p| p.binding);
        let set = binding.zip(text).map(|(slot, text)| Event::Set(slot, Input::Text(text)));
        let acts = |property| props.iter().any(|p| p.key == property && p.action.is_some());
        let actions = actions.iter().filter(|action| acts(action.0));
        let actions = actions.map(|(property, value)| Event::ActivateWith { instance, property: *property, arguments: std::slice::from_ref(value) });
        let events: Vec<_> = set.into_iter().chain(actions).collect();
        if !events.is_empty() {
            self.session.step_with_more(&mut self.layout, &events)?;
        }
        self.present_with_field(surface, host, false, None, Some(captured))?;
        self.leave_unseen_focus(host)?;
        Ok(self.session.instances().get(instance as usize).is_some_and(|node| node.identity == identity))
    }
}

fn apply_paste(entry: &mut CodeEntry, digits: &str) -> bool {
    if digits.is_empty() || digits.len() != entry.cells().len() {
        return false;
    }
    for (cell, digit) in digits.bytes().enumerate() {
        entry.set(Some(digit - b'0'), cell);
    }
    entry.focused = Some(digits.len() - 1);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_ignores_empty_code_entry_without_underflow() {
        let mut entry = CodeEntry::default();
        assert!(!apply_paste(&mut entry, ""));
        assert!(entry.cells().is_empty());
        assert_eq!(entry.focused, None);
    }

    #[test]
    fn paste_fills_matching_cells_and_ignores_mismatch() {
        let mut entry = CodeEntry::default();
        entry.resize(3).unwrap();
        assert!(!apply_paste(&mut entry, ""));
        assert!(!apply_paste(&mut entry, "70"));
        assert_eq!(entry.code(), "");
        assert!(apply_paste(&mut entry, "708"));
        assert_eq!(entry.cells(), [Some(7), Some(0), Some(8)]);
        assert_eq!(entry.focused, Some(2));
    }
}
