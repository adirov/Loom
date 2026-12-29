use super::{page::PageLayout, style::flag, tree::Kind as Element};
use crate::controls::{
    code_entry::{CodeEntry, TypedCode},
    field::TextEdit,
    field_display::{ActiveField, Blink, FieldUpdate},
    field_label::mask,
    input_keys::System,
    typing::Typing,
    pickers::{TimeKey, TimePicker, TimeValue, time_key_name},
    token_input::{TokenKey, takes_removal, token_keys},
};
use crate::{
    controls::{focus::Ring, page::ControlPage, widgets::Kind},
    display::{Command, DecimalCharacters, FRAME, Scene, Shell, Step, Stroke},
    identity::InstanceId,
    model::Value,
    session::{Event, Input, Session},
    values::Result,
};

pub const SEARCH_SLIDE: f64 = 0.2;

#[derive(PartialEq)]
pub(crate) enum FocusOutline {
    Ring {
        instance: u32,
        element: u32,
        ring: Ring,
    },
    Field {
        instance: u32,
        active: Box<ActiveField>,
    },
    Time {
        instance: u32,
        identity: InstanceId,
        entry: TimePicker,
    },
    Code {
        instance: u32,
        identity: InstanceId,
        text: String,
        caret: usize,
    },
}

impl PageLayout {
    pub fn focus_outline(
        &mut self,
        session: &Session<'_>,
        focus: Option<u32>,
        controls: &mut ControlPage,
    ) -> Result<()> {
        self.focus_outline_at(session, focus, controls, 0., None, None, None).map(drop)
    }

    pub fn focus_outline_in_window(
        &mut self,
        session: &Session<'_>,
        focus: Option<u32>,
        controls: &mut ControlPage,
        key_window: bool,
    ) -> Result<()> {
        self.focus_outline_at(session, focus, controls, 0., None, Some(key_window), None).map(drop)
    }

    pub fn field_time(&self) -> Option<f64> {
        self.movers.time
    }

    pub fn is_still(&self) -> bool {
        self.movers.is_calm
    }

    pub fn active_field(&self, index: u32) -> Option<&ActiveField> {
        match self.outline.as_ref()? {
            FocusOutline::Field { instance, active } if *instance == index => Some(active),
            _ => None,
        }
    }

    pub(crate) fn follow_field_text(&mut self, typing: &mut Typing, rules: &impl crate::controls::characters::Characters) -> Result<()> {
        let Some(FocusOutline::Field { active, .. }) = &mut self.outline else { return Ok(()) };
        let edit = &typing.editor.edit;
        let text = active.edit.text();
        if typing.identity != active.identity || typing.secure() || edit.marked().is_some()
            || std::ptr::eq(text, edit.text()) || text == edit.text() { return Ok(()) }
        typing.follow(rules, text).map_err(|_| crate::values::Error::InvalidReference)?;
        let edit = &typing.editor.edit;
        if active.edit.selection() != edit.selection() {
            active.edit.select(edit.anchor(), edit.caret());
            self.redraw();
        }
        Ok(())
    }

    pub(crate) fn takes_typing(&self) -> bool {
        self.outline.as_ref().is_some_and(|outline| !matches!(outline, FocusOutline::Ring { .. }))
    }

    pub fn focused_field(&self) -> Option<(u32, &ActiveField)> {
        match self.outline.as_ref()? {
            FocusOutline::Field { instance, active } => Some((*instance, active)),
            _ => None,
        }
    }

