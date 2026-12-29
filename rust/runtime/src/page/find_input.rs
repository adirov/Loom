use super::{Page, Surface};
use crate::{
    access::AccessHost,
    controls::{
        characters::Characters,
        input_keys::System,
        typing::{Found, InputTarget, Outcome, Rows, Typed},
    },
    layout::{page::TextHost, tree::Kind},
    values::{Error, Result},
};

impl Page<'_> {
    fn find_target(&mut self, input: InputTarget<'_>) -> Result<Option<u32>> {
        self.sync_controls()?;
        let targets = self.interaction.as_ref().ok_or(Error::PageFault)?.view.targets();
        let instances = self.session.instances();
        for (index, target) in targets.iter().enumerate() {
            let kind = instances.get(index).and_then(|node| Kind::from_code(node.kind));
            let takes = matches!(kind, Some(Kind::TextField | Kind::SearchField | Kind::TokenField | Kind::TimePicker | Kind::KeyEntry | Kind::CodeField));
            let Some(e) = self.layout.element(index).filter(|_| takes && !target.control.disabled) else { continue };
            if self.layout.is_left_out(e, true) {
                continue;
            }
            let name = match input {
                InputTarget::Mounted(id) if self.layout.identity(e) == id => return Ok(Some(index as u32)),
                InputTarget::Mounted(_) => continue,
                InputTarget::Name(name) => name,
            };
            let parent = |id: &u32| instances.get(*id as usize).and_then(|node| node.parent);
            for id in std::iter::successors(Some(index as u32), parent) {
                let Some(e) = self.layout.element(id as usize) else { continue };
                if name.is_empty() || self.layout.carries(&self.session, e, name)? {
                    return Ok(Some(index as u32));
                }
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn find_input(
        &mut self,
        input: InputTarget<'_>,
        found: Found,
        rules: &impl Characters,
        rows: &Rows,
        system: System,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Outcome<'static>> {
        let Some(mut instance) = self.find_target(input)? else { return Ok(Outcome::default()) };
        if found == Found::EmptyCell && !self.has_empty_cell(instance)? {
            return Ok(Outcome::default());
        }
        let mut stored = None;
        let is_new = self.focus() != Some(instance);
        if is_new {
            if self.field_edit().is_some_and(|edit| edit.marked().is_some()) {
                stored = self.type_in(Typed::Unmark, rules, rows, system, surface, host)?.stored;
                let Some(again) = self.find_target(input)? else { return Ok(Outcome { stored, ..Outcome::default() }) };
                instance = again;
            }
            let identity = self.session.instances().get(instance as usize).ok_or(Error::InvalidReference)?.identity;
            self.move_focus(Some(instance), surface, host)?;
            self.sync_controls()?;
            if let Some(state) = &mut self.interaction {
                state.typing = None;
            }
            let Some(moved) = self.layout.mounted_instance(identity) else { return Ok(Outcome { stored, ..Outcome::default() }) };
            instance = moved;
        }
        if self.focus() != Some(instance) {
            return Ok(Outcome { stored, ..Outcome::default() });
        }
        if self.is_time(instance) && is_new {
            self.aim_time(0, surface, host)?;
        } else if found == Found::EmptyCell {
            self.shake_empty_cell(instance, surface, host)?;
        } else if !self.is_time(instance) && !self.is_code(instance) && !self.is_entry(instance) {
            let input = if found == Found::All { Typed::Select([0, usize::MAX]) } else { Typed::Unmark };
            self.type_in(input, rules, rows, system, surface, host)?;
        }
        Ok(Outcome { handled: true, stored, ..Outcome::default() })
    }
}
