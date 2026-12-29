use super::box_model::Size;
use super::page::{PageLayout, TextHost};
use super::request::{Aim, Anchor, ScrollRequest};
use super::style::flag;
use super::tree::{EMPTY_REVEAL, Kind, NIL};
use super::window::{built_row, furthest, position, split};
use crate::identity::InstanceId;
use crate::model::NodeId;
use crate::session::{Event, Session};
use crate::values::Result;
use loom_motion::{Curve, CurveKind, Flight, Jump, NavigationPlan, REVEAL_DURATION, clamped, slide_curve};

const ID: u16 = 48;
const REVEAL: u16 = 0;
const SETTLING_ROUNDS: usize = 3;
const SLACK: f64 = 0.5;

struct Pending {
    flash: bool,
    request: ScrollRequest,
    keyed: Option<InstanceId>,
    previous_row: Option<Box<str>>,
}

struct Motion {
    flash: bool,
    scroll: InstanceId,
    target: InstanceId,
    request: ScrollRequest,
    flight: Flight,
    keyed: bool,
    sticks_to_bottom: bool,
}

struct HeldRow {
    scroll: InstanceId,
    key: crate::model::Value,
    storage: crate::values::Arena,
    offset: f64,
    place: Option<(InstanceId, u32)>,
    once: bool,
}

#[derive(Default)]
pub(super) struct Flights {
    anchors: Vec<HeldRow>,
    pending: Vec<Pending>,
    moving: Vec<Motion>,
    kept: Vec<InstanceId>,
    focused: Option<InstanceId>,
    pressed_host: Option<InstanceId>,
    pub built: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub now: f64,
    pub reduces_motion: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub pager: u32,
    pub offset: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moved {
    pub moves_on: bool,
    pub turns: Vec<Turn>,
    pub strips: Vec<InstanceId>,
}

struct Mover<'a, 's, H> {
    session: &'a mut Session<'s>,
    host: &'a mut H,
    viewport: Size,
    moment: Moment,
    turns: Vec<Turn>,
    strips: Vec<InstanceId>,
}

fn is_named(session: &Session<'_>, at: usize, id: &str) -> Result<bool> {
    let values = session.values();
    let item = &session.instances()[at];
    let props = item.properties.slice(session.properties()).unwrap_or_default();
    let Some(prop) = props.iter().rev().find(|p| p.key == ID) else { return Ok(id.is_empty()) };
    let owned;
    let text = match prop.value {
        crate::model::Value::String(index) => values.string(index).unwrap_or_default(),
        other => { owned = values.text(other).unwrap_or_default(); &owned }
    };
    Ok(text == id || ((!text.is_ascii() || !id.is_ascii()) && values.canonical(text)? == values.canonical(id)?))
}

impl PageLayout {
    pub fn holds_row(&self, scroll: u32) -> bool {
        let id = self.identity(scroll);
        self.flights.anchors.iter().any(|a| a.scroll == id)
    }

    pub fn held_row_in_view(&self, scroll: u32, slide: f64) -> Option<(InstanceId, usize, f64)> {
        let offset = position(&self.layout.tree, scroll) + slide;
        let height = self.layout.tree.n(scroll).frame.height;
        let mut shown = self.pin_groups(scroll).flat_map(|(list, origin, rows)| {
            let top = offset - origin;
            let first = rows.offsets.partition_point(|&y| y < top).saturating_sub(1);
            (first..rows.count())
                .take_while(move |&i| rows.offsets[i] < top + height)
                .filter_map(move |i| {
                    let h = super::rows::known(rows.heights[i], rows.resolved_estimate());
                    Self::can_pin_row(rows.offsets[i], h, top, false, false)
                        .then(|| (list, i, rows.offsets[i] - top))
                })
        });
        let first = shown.next()?;
        if slide == 0. && first.2 < 0.
            && let Some(held) = self.flights.anchors.iter().find(|a| a.scroll == self.identity(scroll))
            && let Some(next) = shown.next()
            && held.place == Some((next.0, next.1 as u32))
        {
            return Some(next);
        }
        Some(first)
    }

