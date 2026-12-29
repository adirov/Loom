use super::{Page, Surface};
use crate::{
    access::AccessHost,
    controls::{
        actions::Tap,
        input_keys::navigation,
        keyboard::{COMMAND, OPTION, SHIFT},
        token_input,
        typing::Typed,
    },
    layout::page::TextHost,
    values::{Error, Result},
};

impl Page<'_> {
    pub(super) fn step_token(&mut self, instance: u32, input: Typed<'_>, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        let Typed::Key { code, flags, .. } = input else { return Ok(false) };
        let name = match navigation(code) {
            _ if flags & (OPTION | COMMAND) != 0 => return Ok(false),
            Some("delete") => "backspace",
            Some(name @ ("left" | "right")) if flags & SHIFT == 0 => name,
            _ => return Ok(false),
        };
        if !self.layout.has_tokens(&self.session, instance) {
            return Ok(false);
        }
        self.layout.measure_tokens(&self.session, host)?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let mut changes = Vec::new();
        if !token_input::key(&mut self.layout, &self.session, &scene, name, &mut changes)? {
            return Ok(false);
        }
        let captured = state.controls.capture(&mut self.session);
        self.session.project(|session| state.actions.dispatch(session, state.view.targets(), &changes, |_, _, _| Tap::default()))?;
        self.present_with_field(surface, host, false, None, Some(captured))?;
        self.leave_unseen_focus(host)?;
        Ok(true)
    }
}
