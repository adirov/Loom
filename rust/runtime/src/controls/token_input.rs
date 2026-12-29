use super::{
    Point,
    actions::property,
    batch::{Change, Input, Scene, TimedInput, pressed},
    hit::HitWalk,
    tokens::{self, Action, Hit, Key},
};
use crate::{
    access::TokenFrames,
    builtins::text::is_right_to_left,
    identity::InstanceId,
    layout::{
        box_model::Size,
        page::{PageLayout, TextHost},
        tree::{Kind, bit},
    },
    model::{Frame, Value},
    session::{Event, Input as StateInput, Session},
    values::{Error, Result},
};
use std::collections::{HashMap, HashSet};

const STEPS: u16 = 65;
pub(crate) const ON_REMOVE: u16 = 167;
pub(crate) const ON_CHANGE: u16 = 36;
const BINDING: u16 = 37;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TokenKey {
    pub id: i64,
    pub part: u32,
}

struct Places {
    chips: Vec<Frame>,
    keys: Vec<TokenKey>,
    parts: HashMap<TokenKey, u32>,
    last_part: u32,
    input: Frame,
    height: f64,
    mirrored: bool,
}

struct Held {
    field: InstanceId,
    token: TokenKey,
    clear: bool,
    keeps_focus: bool,
}

#[derive(Default)]
pub(crate) struct TokenInput {
    places: HashMap<InstanceId, Places>,
    removed: Vec<(InstanceId, TokenKey)>,
    held: Option<Held>,
    pub waiting: Option<(InstanceId, TokenKey)>,
    pub pressed: Option<InstanceId>,
    lists: HashMap<InstanceId, List>,
    typed: HashMap<InstanceId, String>,
    cleared: Vec<(InstanceId, u32)>,
    revision: Option<u64>,
    measured: Option<[u64; 5]>,
}

struct List {
    ids: HashSet<i64>,
    text: String,
}

pub(crate) fn steps(session: &Session<'_>, instance: u32) -> Result<Value> {
    let node = session.instances().get(instance as usize).ok_or(Error::InvalidReference)?;
    let props = node.properties.slice(session.properties()).ok_or(Error::InvalidReference)?;
    Ok(property(props, STEPS).map_or(Value::Null, |p| p.value))
}

fn next_key(id: i64, parts: &mut HashMap<i64, u32>) -> TokenKey {
    let part = parts.entry(id).or_insert(0);
    *part += 1;
    TokenKey { id, part: *part }
}