    pub(crate) fn hold_row(&mut self, session: &Session<'_>, instance: Option<u32>, key: Option<crate::session::Input<'_>>, offset: f64, once: bool) -> Result<bool> {
        let Some(instance) = instance else {
            self.flights.anchors.clear();
            return Ok(false);
        };
        let Some(scroll) = self.element(instance as usize) else { return Ok(false); };
        let id = self.identity(scroll);
        let next = if let Some(value) = key {
            let mut storage = crate::values::Arena::default();
            let key = value.value(&session.document().constants, &mut storage)?;
            Some(HeldRow {scroll: id, key, storage, offset, place: None, once})
        } else { None };
        self.flights.anchors.retain(|a| a.scroll != id);
        if let Some(anchor) = next {
            self.cancel_scroll(scroll);
            self.flights.anchors.push(anchor);
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn place_held_rows<H: TextHost>(&mut self, session: &mut Session<'_>, host: &mut H, viewport: Size) -> Result<()> {
        if self.flights.anchors.is_empty() { return Ok(()); }
        let mut anchors = std::mem::take(&mut self.flights.anchors);
        for round in 0..SETTLING_ROUNDS {
            let mut moved = false;
            for hold in &mut anchors {
                let Some(scroll) = self.live(hold.scroll) else { continue };
                let found = self.pin_groups(scroll).find_map(|(list, origin, rows)| {
                    let hint = hold.place.filter(|p| p.0 == list).map(|p| p.1);
                    let row = session.held_row_index(list, hold.key, &hold.storage, hint).ok()??;
                    Some((list, origin, rows, row))
                });
                hold.place = found.map(|(list, _, _, row)| (list, row));
                let Some((list, origin, rows, row)) = found else { continue };
                let index = row as usize;
                let Some(&top) = rows.offsets.get(index) else { continue };
                let clipped = round == 0 && hold.offset < 0. && rows.elements.get(index) == Some(&NIL)
                    && -hold.offset >= super::rows::known(rows.heights[index], rows.resolved_estimate());
                let target = clamped(origin + top - hold.offset, furthest(&self.layout.tree, scroll));
                let by = target - position(&self.layout.tree, scroll);
                if by.abs() > 0.01 && self.scroll_by(scroll, by) {
                    if hold.once { self.look_ahead(scroll, by, 0.); }
                    moved = true;
                }
                if clipped { moved |= self.build_row_at(session, list, row)?.is_some(); }
            }
            if !moved { break; }
            session.show(self, host, viewport)?;
        }
        anchors.retain_mut(|hold| {
            if hold.once { return false; }
            let Some(scroll) = self.live(hold.scroll) else { return false };
            if let Some((list, index)) = hold.place
                && let Some((_, origin, rows)) = self.pin_groups(scroll).find(|p| p.0 == list)
                && let Some(top) = rows.offsets.get(index as usize) {
                hold.offset = origin + top - position(&self.layout.tree, scroll);
            }
            true
        });
        self.flights.anchors = anchors;
        Ok(())
    }

    pub fn reveal_row(&mut self, id: &str, scale: f64, animated: bool, flash: bool) {
        let request = ScrollRequest { id: id.to_owned(), aim: Aim::Centered(scale), animated };
        self.flights.pending.push(Pending { request, keyed: None, previous_row: None, flash });
    }

    pub fn scroll_to(&mut self, request: ScrollRequest) {
        self.scroll_after(request, None);
    }

    pub(crate) fn scroll_after(&mut self, request: ScrollRequest, previous: Option<&str>) {
        self.flights.pending.push(Pending { request, keyed: None, previous_row: previous.map(Box::from), flash: false });
    }

    pub fn glide(&mut self, scroll: u32, request: ScrollRequest) {
        let id = self.identity(scroll);
        self.cancel_scroll(scroll);
        self.flights.pending.push(Pending { request, keyed: Some(id), previous_row: None, flash: false });
    }

    pub(crate) fn first_shown_scroll(&mut self) -> Option<u32> {
        let found = (0..self.elements.len()).find_map(|at| {
            let e = self.element(at)?;
            let tree = &self.layout.tree;
            let scrolls = tree.n(e).kind == Kind::Scroll && furthest(tree, e) > 0.;
            (scrolls && !self.is_out_of_sight(e)).then_some(e)
        })?;
        self.instance(found)
    }

    pub(crate) fn scroll_by_key(&mut self, session: &Session<'_>, scroll: u32, step: f64, glides: bool) {
        let tree = &self.layout.tree;
        let (from, end) = (position(tree, scroll), furthest(tree, scroll));
        let to = clamped(self.scroll_goal(scroll).unwrap_or(from) + step, end);
        if !glides {
            self.cancel_scroll(scroll);
            self.scroll_by(scroll, to - from);
            return;
        }
        let aim = if step == -f64::MAX {
            Aim::Anchor(Anchor::Start, 0.)
        } else if step == f64::MAX {
            Aim::Anchor(Anchor::End, 0.)
        } else {
            Aim::Offset(to)
        };
        let id = self.id(session, scroll);
        self.glide(scroll, ScrollRequest { id, aim, animated: true });
    }

    pub fn cancel_scroll(&mut self, scroll: u32) {
        let id = self.identity(scroll);
        for motion in self.flights.moving.iter().filter(|m| m.scroll == id && m.flash) {
            self.signs.ask(&motion.request.id, crate::display::Sign::Dark);
        }
        self.flights.moving.retain(|m| m.scroll != id);
        self.flights.pending.retain(|pending| pending.keyed != Some(id));
    }

    pub(crate) fn has_keyed_flight(&self) -> bool {
        self.flights.moving.iter().any(|motion| motion.keyed)
    }

    pub fn catch_keyed(&mut self, scroll: u32) {
        let id = self.identity(scroll);
        if self.flights.moving.iter().any(|m| m.scroll == id && m.keyed) {
            self.cancel_scroll(scroll);
        }
    }

    pub fn is_moving(&self) -> bool {
        !self.flights.pending.is_empty() || !self.flights.moving.is_empty()
    }

    fn reveals(&self) -> impl Iterator<Item = &Motion> {
        self.flights.moving.iter().filter(|m| matches!(m.request.aim, Aim::Centered(_) | Aim::Minimal { .. }))
    }

    pub fn reveal_flights(&self) -> impl Iterator<Item = (&str, Flight)> {
        self.reveals().map(|m| (m.request.id.as_str(), m.flight))
    }

    pub(crate) fn reveal_goal(&self, scroll: InstanceId, shown: f64) -> Option<f64> {
        self.reveals().find(|m| m.scroll == scroll && m.flight.shown == shown).map(|m| m.flight.to)
    }

    pub fn scroll_flight(&self, scroll: u32) -> Option<Flight> {
        let id = self.identity(scroll);
        self.flights.moving.iter().find(|m| m.scroll == id).map(|m| m.flight)
    }

    pub fn scroll_goal(&self, scroll: u32) -> Option<f64> {
        let id = self.identity(scroll);
        if let Some(pending) = self.flights.pending.iter().rfind(|p| p.keyed == Some(id)) {
            return self.destination(pending.request.aim, scroll, None).map(|d| d.offset);
        }
        self.scroll_flight(scroll).map(|flight| flight.to)
    }

    pub(crate) fn keep_pressed_host(&mut self, id: Option<InstanceId>) {
        self.flights.pressed_host = id;
    }

    pub(crate) fn keep_focused(&mut self, id: Option<InstanceId>) {
        self.flights.focused = id;
    }

    pub(super) fn keep_targets(&mut self) {
        let Flights { moving, kept, .. } = &mut self.flights;
        kept.clear();
        kept.extend(moving.iter().map(|m| m.target));
    }

    pub(super) fn kept_elements_into(&self, kept: &mut Vec<u32>, spoken: Option<InstanceId>) {
        kept.clear();
        let dragged = self.row_drag.as_deref().map(|drag| drag.id());
        for &id in self.flights.kept.iter().chain(&dragged).chain(&self.flights.focused).chain(&self.flights.pressed_host).chain(&spoken) {
            let mut e = self.live(id).unwrap_or(NIL);
            while e != NIL && !kept.contains(&e) {
                kept.push(e);
                e = self.layout.tree.n(e).parent;
            }
        }
    }

    pub fn move_scrolls<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
        moment: Moment,
    ) -> Result<Moved> {
        self.move_scrolls_with_jumps(session, host, viewport, moment, |_| {})
    }

    pub(crate) fn move_scrolls_with_jumps<H: TextHost>(
        &mut self,
        session: &mut Session<'_>,
        host: &mut H,
        viewport: Size,
        moment: Moment,
        jumped: impl FnMut(InstanceId),
    ) -> Result<Moved> {
        if !self.is_moving() {
            return Ok(Moved::default());
        }
        self.keep_targets();
        session.project(|session| {
            let mut mover = Mover { session, host, viewport, moment, turns: Vec::new(), strips: Vec::new() };
            let result = mover.answer(self, jumped).and_then(|()| mover.advance(self));
            self.rested = None;
            result.map(|()| Moved {
                moves_on: !self.flights.moving.is_empty(),
                turns: mover.turns,
                strips: mover.strips,
            })
        })
    }

    pub(crate) fn carries(&self, session: &Session<'_>, e: u32, id: &str) -> Result<bool> {
        is_named(session, self.instance_of(e) as usize, id)
    }

    pub fn id(&self, session: &Session<'_>, e: u32) -> String {
        self.text_of(session, e, ID)
    }

    pub(crate) fn text_of(&self, session: &Session<'_>, e: u32, key: u16) -> String {
        let instance = &session.instances()[self.instance_of(e) as usize];
        let props = instance.properties.slice(session.properties()).unwrap_or_default();
        let id = props.iter().rev().find(|p| p.key == key).map(|p| p.value);
        id.and_then(|id| session.values().text(id).ok()).unwrap_or_default()
    }

    pub(crate) fn find(&self, session: &Session<'_>, id: &str) -> Result<Option<u32>> {
        self.find_in(session, id, None)
    }

    pub(crate) fn find_in(&self, session: &Session<'_>, id: &str, root: Option<u32>) -> Result<Option<u32>> {
        Ok(self.matches_in(session, id, root, |_| true)?.map(|found| found.1))
    }

    pub(crate) fn find_instance(&self, session: &Session<'_>, id: &str, root: Option<u32>) -> Result<Option<u32>> {
        Ok(self.matches_in(session, id, root, |_| true)?.map(|found| found.0))
    }

    pub fn laid_instance(&self, session: &Session<'_>, at: u32) -> Option<u32> {
        self.instance(self.laid_element(at as usize, session.instances().get(at as usize)?.identity)?)
    }

    fn laid_element(&self, index: usize, identity: InstanceId) -> Option<u32> {
        self.element(index).filter(|&e| self.identity(e) == identity).or_else(|| self.live(identity))
    }

    pub fn mounted_instance(&self, identity: InstanceId) -> Option<u32> {
        self.instance(self.live(identity)?)
    }

    pub fn instance_has_id(&self, session: &Session<'_>, at: u32, name: &str) -> Result<bool> {
        let element = self.element(at as usize).ok_or(crate::values::Error::InvalidReference)?;
        self.carries(session, element, name)
    }

    pub fn unique_instance(&self, session: &Session<'_>, id: &str, root: Option<u32>) -> Result<[Option<u32>; 2]> {
        let root = match root {
            Some(at) => Some(self.element(at as usize).ok_or(crate::values::Error::InvalidReference)?),
            None => None,
        };
        let start = root.and_then(|e| self.instance(e)).unwrap_or(0);
        self.unique_from(session, id, start, root)
    }

    pub fn unique_row_part(&self, session: &Session<'_>, id: &str, row: u32) -> Result<[Option<u32>; 2]> {
        let Some(item) = session.instances().get(row as usize) else { return Ok([None; 2]) };
        let Some(root) = self.laid_element(row as usize, item.identity) else { return Ok([None; 2]) };
        self.unique_from(session, id, row, Some(root))
    }

    fn unique_from(&self, session: &Session<'_>, id: &str, start: u32, root: Option<u32>) -> Result<[Option<u32>; 2]> {
        let mut first = None;
        let second = self.matches_from(session, id, start, root, |at| {
            if first.is_some() { return true }
            first = Some(at);
            false
        })?;
        Ok([first, second.map(|found| found.0)])
    }

    fn matches_in(&self, session: &Session<'_>, id: &str, root: Option<u32>, accept: impl FnMut(u32) -> bool) -> Result<Option<(u32, u32)>> {
        let start = root.and_then(|e| self.instance(e)).unwrap_or(0);
        self.matches_from(session, id, start, root, accept)
    }

    fn matches_from(&self, session: &Session<'_>, id: &str, start: u32, root: Option<u32>, mut accept: impl FnMut(u32) -> bool) -> Result<Option<(u32, u32)>> {
        for (index, item) in session.instances().iter().enumerate().skip(start as usize) {
            if index != start as usize && item.parent.is_none_or(|p| p < start) && root.is_some() { break }
            if !is_named(session, index, id)? { continue }
            let Some(e) = self.laid_element(index, item.identity) else { continue };
            let transparent = self.layout.tree.n(e).kind.transparent();
            if !transparent && !self.is_left_out(e, false) && root.is_none_or(|ancestor| self.lies_in(e, ancestor)) && accept(index as u32) {
                return Ok(Some((index as u32, e)));
            }
        }
        Ok(None)
    }

    fn build_row(
        &mut self,
        session: &mut Session<'_>,
        id: &str,
        within: Option<InstanceId>,
    ) -> Result<Option<InstanceId>> {
        let Some((identity, row)) = self.matching_row(session, id, within)? else { return Ok(None) };
        self.build_row_at(session, identity, row)
    }

    pub(crate) fn matching_row(
        &self, session: &mut Session<'_>, id: &str, within: Option<InstanceId>,
    ) -> Result<Option<(InstanceId, u32)>> {
        let within = within.and_then(|row| self.live(row));
        let (mut shown, mut left) = (Vec::new(), Vec::new());
        for &list in &self.lists {
            if self.host_rows(list).is_some() || within.is_some_and(|row| !self.lies_in(list, row)) {
                continue;
            }
            if self.is_left_out(list, false) { &mut left } else { &mut shown }.push(list);
        }
        shown.extend(left);
        for list in shown {
            let identity = self.identity(list);
            if session.lazy_rows(identity).is_none() {
                continue;
            }
            let Some(row) = session.row_with_id(identity, id)? else { continue };
            return Ok(Some((identity, row)));
        }
        Ok(None)
    }

    pub(crate) fn build_row_at(
        &mut self,
        session: &mut Session<'_>,
        list: InstanceId,
        row: u32,
    ) -> Result<Option<InstanceId>> {
        let Some((_, now)) = session.lazy_rows(list) else { return Ok(None) };
        let mut built = session.retained_rows(list).unwrap_or_default().to_vec();
        built.extend(now);
        built.push(row);
        built.sort_unstable();
        let (range, retained) = split(built, &(row..row + 1));
        session.step(&[Event::RowsWith(list, range, &retained)])?;
        self.note(session);
        self.learn(session)?;
        self.sync_rows(session)?;
        self.flights.built = true;
        let made = self.live(list).and_then(|e| built_row(&self.layout.tree, e, row));
        Ok(made.map(|e| self.identity(e)))
    }

    pub(crate) fn build_rows_with_fields(&mut self, session: &mut Session<'_>) -> Result<bool> {
        let mut builds = false;
        let mut index = 0;
        while let Some(&list) = self.lists.get(index) {
            index += 1;
            let id = self.identity(list);
            let Some((count, now)) = session.lazy_rows(id) else { continue };
            let holds_fields = || session.list_node(id).is_some_and(|node| {
                session.document().tree.finds(NodeId(node), |node| Kind::from_code(node.kind).is_some_and(Kind::is_input))
            });
            if now == (0..count) || self.host_rows(list).is_some() || !holds_fields() {
                continue;
            }
            session.step(&[Event::RowsWith(id, 0..count, &[])])?;
            self.note(session);
            self.learn(session)?;
            self.sync_rows(session)?;
            builds = true;
        }
        Ok(builds)
    }

    fn pending_reveal(&mut self, list: u32) -> Option<u32> {
        let tree = &mut self.layout.tree;
        if !tree.is_live(list) || tree.host_kind(list) != Some(Kind::HList) {
            return None;
        }
        let mut scroll = tree.host(list);
        while let Some(e) = scroll.filter(|&e| tree.n(e).kind != Kind::HScroll) {
            scroll = tree.host(e);
        }
        let scroll = scroll?;
        let state = tree.scroll(scroll).copied()?;
        let known = state.target == EMPTY_REVEAL || state.revealed == state.target;
        if known || tree.find(scroll, state.target).is_some() || self.is_left_out(list, true) {
            return None;
        }
        Some(scroll)
    }

    pub(super) fn has_unbuilt_reveal(&mut self) -> bool {
        for index in 0..self.lists.len() {
            let list = self.lists[index];
            if self.pending_reveal(list).is_some() {
                return true;
            }
        }
        false
    }

    pub(super) fn build_revealed(&mut self, session: &mut Session<'_>) -> Result<()> {
        if !self.has_unbuilt_reveal() {
            return Ok(());
        }
        for list in self.lists.clone() {
            let Some(scroll) = self.pending_reveal(list) else { continue };
            let id = self.text_of(session, scroll, REVEAL);
            let list = self.identity(list);
            self.build_row(session, &id, Some(list))?;
        }
        Ok(())
    }

    fn is_seen(&mut self, e: u32) -> bool {
        let root = self.root();
        let mut child = e;
        loop {
            let tree = &mut self.layout.tree;
            if tree.style(child).has(flag::HIDDEN) {
                return false;
            }
            if child == root {
                return true;
            }
            let node = tree.n(child);
            let (parent, transparent) = (node.parent, node.kind.transparent());
            if parent == NIL {
                return false;
            }
            if let Some(host) = tree.host(child).filter(|_| !transparent) {
                let chosen = if tree.n(host).kind == Kind::Fits {
                    Some(tree.chosen(host))
                } else if tree.is_pager(host) {
                    let (selected, pages) = (tree.selected_page(host), tree.laid(host));
                    Some(if pages.is_empty() { NIL } else { tree.id(pages, selected) })
                } else {
                    None
                };
                if chosen.is_some_and(|c| c != child) {
                    return false;
                }
            }
            child = parent;
        }
    }

    fn revised(&self, request: &ScrollRequest, target: u32, scroll: u32) -> Option<f64> {
        if matches!(request.aim, Aim::Offset(_) | Aim::By(_)) {
            return None;
        }
        let found = self.alignment(request.aim, target, None, true)?;
        let fits = found.scroll == scroll && found.offset.is_finite();
        fits.then(|| clamped(found.offset, furthest(&self.layout.tree, scroll)))
    }
}

impl<H: TextHost> Mover<'_, '_, H> {
    fn lay_out(&mut self, page: &mut PageLayout) -> Result<()> {
        page.show_published(self.session, self.host, self.viewport)
    }

