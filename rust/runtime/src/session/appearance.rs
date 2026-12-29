use super::*;
use crate::controls::{Point, tab_session::Report};
use crate::layout::{
    box_model::Size,
    page::{PageLayout, TextHost},
    tree::Kind,
};
use std::collections::HashSet;

#[derive(Clone)]
pub(super) struct View {
    pub id: InstanceId,
    pub leave: Option<ActionId>,
    pub locals: Vec<Value>,
}

impl View {
    pub(super) fn transfer(&self, values: Values<'_>, arena: &mut Arena) -> Result<Self> {
        Ok(Self {
            id: self.id,
            leave: self.leave,
            locals: self
                .locals
                .iter()
                .map(|&v| values.transfer(v, arena, 0))
                .collect::<Result<_>>()?,
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Hovered {
    now: Option<View>,
    pub left: Option<View>,
}

impl Hovered {
    pub(super) fn is_empty(&self) -> bool {
        self.now.is_none() && self.left.is_none()
    }

    pub(super) fn views(&mut self) -> impl Iterator<Item = &mut View> {
        self.now.iter_mut().chain(&mut self.left)
    }

    pub(super) fn transfer(&self, values: Values<'_>, arena: &mut Arena) -> Result<Self> {
        let mut carry = |view: &Option<View>| view.as_ref().map(|view| view.transfer(values, arena)).transpose();
        Ok(Self { now: carry(&self.now)?, left: carry(&self.left)? })
    }
}

fn chosen(layout: &mut PageLayout, index: usize) -> Result<bool> {
    let mut element = layout.element(index).ok_or(Error::InvalidReference)?;
    let tree = &mut layout.layout.tree;
    while let Some(parent) = tree.host(element) {
        if tree.n(parent).kind == Kind::Fits {
            let alternatives = tree.laid(parent);
            let choice = tree.n(parent).choice as usize;
            if choice >= alternatives.len() {
                return Ok(false);
            }
            let selected = tree.id(alternatives, choice);
            if selected != element {
                if !tree.n(element).kind.transparent() {
                    return Ok(false);
                }
                let children = tree.laid(element);
                if !(0..children.len()).any(|i| tree.id(children, i) == selected) {
                    return Ok(false);
                }
            }
        }
        element = parent;
    }
    Ok(true)
}

impl Session<'_> {
    pub(crate) fn hold_focused(&mut self, instance: Option<u32>) {
        if let Some(at) = instance {
            self.frame.focused = self.instances().get(at as usize).and_then(|item| {
                if item.kind != Kind::TextField as u8 {
                    return None;
                }
                let props = item.properties.slice(self.properties())?;
                let action = props.iter().find(|p| p.key == 204)?.action?;
                let mut locals = item.locals.slice(&self.frame.locals)?.to_vec();
                locals.extend([Value::Bool(false), Value::Bool(false), Value::Bool(true)]);
                Some(View { id: item.identity, leave: Some(action), locals })
            });
        }
    }

    pub(crate) fn discard_focused(&mut self) {
        self.frame.focused = None;
    }

    pub(crate) fn hold_hovered(&mut self, instance: Option<u32>, last: Point) {
        self.frame.hovered.now = instance.and_then(|at| {
            let item = self.instances().get(at as usize)?;
            let props = item.properties.slice(self.properties())?;
            let leave = props.iter().find(|p| p.key == 160)?.action;
            let mut locals = item.locals.slice(&self.frame.locals)?.to_vec();
            locals.push(Value::Bool(false));
            if props.iter().any(|p| p.key == 289 && p.value == Value::Bool(true)) {
                locals.extend([Value::Double(last.x), Value::Double(last.y)]);
            }
            Some(View { id: item.identity, leave, locals })
        });
    }

    pub(crate) fn lose_hovered(&mut self) {
        self.frame.hovered.left = self.frame.hovered.now.take();
    }

    pub(crate) fn dispatch_scrolls(&mut self, layout: &mut PageLayout) -> Result<()> {
        if self.frame.effects.is_empty() {
            return Ok(());
        }
        let mut retained = 0;
        let mut budget = Budget::for_trust(self.trust);
        for index in 0..self.frame.effects.len() {
            if let Effect::Action { function, args, .. } = &self.frame.effects[index] {
                let id = self
                    .document
                    .functions
                    .get(*function as usize)
                    .ok_or(Error::InvalidReference)?;
                let name = self
                    .document
                    .constants
                    .string(*id)
                    .ok_or(Error::InvalidReference)?;
                if crate::host::scroll_arity(name).is_some() {
                    if let Some(request) =
                        crate::layout::request::ScrollRequest::read(self.values(), name, args)?
                    {
                        budget.charge(1 + self.frame.instances.len() + request.id.len())?;
                        layout.scroll_to(request);
                    }
                    continue;
                }
            }
            if index != retained {
                self.frame.effects.swap(index, retained);
            }
            retained += 1;
        }
        self.frame.effects.truncate(retained);
        Ok(())
    }

    pub fn show(
        &mut self,
        layout: &mut PageLayout,
        host: &mut impl TextHost,
        viewport: Size,
    ) -> Result<()> {
        for note in layout.sprite_notes.drain(..) {
            if self.instances().get(note.instance as usize).map(|i| i.identity) != Some(note.id) {
                continue;
            }
            let label = if note.event.is_some() { "spriteEvent" } else { "spriteEnd" };
            if self.has_handler(label) {
                let args = [Input::Text(note.event.as_deref().unwrap_or("")), Input::Text(&note.name), Input::Text(&note.clip)];
                self.step(&[Event::Handler(label, &args[usize::from(note.event.is_none())..])])?;
            }
        }
        self.report_tabs(layout)?;
        self.project(|session| session.publish_view_size(viewport))?;
        self.arrange(layout, host, viewport)
    }

    pub fn arrange(
        &mut self,
        layout: &mut PageLayout,
        host: &mut impl TextHost,
        proposal: Size,
    ) -> Result<()> {
        self.project(|session| {
            layout.show(session, host, proposal)?;
            if session.has_appearance {
                for _ in 0..4 {
                    if !session.appearance_handlers(layout, |s, i, frame| host.opening_scene(s, i, frame))? {
                        break;
                    }
                    layout.show(session, host, proposal)?;
                }
            }
            layout.note_tabs(session)
        })
    }

    pub(crate) fn report_tabs(&mut self, layout: &mut PageLayout) -> Result<()> {
        for report in layout.tabs.take_reports() {
            let index = |value| Input::Int(value as i64);
            let (name, args) = match report {
                Report::Preview(tab, animated) => ("tabPreview", [index(tab), Input::Bool(animated)]),
                Report::Select(tab, dragged) => ("tabSelect", [index(tab as isize), Input::Bool(dragged)]),
                Report::Repeat(tab) => ("tabRepeat", [index(tab as isize), Input::Null]),
                Report::Reorder(from, to) => ("tabReorder", [index(from as isize), index(to as isize)]),
            };
            let count = args.len() - usize::from(matches!(report, Report::Repeat(_)));
            if self.has_handler(name) {
                self.step(&[Event::Handler(name, &args[..count])])?;
            }
        }
        Ok(())
    }

    pub fn run_appearance_handlers(&mut self, layout: &mut PageLayout) -> Result<bool> {
        self.appearance_handlers(layout, |_, _, _| None)
    }

    fn appearance_handlers(&mut self, layout: &mut PageLayout, mut open: impl FnMut(&Self, usize, crate::model::Frame) -> Option<std::sync::Arc<dyn crate::host::SceneHost>>) -> Result<bool> {
        if !self.has_appearance || self.has_pending_changes() || self.document.program.operations.is_empty() {
            return Ok(false);
        }
        let check = (
            self.revision,
            layout.serial(),
            layout.layout.arrange_count,
            layout.layout.move_count,
        );
        if self.appeared == Some(check) {
            return Ok(false);
        }
        let known: HashSet<_> = self.frame.views.iter().map(|v| v.id).collect();
        let mut remaining = crate::values::STATE_BYTES;
        let mut active = HashSet::new();
        let mut views = Vec::new();
        let mut events = Vec::new();
        for (i, item) in self.instances().iter().enumerate() {
            let props = item
                .properties
                .slice(self.properties())
                .ok_or(Error::InvalidReference)?;
            let mut enter = false;
            let mut leave = None;
            for p in props {
                match p.key {
                    267 => enter = p.action.is_some(),
                    268 => leave = p.action,
                    _ => (),
                }
            }
            if !enter && leave.is_none() || !chosen(layout, i)? {
                continue;
            }
            active.insert(item.identity);
            if enter && !known.contains(&item.identity) {
                if item.kind == Kind::Scene3D as u8 && !self.has_scene()
                    && let Some(element) = layout.element(i)
                    && let Some(world) = open(self, i, layout.layout.tree.n(element).frame)
                {
                    self.hosts.bind_scene(crate::host::SceneLink::Opening(item.identity.0, world))?;
                }
                events.push(Event::Activate {
                    instance: i as u32,
                    property: 267,
                });
            }
            let mut locals = Vec::new();
            if leave.is_some() {
                let scope = item
                    .locals
                    .slice(&self.frame.locals)
                    .ok_or(Error::InvalidReference)?;
                for &value in scope {
                    self.values().charge_state(value, &mut remaining, 1)?;
                }
                locals.extend_from_slice(scope);
            }
            views.push(View {
                id: item.identity,
                leave,
                locals,
            });
        }
        let prior = std::mem::replace(&mut self.frame.views, views);
        let leaving: Vec<_> = prior
            .iter()
            .filter(|v| v.leave.is_some() && !active.contains(&v.id))
            .collect();
        if events.is_empty() {
            if leaving.is_empty() {
                self.appeared = Some(check);
                return Ok(false);
            }
            events.push(Event::Refresh);
        }
        if let Err(error) = self.dispatch(&events, &leaving) {
            self.frame.views = prior;
            return Err(error);
        }
        self.keep_overlays();
        Ok(true)
    }
}