    pub(crate) fn place_token(&mut self, index: u32, token: Option<TokenKey>) -> bool {
        match &mut self.outline {
            Some(FocusOutline::Field { instance, active }) if *instance == index => {
                active.put_token(token);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn drop_token(&mut self, index: u32) {
        if let Some(FocusOutline::Field { instance, active }) = &mut self.outline
            && *instance == index
        {
            active.token = None;
            self.redraw();
        }
    }

    pub fn time_field(&self, index: u32) -> Option<usize> {
        match self.outline.as_ref()? {
            FocusOutline::Time { instance, entry, .. } if *instance == index => entry.focused,
            _ => None,
        }
    }

    pub(crate) fn time_entry(&mut self) -> Option<&mut TimePicker> {
        match &mut self.outline {
            Some(FocusOutline::Time { entry, .. }) => Some(entry),
            _ => None,
        }
    }

    pub(crate) fn tab_in_time(&mut self, forward: bool) -> bool {
        let moved = self.time_entry().is_some_and(|entry| !entry.tabs_out(forward) && entry.select(entry.neighbor(forward)));
        if moved {
            self.redraw();
        }
        moved
    }

    pub fn active_code(&self, index: u32) -> Option<(&str, usize)> {
        match self.outline.as_ref()? {
            FocusOutline::Code { instance, text, caret, .. } if *instance == index => Some((text, *caret)),
            _ => None,
        }
    }

    pub(crate) fn typed_code(&mut self, session: &Session<'_>, instance: u32) -> Result<CodeEntry> {
        let identity = session.instances()[instance as usize].identity;
        if !self.codes.iter().any(|code| code.identity == identity) {
            self.codes.push(TypedCode { identity, entry: CodeEntry::default(), is_draft: false, is_focused: false });
        }
        self.follow_code(session, instance)?;
        Ok(self.codes.iter().find(|code| code.identity == identity).map(|code| code.entry.clone()).unwrap_or_default())
    }

    pub(crate) fn keep_code(&mut self, session: &Session<'_>, instance: u32, entry: &CodeEntry) {
        let identity = session.instances()[instance as usize].identity;
        if let Some(code) = self.codes.iter_mut().find(|code| code.identity == identity) {
            code.entry.clone_from(entry);
        }
        self.redraw();
    }

    fn follow_code(&mut self, session: &Session<'_>, instance: u32) -> Result<Option<(String, usize)>> {
        let node = &session.instances()[instance as usize];
        let Some(at) = self.codes.iter().position(|code| code.identity == node.identity) else { return Ok(None) };
        let props = node.properties.slice(session.properties()).ok_or(crate::values::Error::InvalidReference)?;
        let is_bound = props.iter().any(|p| p.key == 37 && p.binding.is_some());
        let text = self.content(session, instance)?.0;
        let count = self.element(instance as usize).map_or(1, |e| self.layout.tree.style(e).columns.max(1));
        let TypedCode { entry, is_focused, .. } = &mut self.codes[at];
        let is_active = std::mem::replace(is_focused, true);
        let _ = entry.resize(i32::from(count));
        if is_bound || !is_active {
            let _ = entry.show(&DecimalCharacters, &text);
        }
        if !is_active || entry.focused.is_none() {
            entry.focused = Some(entry.resting_focus());
        }
        Ok(Some((entry.code(), entry.caret())))
    }

    pub fn closes_field(&self, controls: &ControlPage, instance: u32) -> bool {
        controls.targets().get(instance as usize).is_some_and(|target| target.control.disabled)
            && self.element(instance as usize).is_some_and(|e| {
                matches!(
                    self.layout.tree.n(e).kind,
                    Element::TextField | Element::SearchField | Element::TokenField | Element::TimePicker
                )
            })
    }

    pub fn move_time_field(&mut self, key: &str, busy: bool, enabled: bool) -> bool {
        let moved = match (&mut self.outline, time_key_name(key, false, busy, enabled)) {
            (Some(FocusOutline::Time { entry, .. }), TimeKey::Move(right)) => {
                entry.select(entry.neighbor(right))
            }
            _ => false,
        };
        if moved {
            self.redraw();
        }
        moved
    }
    pub fn search_is_open(&self, instance: u32, identity: InstanceId) -> bool {
        self.search_focus(instance, identity).0
    }

    pub(crate) fn search_focus(&self, instance: u32, identity: InstanceId) -> (bool, Option<&ActiveField>) {
        let active = self.active_field(instance);
        (active.is_some() || self.open_searches.contains(&identity), active)
    }

    pub fn search_is_loading(&self, e: u32) -> bool {
        self.effects.get(&e).is_some_and(|effects| effects.loading)
            && !self.layout.tree.style(e).has(flag::BARE_SEARCH)
            && self.instance(e).is_some_and(|index| self.search_is_open(index, self.identity(e)))
    }

    fn follow_searches(&mut self, session: &Session<'_>, focus: Option<u32>) -> Result<()> {
        let focused = focus.and_then(|index| session.instances().get(index as usize)).map(|node| node.identity);
        let left = match &self.outline {
            Some(FocusOutline::Field { active, .. }) if focused != Some(active.identity) => Some(active.identity),
            _ => None,
        };
        if left.is_none() && self.open_searches.is_empty() {
            return Ok(());
        }
        let mut open = Vec::new();
        for id in self.open_searches.iter().copied().chain(left.filter(|id| !self.open_searches.contains(id))) {
            if let Some(e) = self.live(id)
                && focused != Some(id)
                && self.layout.tree.n(e).kind == Element::SearchField
                && !self.is_hidden(e)
                && let Some(instance) = self.instance(e)
                && !self.content(session, instance)?.0.is_empty()
            {
                open.push(id);
            }
        }
        if open != self.open_searches {
            self.open_searches = open;
            self.redraw();
        }
        Ok(())
    }

    pub(crate) fn outlined_at(&mut self, now: f64, revision: u64) {
        let (at, before_step, latest) = self.outlined;
        let known = if at == now { before_step } else { latest };
        self.outlined = (now, if latest == 0 { revision } else { known }, revision);
    }

    fn search_opens(&self) -> (Option<InstanceId>, Vec<InstanceId>) {
        let active = match &self.outline {
            Some(FocusOutline::Field { active, .. }) => Some(active.identity),
            _ => None,
        };
        (active, self.open_searches.clone())
    }

    pub(crate) fn focus_outline_at(
        &mut self,
        session: &Session<'_>,
        focus: Option<u32>,
        controls: &mut ControlPage,
        time: f64,
        update: Option<FieldUpdate<'_>>,
        window: Option<bool>,
        typing: Option<(&mut Typing, System)>,
    ) -> Result<Vec<Event<'static>>> {
        if focus.is_none() && self.outline.is_none() && self.open_searches.is_empty() && self.search_turns.is_empty() {
            self.move_focus_outline(session, focus, controls, time, update, window, typing)?;
            return Ok(Vec::new());
        }
        self.search_turns.retain(|&(_, start)| time < start + SEARCH_SLIDE);
        let before = self.search_opens();
        self.move_focus_outline(session, focus, controls, time, update, window, typing)?;
        let after = self.search_opens();
        let (at, before_step, latest) = self.outlined;
        let same_data = session.revision() == if at == time { before_step } else { latest };
        if before == after {
            return Ok(Vec::new());
        }
        let mut changes = Vec::new();
        let mut notify = |id, arguments: &'static [Input<'static>]| {
            if let Some(instance) = self.mounted_instance(id)
                && let Some(item) = session.instances().get(instance as usize)
                && let Some(props) = item.properties.slice(session.properties())
                && props.iter().any(|p| p.key == 204 && p.action.is_some())
            {
                changes.push(Event::ActivateWith { instance, property: 204, arguments });
            }
        };
        for id in before.0.into_iter().chain(before.1.iter().copied()) {
            if after.0 == Some(id) { continue; }
            if !after.1.contains(&id) {
                notify(id, &[Input::Bool(false), Input::Bool(false), Input::Bool(true)]);
            } else if before.0 == Some(id) {
                notify(id, &[Input::Bool(true), Input::Bool(false), Input::Bool(true)]);
            }
        }
        if let Some(id) = after.0.filter(|_| before.0 != after.0) {
            notify(id, &[Input::Bool(true), Input::Bool(true), Input::Bool(true)]);
        }
        if self.native_loops {
            return Ok(changes);
        }
        let holds = |all: &(Option<InstanceId>, Vec<InstanceId>), id| all.0 == Some(id) || all.1.contains(&id);
        for id in [&before, &after].into_iter().flat_map(|all| all.0.iter().chain(&all.1).copied()) {
            let Some(e) = self.live(id).filter(|&e| {
                self.layout.tree.n(e).kind == Element::SearchField && !self.layout.tree.style(e).has(flag::BARE_SEARCH)
            }) else {
                continue;
            };
            let moves = !same_data || match self.instance(e) {
                Some(instance) => self.content(session, instance)?.0.is_empty(),
                None => false,
            };
            if moves && holds(&before, id) != holds(&after, id) {
                self.search_turns.retain(|turn| turn.0 != id);
                self.search_turns.push((id, time));
            }
        }
        Ok(changes)
    }

    fn move_focus_outline(
        &mut self,
        session: &Session<'_>,
        focus: Option<u32>,
        controls: &mut ControlPage,
        time: f64,
        update: Option<FieldUpdate<'_>>,
        window: Option<bool>,
        typing: Option<(&mut Typing, System)>,
    ) -> Result<()> {
        self.follow_searches(session, focus)?;
        let held = focus.and_then(|instance| session.instances().get(instance as usize)).map(|node| node.identity);
        self.codes.iter_mut().for_each(|code| code.is_focused &= held == Some(code.identity));
        let mut next = None;
        if let Some(instance) = focus
            && let Some(element) = self.element(instance as usize)
        {
            controls.sync(session, self)?;
            if let Some(scene) = controls.scene()
                && let Some(target) = scene.targets.get(instance as usize)
                && !target.control.disabled
            {
                if target.control.kind == Kind::Field {
                    return self.focus_field(session, instance, time, update, window, typing);
                }
                if let Some(ring) = scene.ring(instance, self.paint(element).radius, |id| {
                    scene.placed_focus_frame(id, true)
                }) {
                    next = Some(FocusOutline::Ring {
                        instance,
                        element,
                        ring,
                    });
                }
            }
        }
        self.set_outline(next);
        Ok(())
    }

    fn focus_field(
        &mut self,
        session: &Session<'_>,
        instance: u32,
        time: f64,
        update: Option<FieldUpdate<'_>>,
        window: Option<bool>,
        typing: Option<(&mut Typing, System)>,
    ) -> Result<()> {
        let node = &session.instances()[instance as usize];
        let props = node
            .properties
            .slice(session.properties())
            .ok_or(crate::values::Error::InvalidReference)?;
        if Element::from_code(node.kind) == Some(Element::TimePicker) {
            let identity = node.identity;
            let mut entry = match &self.outline {
                Some(FocusOutline::Time { identity: held, entry, .. }) if *held == identity => *entry,
                _ => TimePicker::default(),
            };
            let markers = props.iter().rev().find(|p| p.key == 66 && p.action.is_none());
            entry.show(TimeValue::read(session.values(), markers.map_or(Value::Null, |p| p.value))?);
            if entry.focused.is_none() {
                entry.begin(None);
            }
            self.set_outline(Some(FocusOutline::Time { instance, identity, entry }));
            return Ok(());
        }
        let values = session.values();
        if Element::from_code(node.kind) == Some(Element::CodeField) {
            let identity = node.identity;
            let secret = props.iter().any(|p| p.action.is_none() && p.key == 241 && values.truth(p.value).unwrap_or(true));
            let update = update.filter(|u| u.identity == identity);
            let typed = if update.is_none() { self.follow_code(session, instance)? } else { None };
            let old = match self.outline.as_ref() {
                Some(FocusOutline::Code { identity: old_id, text, caret, .. }) if *old_id == identity => Some((text.as_str(), *caret)),
                _ => None,
            };
            let text = if let Some(u) = update {
                u.edit.committed_text().to_owned()
            } else if let Some((text, _)) = &typed {
                text.clone()
            } else if secret && let Some((old_text, _)) = old {
                old_text.to_owned()
            } else {
                self.content(session, instance)?.0
            };
            let caret = if let Some(u) = update {
                u.edit.selection().start
            } else if let Some((_, caret)) = typed {
                caret
            } else if let Some((old_text, old_caret)) = old && old_text == text {
                old_caret
            } else {
                text.encode_utf16().count()
            };
            if self.active_code(instance).is_some_and(|(t, c)| t == text && c == caret) {
                return Ok(());
            }
            self.set_outline(Some(FocusOutline::Code { instance, identity, text, caret }));
            return Ok(());
        }
        if !matches!(
            Element::from_code(node.kind),
            Some(Element::TextField | Element::SearchField | Element::TokenField)
        ) || props.iter().any(|p| {
            p.action.is_none()
                && matches!(p.key, 241 | 244)
                && values.truth(p.value).unwrap_or(true)
        }) {
            self.set_outline(None);
            return Ok(());
        }
        let secure = props
            .iter()
            .rev()
            .find(|p| p.key == 63 && p.action.is_none())
            .is_some_and(|p| values.truth(p.value).unwrap_or(true));
        let typed = self.content(session, instance)?.0;
        let identity = node.identity;
        let old = match self.outline.as_ref() {
            Some(FocusOutline::Field { active, .. }) if active.identity == identity => Some(active),
            _ => None,
        };
        let update = update.filter(|u| u.identity == identity);
        let key_window = window.unwrap_or_else(|| update.map_or_else(|| old.is_none_or(|f| f.key_window), |u| u.key_window));
        let search = !secure && node.kind == Element::SearchField as u8;
        let holds = |edit: &TextEdit| {
            edit.committed_text() == typed || edit.text() == typed
                || search && crate::controls::search::query(edit.text()) == typed
        };
        let source = update.map(|u| u.edit).filter(|edit| holds(edit));
        let shown = old.map(|f| &f.edit);
        let known = source.or(shown.filter(|edit| holds(edit)));
        let hidden = shown.filter(|edit| {
            let dots = edit.committed_text();
            known.is_none() && dots.starts_with('•') && mask(&typed).is_ok_and(|mask| mask == dots)
        });
        let mut edit = if let Some(edit) = known {
            if secure { edit.masked()? } else { edit.for_display() }
        } else if let Some(edit) = hidden {
            if secure { edit.for_display() } else { edit.unmasked(&typed) }
        } else {
            let multiline = props
                .iter()
                .any(|p| p.key == 27 && values.integer(p.value).unwrap_or(1) > 1);
            let masked = secure.then(|| mask(&typed)).transpose()?;
            TextEdit::new(masked.as_deref().unwrap_or(&typed), 0, multiline)
        };
        let waiting = self.tokens.waiting.take_if(|(field, _)| *field == identity).map(|(_, token)| token);
        let held = old.filter(|old| old.edit.stands_as(&edit)).and_then(|old| old.token);
        let token = match waiting.or(held) {
            Some(token) => token_keys(session, instance)?.contains(&token).then_some(token),
            None => None,
        };
        if waiting.is_some() {
            edit.select(0, 0);
        }
        let refilled = |typing: &Typing| {
            update.is_none() && !typed.is_empty() && typing.editor.edit.text().is_empty()
                && typing.editor.edit.marked().is_none() && Element::from_code(node.kind) == Some(Element::TextField)
                && takes_removal(session, instance)
        };
        if let Some((typing, system)) = typing
            && typing.identity == identity && (typing.secure() != secure || refilled(typing))
        {
            *typing = Typing::field(identity, &typed, edit.multiline, typing.editor.edit.limit, system, secure);
            let (anchor, caret) = if secure { edit.unmasked_selection(&typed) } else { (edit.anchor(), edit.caret()) };
            typing.editor.edit.select(anchor, caret);
        }
        self.field_hold.take_if(|(field, _)| *field != identity);
        let hold = self.field_hold.map(|(_, hold)| hold).unwrap_or_default();
        let blink = match old {
            Some(old) if old.key_window != key_window => Blink::new(time),
            Some(old) if old.edit == edit && old.hold.pressed == hold.pressed => old.blink,
            _ => Blink::new(hold.pressed.unwrap_or(time)),
        };
        let string = |key| {
            props.iter().rev().find_map(|p| match p.value {
                Value::String(id) if p.key == key && p.action.is_none() => {
                    values.string(id).ok()
                }
                _ => None,
            })
        };
        let prefix = match Element::from_code(node.kind) {
            Some(kind) if !secure => crate::controls::field_label::field_prefix(values, props, kind, edit.multiline),
            _ => "".into(),
        };
        let caret = string(285).and_then(|name| self.theme.resolve_color(name));
        if self.active_field(instance).is_some_and(|f| {
            f.identity == identity
                && f.edit == edit
                && f.key_window == key_window
                && f.prefix == prefix
                && f.caret == caret
                && f.token == token
                && f.hold == hold
        }) {
            return Ok(());
        }
        let is_pressed = self.tokens.pressed.take_if(|field| *field == identity).is_some();
        let is_edited = self.active_field(instance).is_some_and(|f| f.identity == identity && f.edit != edit);
        if (is_pressed || is_edited) && self.has_tokens(session, instance) {
            let keys = token_keys(session, instance)?;
            self.reveal_token(session, instance, token.and_then(|token| keys.iter().position(|key| *key == token)));
        }
        self.set_outline(Some(FocusOutline::Field {
            instance,
            active: Box::new(ActiveField {
                identity,
                edit,
                key_window,
                blink,
                prefix: prefix.into_owned(),
                caret,
                token,
                hold,
            }),
        }));
        Ok(())
    }

    pub(crate) fn draw_outline(&self, scene: &mut Scene) {
        if !self.search_turns.is_empty() && !self.movers.is_calm {
            scene.wake = Some(scene.wake.map_or(FRAME, |wake| wake.min(FRAME)));
        }
        if scene.focused_field_seen
            && let Some(FocusOutline::Field { active, instance }) = &self.outline
            && let Some(now) = self.movers.time
            && let Some(delay) = active.wake(now)
        {
            if self.answers.is_paused && self.element(*instance as usize)
                .is_some_and(|e| matches!(self.layout.tree.n(e).kind, Element::TextField | Element::SearchField))
            {
                scene.field_wake = Some(delay);
            } else {
                scene.wake = Some(scene.wake.map_or(delay, |wake| wake.min(delay)));
            }
        }
        let Some(&FocusOutline::Ring {
            instance,
            element,
            ring,
        }) = self.outline.as_ref()
        else {
            return;
        };
        let frame = ring.frame;
        let radius = ring.radius.min(frame.width.min(frame.height) * 0.5);
        let mut color = self.theme.token("accent");
        color[3] *= 0.6;
        let shell = Shell {
            frame,
            radii: [radius; 4],
            smooth: false,
        };
        let stroke = Stroke {
            width: 2.,
            color,
            dash: Default::default(),
            phase: 0.,
            trim: None,
            cap: Default::default(),
            join: Default::default(),
        };
        scene.commands.push(Command {
            element,
            instance,
            step: Step::Border { shell, stroke },
        });
        scene.front += 1;
    }
}