fn part_for(previous: Option<u32>, last: &mut u32) -> u32 {
    previous.unwrap_or_else(|| {
        *last = last.wrapping_add(1).max(1);
        *last
    })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PreviousPart {
    pub id: i64,
    pub part: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Label {
    pub id: i64,
    pub width: f64,
    pub height: f64,
}

pub struct Strip {
    pub input: Frame,
    pub height: f64,
    pub last: u32,
    pub added: bool,
}

pub fn render_strip(
    previous: &[PreviousPart],
    labels: &[Label],
    mut last: u32,
    width: f64,
    mirrored: bool,
    mut place: impl FnMut(usize, u32, Frame, Frame, Frame),
) -> Strip {
    let mut occurrences = HashMap::with_capacity(previous.len().max(labels.len()));
    let mut parts = HashMap::with_capacity(previous.len());
    for token in previous {
        parts.insert(next_key(token.id, &mut occurrences), token.part);
    }
    occurrences.clear();
    let widths: Vec<_> = labels.iter().map(|label| label.width + tokens::CHROME).collect();
    let flow = tokens::flow(&widths, width, false);
    let mut added = false;
    for (i, (label, at)) in labels.iter().zip(flow.origins).enumerate() {
        let key = next_key(label.id, &mut occurrences);
        let previous = parts.get(&key).copied();
        added |= key.part == 1 && previous.is_none();
        let part = part_for(previous, &mut last);
        let title = Point { x: label.width, y: label.height };
        let chip = tokens::chip(title, Point { x: 13., y: 13. }, false);
        let placed = |local: Frame| {
            let x = at.x + local.x;
            Frame { x: if mirrored { width - (x + local.width) } else { x }, y: at.y + local.y, ..local }
        };
        let frame = placed(Frame { width: chip.size.x, height: chip.size.y, ..Frame::default() });
        place(i, part, frame, placed(chip.title), placed(chip.clear));
    }
    Strip { input: tokens::input(flow.end, width, 0., mirrored), height: flow.height, last, added }
}

pub fn scroll(height: f64, padding: f64, visible: f64, offset: f64) -> (f64, f64) {
    let overflow = (height + padding - visible).max(0.);
    (offset.clamp(0., overflow), overflow)
}

pub fn reveal(offset: f64, overflow: f64, padding: f64, y: f64, visible: f64) -> f64 {
    let top = padding + y - 4.;
    top.min(offset.max(top + 30. - visible)).clamp(0., overflow)
}

pub fn step_key(name: &str, mirrored: bool, selected: bool, empty: bool, rtl: impl FnOnce() -> bool) -> Option<Option<Key>> {
    let back = if mirrored { "right" } else { "left" };
    Some(match name {
        "left" | "right" if name != back => Some(Key::Right),
        "left" | "right" => (selected || empty || !mirrored && !rtl()).then_some(Key::Left),
        "backspace" => Some(Key::Backspace),
        "enter" => Some(Key::Newline),
        _ => return None,
    })
}

pub(crate) fn token_keys(session: &Session<'_>, instance: u32) -> Result<Vec<TokenKey>> {
    let mut parts = HashMap::new();
    tokens::read(session.values(), steps(session, instance)?)?
        .map(|token| Ok(next_key(token?.id, &mut parts)))
        .collect()
}

pub(crate) fn takes_removal(session: &Session<'_>, instance: u32) -> bool {
    let node = &session.instances()[instance as usize];
    let props = node.properties.slice(session.properties()).unwrap_or_default();
    property(props, ON_REMOVE).is_some_and(|p| p.action.is_some())
}

pub(crate) fn follows(input: Input<'_>) -> bool {
    matches!(
        input,
        Input::Press { .. } | Input::ClickPress { .. } | Input::Release { .. } | Input::Key("left" | "right" | "backspace" | "return" | "enter")
    )
}

impl PageLayout {
    pub fn follow_tokens(
        &mut self,
        session: &mut Session<'_>,
        host: &mut impl TextHost,
        viewport: Size,
        resources: u64,
    ) -> Result<()> {
        session.project(|session| {
            for _ in 0..4 {
                if !self.follow_added_tokens(session, host)? {
                    break;
                }
                session.arrange(self, host, viewport)?;
            }
            Ok(())
        })?;
        self.follow_token_rooms(session, resources, host)
    }

    pub(crate) fn measure_tokens(&mut self, session: &Session<'_>, host: &mut impl TextHost) -> Result<()> {
        self.tokens.removed.clear();
        self.tokens.waiting = None;
        self.place_tokens(session, host)
    }

    fn place_tokens(&mut self, session: &Session<'_>, host: &mut impl TextHost) -> Result<()> {
        let mut previous = std::mem::take(&mut self.tokens.places);
        for (instance, node) in session.instances().iter().enumerate() {
            if Kind::from_code(node.kind) != Some(Kind::TokenField) {
                continue;
            }
            let Some(e) = self.element(instance) else { continue };
            let tree = &self.layout.tree;
            let (frame, mirrored) = (tree.n(e).frame, tree.n(e).has(bit::RTL));
            let width = (frame.width - tree.style(e).padding.horizontal()).max(0.);
            let room = (width - 10. - tokens::CHROME).max(0.);
            let values = session.values();
            let mut occurrences = HashMap::new();
            let mut keys = Vec::new();
            let mut widths = Vec::new();
            let mut is_measured = true;
            for token in tokens::read(values, steps(session, instance as u32)?)? {
                let token = token?;
                let title = tokens::title(&values.text(token.title)?);
                let title = if title.is_empty() { "\u{200b}" } else { &title };
                let Some(size) = host.line_size(title, 14., 400., Some(room)) else {
                    is_measured = false;
                    break;
                };
                keys.push(next_key(token.id, &mut occurrences));
                widths.push(size.width + tokens::CHROME);
            }
            if !is_measured {
                continue;
            }
            let flow = tokens::flow(&widths, width, false);
            let chips = flow.origins.iter().zip(&widths).map(|(at, &w)| Frame {
                x: if mirrored { width - at.x - w } else { at.x },
                y: at.y,
                width: w,
                height: 22.,
            });
            let old = previous.remove(&node.identity);
            let mut last_part = old.as_ref().map_or(0, |places| places.last_part);
            let mut parts = HashMap::new();
            for &key in &keys {
                let part = part_for(old.as_ref().and_then(|p| p.parts.get(&key)).copied(), &mut last_part);
                parts.insert(key, part);
            }
            let places = Places {
                parts,
                last_part,
                keys,
                chips: chips.collect(),
                input: tokens::input(flow.end, width, 0., mirrored),
                height: flow.height,
                mirrored,
            };
            let height = places.height + self.layout.tree.style(e).padding.vertical();
            self.layout.tree.own_scroll(e).content = Size { width: frame.width, height };
            self.tokens.places.insert(node.identity, places);
        }
        Ok(())
    }

    pub(crate) fn follow_token_rooms(&mut self, session: &Session<'_>, resources: u64, host: &mut impl TextHost) -> Result<()> {
        if !session.document().facts().has_token_fields {
            return Ok(());
        }
        let [serial, revision, tree] = self.shape();
        let measured = Some([session.revision(), resources, serial, revision, tree]);
        if self.tokens.measured != measured {
            self.place_tokens(session, host)?;
            self.tokens.measured = measured;
        }
        Ok(())
    }

    pub(crate) fn hear_typing(&mut self, session: &Session<'_>, events: &[Event<'_>]) {
        for event in events {
            if let &Event::ActivateWith { instance, property: ON_CHANGE, arguments: &[StateInput::Text(text)] } = event
                && let Some(node) = session.instances().get(instance as usize)
                && Kind::from_code(node.kind) == Some(Kind::TokenField)
            {
                self.tokens.typed.insert(node.identity, text.to_owned());
            }
        }
    }

    pub(crate) fn follow_added_tokens(&mut self, session: &mut Session<'_>, host: &mut impl TextHost) -> Result<bool> {
        if !session.document().facts().has_token_fields || self.tokens.revision == Some(session.revision()) && self.tokens.typed.is_empty() {
            return Ok(false);
        }
        self.tokens.revision = Some(session.revision());
        let mut typed = std::mem::take(&mut self.tokens.typed);
        let mut old = std::mem::take(&mut self.tokens.lists);
        let mut grown = Vec::new();
        for (at, node) in session.instances().iter().enumerate() {
            if Kind::from_code(node.kind) != Some(Kind::TokenField) {
                continue;
            }
            let ids = tokens::read(session.values(), steps(session, at as u32)?)?.map(|token| Ok(token?.id));
            let list = List { ids: ids.collect::<Result<_>>()?, text: self.content(session, at as u32)?.0 };
            if let Some(before) = old.remove(&node.identity).filter(|before| !list.ids.is_subset(&before.ids))
                && self.element(at).is_some_and(|e| !self.is_out_of_sight(e))
            {
                let known = typed.remove(&node.identity).unwrap_or(before.text);
                grown.push((at as u32, known == list.text && !list.text.is_empty()));
            }
            self.tokens.lists.insert(node.identity, list);
        }
        if grown.is_empty() {
            return Ok(false);
        }
        let heights: Vec<_> = grown.iter().map(|&(at, _)| self.tokens.places.get(&session.instances()[at as usize].identity).map(|p| p.height)).collect();
        self.measure_tokens(session, host)?;
        self.tokens.cleared.retain(|(field, _)| self.tokens.lists.contains_key(field));
        let mut cleared = Vec::new();
        for ((instance, clears), before) in grown.into_iter().zip(heights) {
            let node = &session.instances()[instance as usize];
            if let (Some(places), Some(e)) = (self.tokens.places.get(&node.identity), self.element(instance as usize)) {
                let end = self.token_scroll(e, before.unwrap_or(places.height).min(places.height)).1;
                self.layout.tree.own_scroll(e).offset.y = end;
            }
            self.drop_token(instance);
            if !clears {
                continue;
            }
            self.tokens.cleared.push((node.identity, node.node.0));
            let props = node.properties.slice(session.properties()).ok_or(Error::InvalidReference)?;
            let slot = property(props, BINDING).and_then(|p| p.binding);
            cleared.extend(slot.map(|slot| Event::Set(slot, StateInput::Text(""))));
            if property(props, ON_CHANGE).is_some_and(|p| p.action.is_some()) {
                cleared.push(Event::ActivateWith { instance, property: ON_CHANGE, arguments: &[StateInput::Text("")] });
            }
        }
        self.redraw();
        if cleared.is_empty() {
            return Ok(false);
        }
        session.step(&cleared)?;
        Ok(true)
    }

    pub fn cleared_tokens(&self) -> &[(InstanceId, u32)] {
        &self.tokens.cleared
    }

    pub(crate) fn take_cleared_tokens(&mut self) -> Vec<(InstanceId, u32)> {
        std::mem::take(&mut self.tokens.cleared)
    }

    pub(crate) fn follow_held_token(&mut self, session: &Session<'_>) -> Result<()> {
        let Some(held) = &self.tokens.held else { return Ok(()) };
        let field = session.instances().iter().position(|node| node.identity == held.field);
        let is_there = match field {
            Some(at) => token_keys(session, at as u32)?.contains(&held.token),
            None => false,
        };
        if !is_there {
            self.tokens.held = None;
        }
        Ok(())
    }

    pub fn chosen_token(&self, instance: u32) -> Option<TokenKey> {
        self.active_field(instance)?.token
    }

    fn token_scroll(&self, e: u32, height: f64) -> (f64, f64) {
        let tree = &self.layout.tree;
        scroll(height, tree.style(e).padding.vertical(), tree.n(e).frame.height, tree.scroll(e).map_or(0., |s| s.offset.y))
    }

    fn token_origin(&self, e: u32, places: &Places) -> Point {
        let padding = self.layout.tree.style(e).padding;
        Point { x: padding.leading, y: padding.top - self.token_scroll(e, places.height).0 }
    }

    pub fn token_rect(&self, field: InstanceId, id: i64, removed: &[usize]) -> Option<Frame> {
        let places = self.tokens.places.get(&field)?;
        let index = places.keys.iter().enumerate().find(|&(i, &key)| {
            key.id == id && !removed.contains(&i) && !self.tokens.removed.contains(&(field, key))
        })?.0;
        let frame = *places.chips.get(index)?;
        let origin = self.token_origin(self.live(field)?, places);
        Some(Frame { x: frame.x + origin.x, y: frame.y + origin.y, ..frame })
    }

    pub fn token_at(&self, session: &Session<'_>, instance: u32, p: Point) -> Result<Option<(TokenKey, bool)>> {
        let field = session.instances().get(instance as usize).ok_or(Error::InvalidReference)?.identity;
        let (Some(places), Some(e)) = (self.tokens.places.get(&field), self.element(instance as usize)) else {
            return Ok(None);
        };
        let keys = &places.keys;
        let origin = self.token_origin(e, places);
        let point = Point { x: p.x - origin.x, y: p.y - origin.y };
        let all: Vec<u64> = (0..places.chips.len() as u64).collect();
        let clear = |token: u64| {
            let chip = places.chips[token as usize];
            Frame {
                x: if places.mirrored { chip.x + 8. } else { chip.x + chip.width - 21. },
                y: chip.y + 4.5,
                width: 13.,
                height: 13.,
            }
        };
        let stays = |token: u64| !self.tokens.removed.contains(&(field, keys[token as usize]));
        let hit = tokens::hit(point, &all, |token| places.chips[token as usize], clear, false, stays);
        Ok(hit.map(|Hit { token, clear }| (keys[token as usize], clear)))
    }

    pub(crate) fn token_part(&self, field: InstanceId, key: TokenKey) -> Option<u32> {
        self.tokens.places.get(&field)?.parts.get(&key).copied()
    }

    pub(crate) fn token_frames(&self, session: &Session<'_>, instance: u32) -> Option<TokenFrames> {
        let places = self.tokens.places.get(&session.instances()[instance as usize].identity)?;
        let e = self.element(instance as usize)?;
        let field = self.layout.tree.n(e).frame;
        let origin = self.token_origin(e, places);
        let shown = |frame: &Frame| {
            let span = |from: f64, length: f64, room: f64| (from.max(0.), (from + length).min(room));
            let (left, right) = span(frame.x + origin.x, frame.width, field.width);
            let (up, down) = span(frame.y + origin.y, frame.height, field.height);
            if right <= left || down <= up {
                return Frame::default();
            }
            Frame { x: left, y: up, width: right - left, height: down - up }
        };
        Some(TokenFrames {
            tokens: places.chips.iter().map(shown).collect(),
            input: shown(&places.input),
        })
    }

    pub(crate) fn has_tokens(&self, session: &Session<'_>, instance: u32) -> bool {
        Kind::from_code(session.instances()[instance as usize].kind) == Some(Kind::TokenField)
    }

    pub(crate) fn reveal_token(&mut self, session: &Session<'_>, instance: u32, index: Option<usize>) {
        let Some(e) = self.element(instance as usize) else { return };
        let field = session.instances()[instance as usize].identity;
        let Some(places) = self.tokens.places.get(&field) else { return };
        let frame = index.and_then(|index| places.chips.get(index)).unwrap_or(&places.input);
        let (offset, overflow) = self.token_scroll(e, places.height);
        if overflow <= 0. {
            return;
        }
        let tree = &mut self.layout.tree;
        let target = reveal(offset, overflow, tree.style(e).padding.top, frame.y, tree.n(e).frame.height);
        tree.own_scroll(e).offset.y = target;
    }

    pub(crate) fn choose_token(&mut self, session: &Session<'_>, instance: u32, token: Option<TokenKey>, changes: &mut Vec<Change>) -> Result<()> {
        let field = session.instances()[instance as usize].identity;
        let index = match token {
            Some(token) => token_keys(session, instance)?.iter().position(|key| *key == token),
            None => None,
        };
        if !self.place_token(instance, token) {
            self.tokens.waiting = token.map(|token| (field, token));
        }
        self.reveal_token(session, instance, index);
        self.redraw();
        changes.push(Change::ChooseToken { instance, token });
        Ok(())
    }
}

fn removes(page: &mut PageLayout, field: InstanceId, instance: u32, token: TokenKey, changes: &mut Vec<Change>) {
    page.tokens.removed.push((field, token));
    changes.push(Change::RemoveToken { instance, id: Some(token.id) });
}

pub(crate) fn key(page: &mut PageLayout, session: &Session<'_>, scene: &Scene<'_>, name: &str, changes: &mut Vec<Change>) -> Result<bool> {
    let Some((instance, active)) = page.focused_field() else { return Ok(false) };
    let node = &session.instances()[instance as usize];
    let control = scene.targets.get(instance as usize).map(|target| target.control);
    if Kind::from_code(node.kind) != Some(Kind::TokenField)
        || control.is_none_or(|control| control.busy)
        || active.edit.marked().is_some()
    {
        return Ok(false);
    }
    let field = node.identity;
    let all = token_keys(session, instance)?;
    let mut kept = all.clone();
    kept.retain(|token| !page.tokens.removed.contains(&(field, *token)));
    let chosen = active.token.and_then(|token| kept.iter().position(|key| *key == token));
    let mirrored = page.element(instance as usize).is_some_and(|e| page.layout.tree.n(e).has(bit::RTL));
    let text = active.edit.text();
    let name = if name == "return" { "enter" } else { name };
    let Some(step_key) = step_key(name, mirrored, chosen.is_some(), text.is_empty(), || is_right_to_left(text)) else {
        return Ok(false);
    };
    let removes_at_start = all.is_empty() && takes_removal(session, instance);
    let (action, handled) = tokens::step(step_key, true, active.edit.selection(), chosen, kept.len(), removes_at_start);
    if !handled {
        return Ok(false);
    }
    match action {
        Action::Keep => {}
        Action::Select(index) => page.choose_token(session, instance, index.map(|index| kept[index]), changes)?,
        Action::Edit => page.choose_token(session, instance, None, changes)?,
        Action::RemoveAtStart => changes.push(Change::RemoveToken { instance, id: None }),
        Action::Remove(index) => {
            let token = kept.remove(index);
            let next = match tokens::after_removing(index, kept.len()) {
                Action::Select(Some(next)) => Some(kept[next]),
                _ => None,
            };
            page.choose_token(session, instance, next, changes)?;
            removes(page, field, instance, token, changes);
        }
    }
    changes.push(Change::Consumed);
    Ok(true)
}

pub(super) fn route(
    page: &mut PageLayout,
    session: &Session<'_>,
    scene: &Scene<'_>,
    walk: &mut HitWalk,
    input: &TimedInput<'_>,
    changes: &mut Vec<Change>,
    host_keeps_focus: bool,
) -> Result<bool> {
    match input.event {
        Input::Press { point } | Input::ClickPress { point, .. } => {
            page.tokens.held = None;
            page.tokens.pressed = None;
            if scene.bar_at(walk, point).is_some() {
                return Ok(false);
            }
            let Some(hit) = pressed(walk, scene, point) else { return Ok(false) };
            let target = scene.targets[hit.instance as usize];
            if target.control.disabled || !page.tokens.places.contains_key(&target.identity) {
                return Ok(false);
            }
            if let Some((token, clear)) = page.token_at(session, hit.instance, hit.point)? {
                let keeps_focus = host_keeps_focus || target.declines_focus && page.active_field(hit.instance).is_none();
                page.tokens.held = Some(Held { field: target.identity, token, clear, keeps_focus });
                changes.push(Change::Consumed);
                return Ok(true);
            }
            if page.chosen_token(hit.instance).is_some() {
                page.drop_token(hit.instance);
            }
            if page.active_field(hit.instance).is_some() {
                page.reveal_token(session, hit.instance, None);
            } else {
                page.tokens.pressed = Some(target.identity);
            }
            Ok(false)
        }
        Input::MovePress { .. } => Ok(page.tokens.held.is_some()),
        Input::CancelPress => Ok(page.tokens.held.take().is_some()),
        Input::Release { point, cancelled, .. } => {
            let Some(held) = page.tokens.held.take() else { return Ok(false) };
            let place = scene.targets.iter().position(|target| target.identity == held.field);
            let Some(at) = place.filter(|&at| !cancelled && !scene.targets[at].control.disabled) else { return Ok(true) };
            let instance = at as u32;
            let Some(local) = walk.local_point(&scene.tree, scene.root, instance, point) else { return Ok(true) };
            match page.token_at(session, instance, local)? {
                Some((token, true)) if token == held.token && held.clear => {
                    removes(page, held.field, instance, token, changes);
                }
                Some((token, _)) if token == held.token && !held.keeps_focus => {
                    page.choose_token(session, instance, Some(token), changes)?;
                }
                _ => {}
            }
            Ok(true)
        }
        Input::Key(name) => key(page, session, scene, name, changes),
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_reuses_parts_by_occurrence_and_detects_only_new_ids() {
        let prior = [
            PreviousPart { id: 8, part: 31 },
            PreviousPart { id: -5, part: 4 },
            PreviousPart { id: 8, part: 12 },
        ];
        for (ids, expected, added) in [
            ([-5, 8, 8, 8], [4, 31, 12, 1], false),
            ([8, 10, 8, -5], [31, 1, 12, 4], true),
        ] {
            let labels = ids.map(|id| Label { id, width: 14., height: 12. });
            let mut parts = Vec::new();
            let strip = render_strip(&prior, &labels, u32::MAX, 125., false, |_, part, _, _, _| parts.push(part));
            assert_eq!(parts, expected);
            assert_eq!((strip.last, strip.added), (1, added));
        }
        let empty = render_strip(&prior, &[], 31, 6., true, |_, _, _, _, _| unreachable!());
        assert_eq!((empty.last, empty.added, empty.height), (31, false, 30.));
        assert_eq!(empty.input, Frame { x: -4., y: 4., width: 0., height: 22. });
    }

    #[test]
    fn renderer_places_wrapped_chips_labels_and_clear_buttons_at_three_scales() {
        for scale in [1_f64, 1.5, 2.] {
            let measured = (20.4 * scale).round() / scale;
            let labels = [
                Label { id: 10, width: measured, height: 13. },
                Label { id: 11, width: 36., height: 14. },
                Label { id: 12, width: 12., height: 15. },
            ];
            for rtl in [false, true] {
                let expected = |x: f64, y: f64, width: f64, height: f64| Frame {
                    x: if rtl { 180. - (x + width) } else { x }, y, width, height,
                };
                let strip = render_strip(&[], &labels, 0, 180., rtl, |i, part, chip, title, clear| {
                    let (x, y, dy) = [(5., 4., 5.), (44. + measured, 4., 4.), (5., 30., 4.)][i];
                    let label = labels[i];
                    assert_eq!(part, i as u32 + 1);
                    assert_eq!(chip, expected(x, y, label.width + 34., 22.));
                    assert_eq!(title, expected(x + 9., y + dy, label.width, label.height));
                    assert_eq!(clear, expected(x + (label.width + 34. - 8. - 13.), y + 4.5, 13., 13.));
                });
                assert_eq!(strip.input, expected(61., 30., 114., 22.));
                assert_eq!((strip.last, strip.added, strip.height), (3, true, 56.));
            }
        }
    }

    #[test]
    fn renderer_scroll_and_direction_preserve_editor_boundaries() {
        assert_eq!(scroll(56., 8., 33., 90.), (31., 31.));
        assert_eq!(scroll(56., 8., 33., -1.), (0., 31.));
        assert_eq!(reveal(4., 31., 4., 30., 33.), 27.);
        assert_eq!(reveal(31., 31., 4., 4., 33.), 4.);
        assert_eq!(step_key("right", true, false, false, || false), Some(None));
        assert_eq!(step_key("left", false, false, false, || true), Some(None));
        assert_eq!(step_key("right", true, true, false, || true), Some(Some(Key::Left)));
        assert_eq!(step_key("left", true, false, false, || true), Some(Some(Key::Right)));
        assert_eq!(step_key("enter", false, false, false, || false), Some(Some(Key::Newline)));
        assert_eq!(step_key("return", false, false, false, || false), None);
    }
}
