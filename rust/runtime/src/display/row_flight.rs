use super::{Affine, Rgba, Shell};
use crate::{
    controls::{
        reveal::{Choice, Gesture, Item, Paint, Row, RowIcon, RowState, Snapshot, Update},
        swipe::{Motion, Resume, drawing_order},
        wheel::Phase,
    },
    identity::InstanceId,
    layout::page::{PageLayout, TextHost, TextItem},
    model::Frame,
    session::Session,
    values::Result,
};
use loom_motion::{
    ButtonLabel, Size, SwipeIcon, SwipeLayout, SwipeMetrics, SwipeMotion, SwipeState,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct RowLabel {
    pub text: Arc<str>,
    pub size: Option<f32>,
    pub color: Rgba,
    pub opacity: f64,
    pub flipped: bool,
}

struct Look {
    color: Rgba,
    title: RowLabel,
    icon: Option<RowLabel>,
}

pub(super) struct ShownButton<'a> {
    pub clip: Frame,
    pub shell: Shell,
    pub color: Rgba,
    pub turn: Affine,
    pub labels: [Option<(&'a RowLabel, Frame, f64)>; 2],
}

fn framed(r: loom_motion::Rect) -> Frame {
    Frame { x: r.min_x(), y: r.min_y(), width: r.width(), height: r.height() }
}

pub(crate) struct RowFlight {
    element: u32,
    size: Size,
    row: Row<SwipeMotion>,
    layout: SwipeLayout,
    icons: Vec<Option<RowIcon>>,
    needs_icons: bool,
    looks: Vec<Look>,
    surface: Option<(Rgba, f64, f64)>,
    sides: [Vec<Item>; 2],
    rtl: bool,
    revision: u64,
    theme: u64,
    active: bool,
}

impl RowFlight {
    pub fn element(&self) -> u32 {
        self.element
    }
    pub(crate) fn controls(&mut self) -> (&mut Row<SwipeMotion>, &SwipeLayout) {
        (&mut self.row, &self.layout)
    }
    pub(crate) fn size(&self) -> Size {
        self.size
    }
    pub fn moving(&self) -> bool {
        self.row.moving()
    }
    pub fn offset(&self) -> f64 {
        self.layout.header(&self.row.run.motion).offset
    }

    pub(super) fn surface(&self, frame: Frame) -> Option<(Shell, Rgba)> {
        let header = self.layout.header(&self.row.run.motion);
        let (mut color, inset, radius) = self.surface.filter(|_| header.surface_opacity > 0.)?;
        let (width, height) = (self.layout.size.width - 2. * inset, self.layout.size.height - 2. * inset);
        if width <= 0. || height <= 0. {
            return None;
        }
        color[3] *= header.surface_opacity;
        let radius = radius.min(width * 0.5).min(height * 0.5).max(0.);
        let frame = Frame { x: frame.x + header.offset + inset, y: frame.y + inset, width, height };
        Some((Shell { frame, radii: [radius; 4], smooth: false }, color))
    }

    pub(super) fn buttons(&self, frame: Frame, mut put: impl FnMut(ShownButton<'_>)) {
        let motion = &self.row.run.motion;
        let header = self.layout.header(motion);
        if header.distance <= 0. {
            return;
        }
        let clip = Frame {
            x: frame.x + header.strip.min_x(),
            y: frame.y + header.strip.min_y(),
            width: header.strip.width(),
            height: header.strip.height(),
        };
        for i in drawing_order(self.layout.direction, self.layout.buttons.len()) {
            let b = self.layout.button_frame(motion, i, header.distance);
            if b.opacity <= 0. {
                continue;
            }
            let x = b.slot.width() * 0.5;
            let y = b.slot.height() * 0.5;
            let transform = Affine::moved(-x, -y)
                .then(Affine::scaled(b.scale, b.scale))
                .then(Affine::moved(x + clip.x + b.slot.min_x(), y + frame.y));
            let shape = transform.bounds(framed(b.background));
            let look = &self.looks[i];
            let mut color = look.color;
            if self.row.highlighted == Some(i) {
                for component in &mut color[..3] {
                    *component *= 0.9;
                }
            }
            color[3] *= b.opacity;
            let radius = (b.radius * b.scale)
                .min(shape.width * 0.5)
                .min(shape.height * 0.5);
            let icon = Frame {
                x: b.icon.min_x() + b.background.min_x(),
                y: b.icon.min_y() + b.background.min_y(),
                ..framed(b.icon)
            };
            put(ShownButton {
                clip,
                shell: Shell {
                    frame: shape,
                    radii: [radius; 4],
                    smooth: false,
                },
                color,
                turn: transform,
                labels: [
                    look.icon.as_ref().map(|label| (label, icon, b.opacity)),
                    Some((&look.title, framed(b.title), b.opacity * b.title_opacity)),
                ],
            });
        }
    }
}

impl RowFlight {
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn close(&mut self, now: f64, reduces: bool) -> bool {
        let motion = &self.row.run.motion;
        let closes = !motion.filling() && motion.wants_open();
        if closes {
            self.row.close(now, !reduces);
        }
        closes
    }

    pub(crate) fn deliver(
        &mut self,
        options: &Snapshot<'_>,
        session: &Session<'_>,
        index: usize,
        busy: bool,
        now: f64,
        reduces: bool,
    ) -> Result<Option<Choice>> {
        let Some(choice) = options.choose(self.layout.direction, index)? else {
            return Ok(None);
        };
        if self.row.options.get(index).map(|item| &item.id) != choice.action_id(session)?.as_ref() {
            return Ok(None);
        }
        let Some(delivery) = self.row.deliver(index, busy, true) else {
            return Ok(None);
        };
        self.row.activate(delivery, self.layout.size.width, now, !reduces);
        self.row.finish_delivery();
        Ok(Some(choice))
    }
}

const INSIDE: f32 = 13.;
const OUTSIDE: f32 = 11.;

fn row_layout(
    host: &mut impl TextHost,
    items: &[Item],
    icons: &[Option<RowIcon>],
    snapshot: &Snapshot<'_>,
    instance: u32,
    size: Size,
    direction: f64,
) -> SwipeLayout {
    let measure = |host: &mut _, text: &str, points| {
        TextHost::line_size(host, text, points, 500., None).unwrap_or_else(|| {
            let item = TextItem { text, line_limit: 1, instance };
            TextHost::text(host, item, size.width).size
        })
    };
    let line = measure(host, " ", OUTSIDE).height.ceil();
    let buttons: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let own = icons.get(at).and_then(Option::as_ref).map(|icon| SwipeIcon {
                size: icon.size,
                offset: icon.offset,
                fits: false,
            });
            let icon = own.or_else(|| Some(&item.icon)
                .filter(|name| !name.is_empty())
                .and_then(|name| host.icon_size(name))
                .map(|s| SwipeIcon {
                    size: Size { width: s.width, height: s.height },
                    offset: 0.,
                    fits: true,
                }));
            let title = measure(host, &item.title, if icon.is_some() { OUTSIDE } else { INSIDE });
            ButtonLabel {
                title: Size { width: title.width.ceil(), height: title.height.ceil() },
                icon,
            }
        })
        .collect();
    SwipeLayout {
        metrics: SwipeMetrics::fitting(size.height, &buttons, snapshot.pills(), line),
        buttons,
        size,
        direction,
        scale: 2.,
    }
}

impl PageLayout {
    fn row_size(&self, element: u32) -> Size {
        let f = self.layout.tree.n(element).frame;
        Size { width: f.width, height: f.height }
    }

    fn row_color(&mut self, paint: Option<&Paint>, or: &str) -> Rgba {
        match paint {
            Some(Paint::Token(s)) => self.theme.token(s),
            Some(Paint::Expression(s)) => {
                let ink = self.theme.ink(s, false);
                self.theme.rgba(ink)
            }
            Some(Paint::Rgba(p)) => p.to_be_bytes().map(|v| f64::from(v) / 255.),
            None => self.theme.token(or),
        }
    }

    fn row_looks(&mut self, items: &[Item], icons: &[Option<RowIcon>], layout: &SwipeLayout) -> Vec<Look> {
        items
            .iter()
            .zip(&layout.buttons)
            .enumerate()
            .map(|(at, (item, button))| {
                let given = icons.get(at).and_then(Option::as_ref);
                let own = self.row_color(item.icon_color.as_ref(), "white");
                let (size, color) = match button.icon {
                    Some(_) => (OUTSIDE, self.row_color(item.text_color.as_ref(), "secondary")),
                    None => (INSIDE, own),
                };
                Look {
                    color: self.row_color(item.color.as_ref(), "accent"),
                    title: RowLabel { text: item.title.as_str().into(), size: Some(size), color, opacity: 1., flipped: false },
                    icon: button.icon.map(|_| RowLabel {
                        text: given.map_or_else(|| item.icon.as_str().into(), |icon| icon.name.clone()),
                        size: None,
                        color: own,
                        opacity: 1.,
                        flipped: given.is_some_and(|icon| icon.flipped),
                    }),
                }
            })
            .collect()
    }

    fn row_surface(&mut self, snapshot: &Snapshot<'_>) -> Result<Option<(Rgba, f64, f64)>> {
        Ok(snapshot.surface()?.map(|(paint, inset, radius)| (self.row_color(Some(&paint), "surface"), inset, radius)))
    }

    fn begin_row(
        &mut self,
        element: u32,
        gesture: Gesture,
        session: &Session<'_>,
        host: &mut impl TextHost,
        reduces: bool,
    ) -> Result<bool> {
        let Some(snapshot) = gesture.options(session)? else {
            return Ok(false);
        };
        self.close_other_rows(element, gesture.time, reduces);
        if let Some(i) = self.row_flights.iter().position(|r| r.element == element) {
            match self.row_flights[i].row.resume(gesture.direction, gesture.time) {
                Resume::Refused => return Ok(false),
                Resume::Continues => return Ok(true),
                Resume::Ended => drop(self.row_flights.remove(i)),
            }
        }
        let Some(flight) = self.new_row(element, gesture, Vec::new(), &snapshot, session, host)? else {
            return Ok(false);
        };
        self.row_flights.push(flight);
        Ok(true)
    }

    fn new_row(
        &mut self,
        element: u32,
        gesture: Gesture,
        icons: Vec<Option<RowIcon>>,
        snapshot: &Snapshot<'_>,
        session: &Session<'_>,
        host: &mut impl TextHost,
    ) -> Result<Option<RowFlight>> {
        let size = self.row_size(element);
        let room = Size { width: (size.width - snapshot.trailing_inset()).max(0.), ..size };
        let mut layout = None;
        let row = snapshot.row(gesture, |items, destructive| {
            layout
                .insert(row_layout(host, items, &icons, snapshot, gesture.instance, room, gesture.direction))
                .parameters(destructive)
        })?;
        let Some((row, layout)) = row.zip(layout) else {
            return Ok(None);
        };
        let looks = self.row_looks(&row.options, &icons, &layout);
        let surface = self.row_surface(snapshot)?;
        let sides = snapshot.sides()?;
        Ok(Some(RowFlight {
            element,
            size,
            row,
            layout,
            icons,
            needs_icons: false,
            looks,
            surface,
            sides,
            rtl: gesture.rtl,
            revision: session.revision(),
            theme: self.theme.generation(),
            active: true,
        }))
    }

    pub fn has_swiped_rows(&self) -> bool {
        !self.row_flights.is_empty()
    }

    pub(crate) fn row_states(&self) -> Vec<RowState> {
        self.row_flights
            .iter()
            .map(|flight| RowState {
                needs_icons: flight.needs_icons,
                ..flight.row.state(self.identity(flight.element), flight.active, flight.rtl)
            })
            .collect()
    }

    pub(crate) fn restore_rows(&mut self, states: Vec<RowState>) {
        self.given_rows = Some(states);
        self.redraw();
    }

    fn take_given_rows(&mut self, session: &Session<'_>, host: &mut impl TextHost, reduces: bool) -> Result<()> {
        let Some(states) = self.given_rows.take() else {
            return Ok(());
        };
        let mut shown = std::mem::take(&mut self.row_flights);
        for mut state in states {
            let icons = std::mem::take(&mut state.icons);
            let Some(instance) = session.instances().iter().position(|i| i.identity == state.identity) else {
                continue;
            };
            let Some(element) = self.element(instance) else {
                continue;
            };
            let kept = shown.iter().position(|r| r.element == element && r.row.run.direction == state.direction);
            let flight = match kept {
                Some(at) => {
                    let mut flight = shown.swap_remove(at);
                    flight.needs_icons = false;
                    if flight.icons != icons
                        && let Some(snapshot) = Snapshot::at(session, instance as u32, state.rtl)?
                    {
                        let (room, items) = (flight.layout.size, &flight.row.options);
                        flight.layout = row_layout(host, items, &icons, &snapshot, instance as u32, room, state.direction);
                        flight.looks = self.row_looks(items, &icons, &flight.layout);
                        flight.icons = icons;
                    }
                    Some(flight)
                }
                None => {
                    let gesture = Gesture {
                        instance: instance as u32,
                        identity: state.identity,
                        rtl: state.rtl,
                        phase: Phase::Began,
                        direction: state.direction,
                        translation: 0.,
                        time: state.time,
                    };
                    match gesture.options(session)? {
                        Some(snapshot) => self.new_row(element, gesture, icons, &snapshot, session, host)?,
                        None => None,
                    }
                }
            };
            if let Some(mut flight) = flight {
                flight.active = state.active;
                flight.row.restore(state, !reduces);
                self.row_flights.push(flight);
            }
        }
        Ok(())
    }

    pub(crate) fn track_row(
        &mut self,
        gesture: Gesture,
        session: &Session<'_>,
        host: &mut impl TextHost,
        busy: bool,
        reduces: bool,
    ) -> Result<(bool, Option<Choice>)> {
        let Some(element) = self.element(gesture.instance as usize) else {
            return Ok((false, None));
        };
        if self.identity(element) != gesture.identity
            || gesture.phase == Phase::Began
                && !self.begin_row(element, gesture, session, host, reduces)?
        {
            return Ok((false, None));
        }
        let Some(flight) = self.row_flights.iter_mut().find(|r| r.element == element) else {
            return Ok((false, None));
        };
        let mut choice = None;
        if flight.row.track(gesture, reduces)
            && let Some(options) = gesture.options(session)?
        {
            let index = if flight.layout.direction > 0. { 0 } else { flight.row.options.len() - 1 };
            choice = flight.deliver(&options, session, index, busy, gesture.time, reduces)?;
        }
        Ok((true, choice))
    }

    pub(crate) fn swiped_rows(&self) -> impl Iterator<Item = (InstanceId, bool, [Resume; 2])> {
        self.row_flights.iter().map(|flight| {
            let resumes = [-1., 1.].map(|direction| flight.row.run.resumes(direction));
            (self.identity(flight.element), flight.active, resumes)
        })
    }

    pub(crate) fn close_other_rows(&mut self, element: u32, now: f64, reduces: bool) -> bool {
        let mut closed = false;
        for flight in &mut self.row_flights {
            if std::mem::replace(&mut flight.active, flight.element == element)
                && !flight.active
            {
                if !flight.row.run.motion.filling() {
                    flight.row.close(now, !reduces);
                }
                closed = true;
            }
        }
        closed
    }

    pub(crate) fn close_rows(&mut self, now: f64, reduces: bool) -> bool {
        if self.row_flights.iter().any(|r| r.row.buttons.tracking) {
            return false;
        }
        let mut closed = false;
        for flight in &mut self.row_flights {
            closed |= flight.active && flight.close(now, reduces);
        }
        closed
    }

    pub(crate) fn follow_rows(
        &mut self,
        session: &Session<'_>,
        host: &mut impl TextHost,
        now: f64,
        reduces: bool,
    ) -> Result<()> {
        self.take_given_rows(session, host, reduces)?;
        if self.row_flights.is_empty() {
            return Ok(());
        }
        for mut flight in std::mem::take(&mut self.row_flights) {
            if self.follow_row(&mut flight, session, host, now, reduces)? {
                self.row_flights.push(flight);
            }
        }
        Ok(())
    }

    fn follow_row(
        &mut self,
        flight: &mut RowFlight,
        session: &Session<'_>,
        host: &mut impl TextHost,
        now: f64,
        reduces: bool,
    ) -> Result<bool> {
        let size = self.row_size(flight.element);
        if size != flight.size || self.is_hidden(flight.element) {
            return Ok(false);
        }
        let theme = self.theme.generation();
        if flight.revision == session.revision() && flight.theme == theme {
            return Ok(true);
        }
        flight.revision = session.revision();
        let Some(instance) = self.instance(flight.element) else {
            return Ok(false);
        };
        let Some(snapshot) = Snapshot::at(session, instance, flight.rtl)? else {
            return Ok(false);
        };
        flight.surface = self.row_surface(&snapshot)?;
        if flight.theme != theme {
            flight.theme = theme;
            flight.looks = self.row_looks(&flight.row.options, &flight.icons, &flight.layout);
        }
        let sides = snapshot.sides()?;
        if sides == flight.sides {
            return Ok(true);
        }
        let direction = flight.layout.direction;
        let mut items = Vec::new();
        snapshot.options(direction, &mut items)?;
        let close = match flight.row.update(true, &mut items, flight.active, || now) {
            Update::Ended => return Ok(false),
            Update::Keep => false,
            Update::Close => true,
            Update::Replace { close } => {
                let room = flight.layout.size;
                flight.needs_icons |= !std::mem::take(&mut flight.icons).is_empty();
                flight.layout =
                    row_layout(host, &flight.row.options, &[], &snapshot, instance, room, direction);
                flight.looks = self.row_looks(&flight.row.options, &[], &flight.layout);
                let layout = &flight.layout;
                flight.row.configure(|destructive| layout.parameters(destructive), !reduces);
                close
            }
        };
        flight.sides = sides;
        if close {
            flight.row.close(now, !reduces);
        }
        Ok(true)
    }

    pub(crate) fn tick_rows(&mut self, now: f64) {
        self.row_flights.retain_mut(|r| {
            r.row.tick(now);
            r.row.run.motion.state() != SwipeState::Closed
        });
    }

    pub(super) fn row_flight(&self, e: u32) -> Option<&RowFlight> {
        self.row_flights.iter().find(|r| r.element == e)
    }
}

#[cfg(test)]
#[path = "row_swipe_tests.rs"]
mod swipe_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        binary::DecodeProfile,
        display::{Display, Grid, Stage},
        document::decode,
        layout::{box_model, engine::TextAnswer, tree::Kind},
        model::Trust,
    };

    struct Lines;

    impl TextHost for Lines {
        fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
            let size = box_model::Size { width: item.text.len() as f64 * 7.25, height: 16.0 };
            TextAnswer { size, reusable: true }
        }

        fn image(&mut self, _: &str) -> box_model::Size {
            box_model::Size::default()
        }
    }

    #[test]
    fn a_swiped_row_is_not_kept_while_the_list_scrolls() {
        let hex = include_str!("../../tests/fixtures/display-swipes.txt").trim();
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(byte).collect();
        let viewport = box_model::Size { width: 420.0, height: 700.0 };
        let mut pages = [(); 2].map(|_| {
            let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
            let session = Session::open(document, Trust::App).unwrap();
            (session, PageLayout::default(), Display::default())
        });
        let (mut swiped, mut kept, mut row) = (0, [0; 2], None);
        for turn in 0..130 {
            pages[1].2 = Display::default();
            let time = f64::from(turn) / 60.0;
            for (session, page, display) in &mut pages {
                let find = |page: &PageLayout, kind, at: f64| {
                    let elements = (0..session.instances().len()).filter_map(|i| page.element(i));
                    let mut found = elements.filter(|&e| page.layout.n(e).kind == kind);
                    found.find(|&e| page.layout.n(e).frame.y >= at)
                };
                if let Some(scroll) = find(page, Kind::Scroll, 0.0) {
                    page.scroll_by(scroll, 3.0);
                }
                if turn == 20 {
                    let e = find(page, Kind::HStack, 400.0).unwrap();
                    row = Some((page.instance_of(e), page.identity(e)));
                }
                let phase = match turn {
                    20 => Some((Phase::Began, 0.0)),
                    21..40 => Some((Phase::Changed, -2.0 * f64::from((turn - 20).min(40 - turn)))),
                    40 => Some((Phase::Ended, 0.0)),
                    _ => None,
                };
                if let Some((phase, translation)) = phase {
                    let (instance, identity) = row.unwrap();
                    let gesture =
                        Gesture { instance, identity, rtl: false, phase, direction: -1.0, translation, time };
                    page.track_row(gesture, session, &mut Lines, false, false).unwrap();
                }
                session.show(page, &mut Lines, viewport).unwrap();
                page.display_at(Stage::at(time), viewport, Grid::default(), display);
            }
            let [(.., kept_page, shown), (.., anew)] = &pages;
            assert_eq!(shown.layers, anew.layers, "{turn}");
            assert_eq!(shown.ops, anew.ops, "{turn}");
            let flights = |display: &Display| format!("{:?}", display.flight_groups());
            assert_eq!(flights(shown), flights(anew), "{turn}");
            if !kept_page.row_flights.is_empty() {
                assert_eq!(shown.kept_layers(), 0, "{turn}");
                swiped += usize::from(!shown.flight_groups().is_empty());
            } else if shown.kept_layers() > 0 {
                kept[usize::from(turn > 40)] += 1;
            }
        }
        assert!(swiped > 15 && kept[0] > 10 && kept[1] > 3, "{swiped} {kept:?}");
    }
}