    fn lay_out_around(&mut self, page: &mut PageLayout, target: InstanceId, publish: bool) -> Result<()> {
        let mut pagers = Vec::new();
        let mut node = page.live(target).unwrap_or(NIL);
        while node != NIL {
            let tree = &mut page.layout.tree;
            let Some(host) = tree.host(node) else { break };
            let measures = tree.scroll(host).is_some_and(|s| s.measures_pages);
            if tree.is_pager(host) && !measures && !tree.shows_page(host, node) {
                page.layout.release_held_layouts(node);
                pagers.push(page.identity(host));
            }
            node = host;
        }
        for pager in &pagers {
            if let Some(e) = page.live(*pager) {
                page.layout.tree.own_scroll(e).measures_pages = true;
                page.layout.tree.invalidate_from(e);
            }
        }
        let result = if publish {
            self.lay_out(page)
        } else {
            page.show_rows(self.session, self.host, self.viewport)
        };
        for pager in &pagers {
            if let Some(e) = page.live(*pager) {
                page.layout.tree.own_scroll(e).measures_pages = false;
            }
        }
        result
    }

    fn resolve(
        &mut self,
        page: &mut PageLayout,
        id: &str,
        keyed: Option<InstanceId>,
    ) -> Result<Option<u32>> {
        let mut found = match keyed {
            Some(scroll) => page.live(scroll),
            None => page.find(self.session, id)?,
        };
        let mut row = None;
        while found.is_none() {
            let Some(made) = page.build_row(self.session, id, row)? else { return Ok(None) };
            page.flights.kept.push(made);
            self.lay_out(page)?;
            found = page.find(self.session, id)?;
            row = Some(made);
        }
        Ok(found.filter(|&e| !page.is_hidden(e)))
    }

    fn put(&mut self, page: &mut PageLayout, scroll: u32, offset: f64) {
        let tree = &mut page.layout.tree;
        if tree.is_pager(scroll) {
            let distance = offset - tree.offset(scroll).x;
            page.follow_scroll(scroll, distance);
            self.turns.push(Turn { pager: scroll, offset });
        } else if tree.n(scroll).kind == Kind::HScroll {
            let state = tree.own_scroll(scroll);
            state.offset.x = offset;
            state.reveal_from = f64::NAN;
            self.strips.push(page.identity(scroll));
        } else {
            let limit = tree.max_offset(scroll);
            let state = tree.own_scroll(scroll);
            state.offset.y = offset;
            state.sticks_to_bottom = offset >= limit - SLACK;
        }
    }

    fn settle(
        &mut self,
        page: &mut PageLayout,
        request: &ScrollRequest,
        target: InstanceId,
        scroll: InstanceId,
        publish: bool,
    ) -> Result<()> {
        page.flights.kept.push(target);
        self.lay_out_around(page, target, publish)?;
        for _ in 0..SETTLING_ROUNDS {
            let (Some(e), Some(s)) = (page.live(target), page.live(scroll)) else { break };
            let Some(end) = page.revised(request, e, s) else { break };
            if (end - position(&page.layout.tree, s)).abs() <= SLACK {
                break;
            }
            self.put(page, s, end);
            self.lay_out_around(page, target, publish)?;
        }
        Ok(())
    }

    fn goal(&self, page: &PageLayout, scroll: u32) -> Result<Option<f64>> {
        let id = page.identity(scroll);
        let Some(motion) = page.flights.moving.iter().find(|m| m.scroll == id) else {
            return Ok(None);
        };
        let Some(target) = page.live(motion.target) else { return Ok(None) };
        if !page.carries(self.session, target, &motion.request.id)? {
            return Ok(None);
        }
        Ok(page.revised(&motion.request, target, scroll).or(Some(motion.flight.to)))
    }

    fn stick(&mut self, page: &mut PageLayout, scroll: InstanceId, sticks: bool) {
        if let Some(e) = page.live(scroll).filter(|_| sticks) {
            page.layout.tree.own_scroll(e).sticks_to_bottom = true;
        }
    }

    fn answer(&mut self, page: &mut PageLayout, mut jumped: impl FnMut(InstanceId)) -> Result<()> {
        if !page.flights.pending.is_empty() && page.awaits_rows() {
            page.open_rows(f64::INFINITY);
            self.lay_out(page)?;
        }
        for Pending { mut request, keyed, previous_row, flash } in std::mem::take(&mut page.flights.pending) {
            if let (Aim::Minimal { previous, .. }, Some(name)) = (&mut request.aim, previous_row)
                && let Some(row) = self.resolve(page, &name, None)?
            {
                *previous = page.frame_in_page(row).height;
            }
            let Some(e) = self.resolve(page, &request.id, keyed)? else { continue };
            let target = page.identity(e);
            if page.layout.tree.hidden_page(e).is_some() {
                page.flights.kept.push(target);
                self.lay_out_around(page, target, true)?;
            }
            let Some(e) = page.live(target) else { continue };
            let goal = self.goal(page, e)?;
            let found = page.destination(request.aim, e, goal);
            let start = self.moment.now;
            let light = |page: &mut PageLayout, delay: f64| {
                if flash {
                    page.signs.ask(&request.id, crate::display::Sign::Light { start: start + delay });
                }
            };
            let Some(to) = found.filter(|d| d.offset.is_finite()) else {
                light(page, 0.);
                continue;
            };
            let scroll = page.identity(to.scroll);
            let tree = &page.layout.tree;
            let (current, limit) = (position(tree, to.scroll), furthest(tree, to.scroll));
            let mut end = clamped(to.offset, limit);
            let up = tree.n(to.scroll).kind == Kind::Scroll;
            let animates = request.animated && to.animate
                && !self.moment.reduces_motion
                && !tree.is_pager(to.scroll)
                && current != end
                && page.is_seen(e);
            let over = current - clamped(current, limit);
            if up && NavigationPlan::ignores_overscroll(animates, over, current, end, limit) {
                self.stick(page, scroll, to.sticks_to_bottom);
                continue;
            }
            page.cancel_scroll(to.scroll);
            jumped(scroll);
            let (mut from, mut to_bottom) = (current, false);
            let mut timing = curve(up);
            let mut delayed = false;
            if !animates || up {
                self.put(page, to.scroll, end);
                self.settle(page, &request, target, scroll, !animates)?;
                self.stick(page, scroll, to.sticks_to_bottom);
                let Some(s) = page.live(scroll).filter(|_| animates) else {
                    light(page, 0.);
                    continue;
                };
                let tree = &page.layout.tree;
                end = position(tree, s);
                if NavigationPlan::is_settled(current, end) {
                    light(page, 0.);
                    self.lay_out(page)?;
                    continue;
                }
                let plan = NavigationPlan::new(Jump {
                    old: current,
                    presented: current,
                    target: end,
                    viewport: tree.n(s).frame.height,
                    furthest: tree.max_offset(s),
                    replacing: false,
                    content: -current,
                    duration: REVEAL_DURATION,
                    now: self.moment.now,
                });
                from = -plan.start(plan.far);
                delayed = flash && plan.far;
                light(page, if delayed { REVEAL_DURATION } else { 0. });
                if matches!(request.aim, Aim::Centered(_) | Aim::Minimal { .. }) {
                    timing = if plan.far {
                        Curve::new(CurveKind::Bezier([0.5, 1.0 + 0.4 / 3.0, 1.0, 1.0]), REVEAL_DURATION, 0.)
                    } else {
                        slide_curve(REVEAL_DURATION)
                    };
                }
                to_bottom = plan.to_bottom;
                self.put(page, s, from);
                self.stick(page, scroll, to.sticks_to_bottom);
                self.lay_out(page)?;
            }
            let Some(s) = page.live(scroll) else { continue };
            let shown = position(&page.layout.tree, s);
            page.flights.moving.push(Motion {
                flash: delayed,
                scroll,
                target,
                request,
                flight: Flight::new(from, end, shown, to_bottom, timing, self.moment.now),
                keyed: keyed.is_some(),
                sticks_to_bottom: to.sticks_to_bottom,
            });
        }
        Ok(())
    }

    fn advance(&mut self, page: &mut PageLayout) -> Result<()> {
        let mut moves_on = false;
        for mut motion in std::mem::take(&mut page.flights.moving) {
            let (Some(scroll), Some(target)) = (page.live(motion.scroll), page.live(motion.target))
            else {
                continue;
            };
            if !page.carries(self.session, target, &motion.request.id)? || !page.is_seen(target) {
                continue;
            }
            let to_edge = target == scroll && motion.flight.goes_to_bottom();
            let row = page.revised(&motion.request, target, scroll).filter(|_| !to_edge);
            let tree = &page.layout.tree;
            let limit = furthest(tree, scroll);
            match row {
                Some(end) => motion.flight.to = end,
                None => {
                    motion.flight.follow(position(tree, scroll), limit, None, self.moment.now);
                }
            }
            let ends = self.moment.reduces_motion || self.moment.now >= motion.flight.end();
            let place = if ends { motion.flight.to } else { motion.flight.place(self.moment.now) };
            self.put(page, scroll, clamped(place, limit));
            self.stick(page, motion.scroll, motion.sticks_to_bottom);
            motion.flight.shown = position(&page.layout.tree, scroll);
            if ends {
                self.settle(page, &motion.request, motion.target, motion.scroll, true)?;
            } else {
                page.flights.moving.push(motion);
                moves_on = true;
            }
        }
        if moves_on { self.lay_out(page) } else { Ok(()) }
    }
}

fn curve(up: bool) -> Curve {
    if up { NavigationPlan::spring(REVEAL_DURATION) } else { slide_curve(REVEAL_DURATION) }
}
