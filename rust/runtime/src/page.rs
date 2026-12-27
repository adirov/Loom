use crate::{
    access::{self, AccessHost, AccessNode},
    binary::DecodeProfile,
    controls::{
        Point,
        actions::{Actions, Tap},
        batch::{CapturedInstances, Change, Controls, TimedInput},
        drops::{DropContents, DropShield, DropTargets, accepts, lands},
        page::ControlPage,
    },
    display::{Display, Grid},
    document::decode,
    layout::{
        box_model::Size,
        flights::{Moment, Turn},
        page::{PageLayout, TextHost},
    },
    model::{Frame, SlotId, Trust},
    session::{Event, HostRows, Input, OpenError, Session},
    values::{Error, Result},
};
use std::panic::{AssertUnwindSafe, catch_unwind};

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    pub viewport: Size,
    pub now: f64,
    pub reduces_motion: bool,
    pub reduces_transparency: bool,
    pub grid: Grid,
    pub dark: bool,
    pub right_to_left: bool,
    pub row_keep: Option<f64>,
    pub resources: u64,
    pub accessibility: bool,
}

impl Surface {
    fn validate(self) -> Result<()> {
        let density = self.grid.factor * self.grid.backing;
        if !self.now.is_finite()
            || self.row_keep.is_some_and(|n| !n.is_finite() || n < 0.)
            || ![self.viewport.width, self.viewport.height]
                .into_iter()
                .all(|n| (0.0..=1e7).contains(&n))
            || ![self.grid.factor, self.grid.backing, density]
                .into_iter()
                .all(|n| n.is_finite() && n > 0.0 && (n * 1e7).is_finite() && n.recip().is_finite())
        {
            return Err(Error::InvalidReference);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Scroll {
    pub instance: u32,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessAction {
    Press,
    Increment,
    Decrement,
    Named(u32),
    Swipe(u32),
    Link(u32),
    MoveBack,
    MoveForward,
}

pub struct Snapshot<'s, 'doc> {
    pub session_id: u64,
    pub seconds: f64,
    pub moves_on: bool,
    pub pager_turns: &'s [Turn],
    pub resources: u64,
    pub revision: u64,
    pub session: &'s Session<'doc>,
    pub layout: &'s PageLayout,
    pub display: &'s Display,
    pub access: &'s [AccessNode],
}

#[derive(Default)]
struct Interaction {
    controls: Controls,
    actions: Actions,
    view: ControlPage,
    drops: DropTargets,
    text_action_hover: crate::controls::text_actions::TextActionHover,
    revision: u64,
}

impl Drop for Page<'_> {
    fn drop(&mut self) {
        if self.session.has_lazy_rows() {
            self.session.release_row_buffers();
            self.layout.release_row_buffers();
        }
    }
}

pub struct Page<'doc> {
    interaction: Option<Box<Interaction>>,
    pager_turns: Vec<Turn>,
    slides: crate::layout::slides::Slides,
    session: Session<'doc>,
    layout: PageLayout,
    display: Display,
    access: Vec<AccessNode>,
    surface: Surface,
    session_id: u64,
    resources: u64,
    revision: u64,
    failed: bool,
    host_changed: bool,
    host_timers: bool,
    looks_ahead: bool,
    media: Option<MediaTime>,
}

#[derive(Clone, Copy, Default)]
struct MediaTime {
    asked: Option<f64>,
    offset: f64,
}

impl MediaTime {
    const PAUSE: f64 = 1.0;

    fn follow(&mut self, now: f64, host: &mut impl TextHost) {
        if self.asked.is_some_and(|asked| (0.0..Self::PAUSE).contains(&(now - asked))) {
            return;
        }
        let is_first = self.asked.replace(now).is_none();
        let Some(offset) = host.media_time().map(|time| time - now).filter(|offset| offset.is_finite()) else { return };
        if is_first || offset < self.offset || offset > self.offset + Self::PAUSE {
            self.offset = offset;
        }
    }
}

#[derive(Default)]
struct OpenConfig {
    deferred: bool,
    scene_only: bool,
    skip_exits: bool,
    native_loops: bool,
    host_insets: Option<[f64; 2]>,
    host_rows: Vec<HostRows>,
    wallpaper: Option<(crate::display::HostWallpaper, i64)>,
}

impl<'doc> Page<'doc> {
    pub fn open_bytes(
        bytes: &'doc [u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        catch_unwind(AssertUnwindSafe(|| {
            let session = if trust == Trust::App {
                let document = decode(bytes, DecodeProfile::Bundled).map_err(OpenError::Decode)?;
                Session::open_with_host(document, trust, initial, bindings)
                    .map_err(OpenError::Runtime)?
            } else {
                Session::open_restricted(bytes, trust, initial, bindings)?
            };
            Self::open(session, surface, host).map_err(OpenError::Runtime)
        }))
        .unwrap_or(Err(OpenError::Runtime(Error::PageFault)))
    }

    pub fn open_owned(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        Self::open_owned_with_environment(
            bytes,
            trust,
            initial,
            bindings,
            Default::default(),
            surface,
            host,
        )
    }

    pub fn open_owned_with_environment(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        Self::open_owned_configured(
            bytes,
            trust,
            initial,
            None,
            bindings,
            environment,
            surface,
            OpenConfig::default(),
            host,
        )
    }

    pub fn open_scene_only_with_environment(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        Self::open_owned_configured(
            bytes,
            trust,
            initial,
            None,
            bindings,
            environment,
            surface,
            OpenConfig {
                scene_only: true,
                ..OpenConfig::default()
            },
            host,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_hosted_with_environment(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        host_insets: Option<[f64; 2]>,
        wallpaper: (crate::display::HostWallpaper, i64),
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        Self::open_hosted_with_chunks(
            bytes,
            trust,
            initial,
            None,
            bindings,
            environment,
            surface,
            host_insets,
            Vec::new(),
            wallpaper,
            host,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_hosted_with_chunks(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        streamed: Option<crate::session::StreamedSlots<'_>>,
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        host_insets: Option<[f64; 2]>,
        host_rows: Vec<HostRows>,
        wallpaper: (crate::display::HostWallpaper, i64),
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        Self::prepare_hosted(
            bytes, trust, initial, streamed, bindings, environment, surface, host_insets, host_rows, wallpaper,
            false, host,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_hosted(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        streamed: Option<crate::session::StreamedSlots<'_>>,
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        host_insets: Option<[f64; 2]>,
        host_rows: Vec<HostRows>,
        wallpaper: (crate::display::HostWallpaper, i64),
        deferred: bool,
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        Self::open_owned_configured(
            bytes,
            trust,
            initial,
            streamed,
            bindings,
            environment,
            surface,
            OpenConfig {
                scene_only: true,
                skip_exits: true,
                native_loops: true,
                deferred,
                host_insets,
                host_rows,
                wallpaper: Some(wallpaper),
            },
            host,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn open_owned_configured(
        bytes: &[u8],
        trust: Trust,
        initial: &[(SlotId, Input<'_>)],
        streamed: Option<crate::session::StreamedSlots<'_>>,
        bindings: &[crate::host::NamedBinding<'_, 'doc>],
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        config: OpenConfig,
        host: &mut (impl TextHost + AccessHost),
    ) -> std::result::Result<Self, OpenError> {
        use crate::document::{cached, shared};
        catch_unwind(AssertUnwindSafe(|| {
            let session = if trust == Trust::App {
                let document = cached(bytes, DecodeProfile::Bundled).map_err(OpenError::Decode)?;
                Session::create(
                    document,
                    trust,
                    initial,
                    streamed,
                    bindings,
                    !config.deferred,
                    Some(Box::new(environment)),
                )
                .map_err(OpenError::Runtime)?
            } else {
                let document = shared(bytes, DecodeProfile::Standard).map_err(OpenError::Decode)?;
                Session::start_restricted_with_chunks(
                    document,
                    trust,
                    initial,
                    streamed,
                    bindings,
                    environment,
                )?
            };
            Self::open_configured(session, surface, config, host).map_err(OpenError::Runtime)
        }))
        .unwrap_or(Err(OpenError::Runtime(Error::PageFault)))
    }

    pub fn open(
        session: Session<'doc>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Self> {
        Self::open_configured(session, surface, OpenConfig::default(), host)
    }

    fn open_configured(
        session: Session<'doc>,
        surface: Surface,
        config: OpenConfig,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Self> {
        surface.validate()?;
        if config.host_insets.is_some_and(|all| all.iter().any(|n| !(0.0..=1e7).contains(n))) {
            return Err(Error::InvalidReference);
        }
        let mut display = Display::default();
        display.scene_only = config.scene_only;
        let facts = session.document().facts();
        display.skip_exits = config.skip_exits;
        display.skip_field_labels = facts.skip_field_labels;
        let reads_media = facts.reads_media;
        let mut layout = PageLayout::default();
        if session.has_lazy_rows() {
            layout.reuse_row_buffers();
        }
        if config.native_loops {
            layout.set_native_loops(true);
        }
        if config.host_insets.is_some() {
            layout.set_host_insets(config.host_insets);
        }
        layout.set_host_rows(config.host_rows);
        if let Some((backdrop, phase)) = config.wallpaper {
            layout.set_wallpaper(backdrop, phase);
        }
        let mut page = Self {
            media: reads_media.then(MediaTime::default),
            interaction: None,
            pager_turns: Vec::new(),
            slides: Default::default(),
            session,
            layout,
            display,
            access: Vec::new(),
            surface,
            session_id: NEXT_ID
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| Error::Limit("session id"))?,
            resources: 0,
            revision: 0,
            failed: false,
            host_changed: config.deferred,
            host_timers: config.deferred,
            looks_ahead: false,
        };
        if config.deferred {
            if page.session.trust() != Trust::App { page.session.suspend_sources(); }
            return Ok(page);
        }
        catch_unwind(AssertUnwindSafe(|| page.present(surface, host, false)))
            .unwrap_or(Err(Error::PageFault))?;
        Ok(page)
    }

    pub fn with_session<T>(
        &mut self,
        run: impl FnOnce(&mut Session<'doc>) -> Result<T>,
    ) -> Result<T> {
        if self.failed {
            return Err(Error::PageFault);
        }
        let before = self.session.revision();
        let answer = catch_unwind(AssertUnwindSafe(|| run(&mut self.session)));
        self.host_changed |= self.session.revision() != before;
        answer.unwrap_or_else(|_| {
            self.failed = true;
            Err(Error::PageFault)
        })
    }

    pub fn set_native_loops(&mut self) {
        self.layout.set_native_loops(true);
    }

    pub fn set_scene_only(&mut self, on: bool) {
        self.display.scene_only = on;
    }

    pub fn set_skip_exits(&mut self, on: bool) {
        self.display.skip_exits = on;
        if on && let Some(scene) = self.display.drawing_mut() {
            scene.exits.clear();
        }
    }

    pub fn ensure_display(&mut self) -> Result<()> {
        if self.failed {
            return Err(Error::PageFault);
        }
        if !self.display.flat_dirty {
            return Ok(());
        }
        let changed = self
            .layout
            .ensure_flat_display(self.surface.viewport, self.surface.grid, &mut self.display);
        if changed && !self.display.skip_field_labels {
            self.display.append_field_labels(&self.layout, &self.session)?;
        }
        if !self.display.is_complete() {
            return Err(Error::Limit("display layers"));
        }
        Ok(())
    }

    pub fn set_host_insets(&mut self, insets: Option<[f64; 2]>) -> Result<()> {
        if insets.is_some_and(|all| all.iter().any(|n| !(0.0..=1e7).contains(n))) {
            return Err(Error::InvalidReference);
        }
        self.host_changed |= self.layout.set_host_insets(insets);
        Ok(())
    }

    pub fn set_host_rows(&mut self, rows: Vec<HostRows>) {
        self.host_changed |= self.layout.set_host_rows(rows);
    }

    pub fn set_looks_ahead(&mut self, on: bool) {
        self.looks_ahead = on;
    }

    pub fn set_wallpaper(&mut self, wallpaper: crate::display::HostWallpaper, phase: i64) {
        self.layout.set_wallpaper(wallpaper, phase);
    }

    pub fn set_timer_wall(&mut self, wall: Option<f64>) {
        self.display.set_timer_wall(wall);
    }

    pub fn slide_targets(&mut self) -> Vec<(u32, f64)> {
        self.slides.targets(&mut self.layout)
    }

    pub fn motion_schedule(&self) -> (bool, f64) {
        let wake = self.display.drawing().and_then(|s| s.wake);
        let immediate = self.layout.charts.waits()
            || self.layout.content_moving()
            || self.slides.moving()
            || self.layout.is_moving()
            || self.layout.awaits_rows()
            || self.layout.has_entrances()
            || self.layout.asks_for_more()
            || self
                .interaction
                .as_ref()
                .is_some_and(|i| i.controls.steps_move(self.surface.now))
            || self.session.scene_moving()
            || self.display.drawing().is_some_and(|s| s.host_physics_moving())
            || wake.is_some_and(|delay| delay <= 0.0);
        let due = [
            if self.host_timers { None } else { self.session.next_deadline() },
            self.display.drawing().and_then(|s| s.next(self.surface.now)),
        ]
        .into_iter()
        .flatten()
        .fold(f64::INFINITY, f64::min);
        (immediate, due)
    }

    pub fn spoken_nodes(&mut self, host: &impl AccessHost) -> Result<Vec<AccessNode>> {
        let focus = self.interaction.as_ref().and_then(|state| state.controls.focus);
        let mut nodes = self.layout.access(&self.session, host, focus)?;
        self.layout.mark_focus(&mut nodes, focus, host.spoken());
        Ok(nodes)
    }

    pub fn snapshot(&self) -> Result<Snapshot<'_, 'doc>> {
        if self.failed {
            return Err(Error::PageFault);
        }
        Ok(Snapshot {
            session_id: self.session_id,
            seconds: self.surface.now,
            moves_on: self.layout.charts.waits() || self.layout.content_moving() || self.slides.moving() || self.layout.is_moving() || self.layout.awaits_rows() || self.layout.has_entrances() || self.layout.asks_for_more() || self.interaction.as_ref().is_some_and(|i| i.controls.steps_move(self.surface.now)) || self.display.drawing().is_some_and(|s| s.wake.is_some()),
            pager_turns: &self.pager_turns,
            resources: self.resources,
            revision: self.revision,
            session: &self.session,
            layout: &self.layout,
            display: &self.display,
            access: &self.access,
        })
    }

    pub fn step(
        &mut self,
        events: &[Event<'_>],
        scrolls: &[Scroll],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Snapshot<'_, 'doc>> {
        if self.failed {
            return Err(Error::PageFault);
        }
        match catch_unwind(AssertUnwindSafe(|| {
            self.advance(events, scrolls, surface, host)
        })) {
            Ok(result) => result?,
            Err(_) => {
                self.failed = true;
                return Err(Error::PageFault);
            }
        }
        if self.layout.charts.waits() || self.interaction.as_ref().is_some_and(|i| i.controls.follows_frames()) {
            let report = TimedInput {
                time: surface.now,
                event: crate::controls::batch::Input::ReportSteps,
            };
            self.control(&[report], surface, host, |_, _, _| Tap::default())?;
        }
        self.snapshot()
    }

    pub fn refresh_environment(
        &mut self,
        environment: crate::environment::Environment<'doc>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Snapshot<'_, 'doc>> {
        self.reconfigure(surface, host, |session| {
            session.refresh_environment(environment)
        })
    }

    pub fn suspend_sources(&mut self) -> Vec<(SlotId, u64)> {
        self.session.suspend_sources()
    }

    pub fn activate_sources(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Snapshot<'_, 'doc>> {
        self.reconfigure(surface, host, Session::activate_sources)
    }

    fn reconfigure(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        update: impl FnOnce(&mut Session<'doc>) -> Result<()>,
    ) -> Result<Snapshot<'_, 'doc>> {
        if self.failed {
            return Err(Error::PageFault);
        }
        surface.validate()?;
        match catch_unwind(AssertUnwindSafe(|| -> Result<()> {
            let captured = self
                .interaction
                .as_ref()
                .map(|state| state.controls.capture_instances(self.session.instances()));
            update(&mut self.session)?;
            self.pager_turns.clear();
            self.present_with_field(surface, host, true, None, captured)?;
            Ok(())
        })) {
            Ok(result) => result?,
            Err(_) => {
                self.failed = true;
                return Err(Error::PageFault);
            }
        }
        self.leave_unseen_focus(host)?;
        self.snapshot()
    }

    pub fn accessibility_action(
        &mut self,
        revision: u64,
        row: u32,
        action: AccessAction,
        tap: Tap,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if self.failed {
            return Err(Error::PageFault);
        }
        let Some(node) = self.access.get(row as usize) else {
            return Ok(false);
        };
        let on_control = matches!(action, AccessAction::Press | AccessAction::Increment | AccessAction::Decrement | AccessAction::Link(_));
        if revision != self.revision || on_control && !node.enabled {
            return Ok(false);
        }
        let instance = node.instance;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let node = &self.access[row as usize];
            let link = match action {
                AccessAction::Press => node.link.clone(),
                AccessAction::Link(index) => {
                    let links = access::text_links(&self.session, &self.layout, node)?;
                    let Some(link) = links.into_iter().nth(index as usize) else { return Ok(false) };
                    Some(link.target)
                }
                _ => None,
            };
            let state = self.interaction.get_or_insert_with(Box::default);
            if state.revision != self.revision {
                state.view.sync(&self.session, &mut self.layout)?;
                state.revision = self.revision;
            }
            let scene = state.view.scene().ok_or(Error::InvalidReference)?;
            let target = scene
                .targets
                .get(instance as usize)
                .ok_or(Error::InvalidReference)?;
            if on_control && target.control.disabled || target.control.busy {
                return Ok(false);
            }
            let captured = state.controls.capture_instances(self.session.instances());
            let mut dispatch = |change| {
                state.actions.dispatch_accessibility(
                    &mut self.session,
                    scene.targets,
                    &mut state.controls,
                    change,
                    tap,
                )
            };
            let performed = match action {
                _ if let Some(target) = link => state.actions.follow_link(&mut self.session, instance, target).map(|()| true),
                AccessAction::Press => dispatch(Change::Activate {
                    instance,
                    local: Some(tap.local),
                }),
                AccessAction::Increment => dispatch(Change::Adjust {
                    instance,
                    direction: 1,
                }),
                AccessAction::Decrement => dispatch(Change::Adjust {
                    instance,
                    direction: -1,
                }),
                AccessAction::Link(_) => Ok(false),
                AccessAction::Named(_)
                | AccessAction::Swipe(_)
                | AccessAction::MoveBack
                | AccessAction::MoveForward => access::perform(&mut self.session, &mut self.layout, instance, action),
            }?;
            if !performed {
                return Ok(false);
            }
            if self.display.show_thumbs(state.controls.thumbs(self.surface.now)) {
                self.layout.redraw();
            }
            self.pager_turns.clear();
            self.present_with_field(self.surface, host, false, None, Some(captured))?;
            Ok(true)
        }))
        .unwrap_or(Err(Error::PageFault));
        self.failed = result.is_err();
        if matches!(result, Ok(true)) {
            self.leave_unseen_focus(host)?;
        }
        result
    }

    pub fn step_inputs(
        &mut self,
        events: &[Event<'_>],
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<(Snapshot<'_, 'doc>, &[Change])> {
        if inputs.is_empty() {
            return self
                .step(events, &[], surface, host)
                .map(|snapshot| (snapshot, &[][..]));
        }
        if inputs.iter().any(|input| !input.time.is_finite())
            || inputs.windows(2).any(|pair| pair[0].time > pair[1].time)
        {
            return Err(Error::InvalidReference);
        }
        self.step(events, &[], surface, host)?;
        self.control(inputs, surface, host, tap)?;
        let changes = self
            .interaction
            .as_ref()
            .ok_or(Error::PageFault)?
            .controls
            .changes();
        Ok((self.snapshot()?, changes))
    }

    pub fn takes_click(&mut self, point: Point, paints_background: bool) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .is_some_and(|state| state.view.takes_click(point, paints_background)))
    }

    pub fn named_instance(&self, name: &str) -> Option<u32> {
        let element = self.layout.find(&self.session, name).ok()??;
        self.layout.instance(element)
    }

    pub fn control_frame(&mut self, instance: u32) -> Result<crate::model::Frame> {
        self.sync_controls()?;
        let state = self.interaction.as_ref().ok_or(Error::PageFault)?;
        state.view.translated_frame(instance).ok_or(Error::PageFault)
    }

    pub fn control_hit(&mut self, point: Point) -> Result<Option<crate::controls::hit::Hit>> {
        self.hit_where(point, |_, control| control.interactive() && !control.busy)
    }

    pub fn text_hit(&mut self, point: Point) -> Result<Option<crate::controls::hit::Hit>> {
        use crate::layout::tree::Kind;
        self.hit_where(point, |kind, _| matches!(Kind::from_code(kind), Some(Kind::Text)))
    }

    fn hit_where(
        &mut self,
        point: Point,
        accepts: impl Fn(u8, crate::controls::widgets::Control) -> bool,
    ) -> Result<Option<crate::controls::hit::Hit>> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let mut walk = crate::controls::hit::HitWalk::default();
        Ok(walk.first(&scene.tree, scene.root, point, |hit| {
            let at = hit.instance as usize;
            accepts(self.session.instances()[at].kind, scene.targets[at].control)
        }))
    }

    pub fn read_accessibility(&mut self) -> Result<Vec<AccessNode>> {
        let focus = self.interaction.as_ref().and_then(|state| state.controls.focus);
        self.layout.access(&self.session, &access::Unattended, focus)
    }

    pub fn foreground_hit(&mut self, point: Point) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .is_some_and(|state| state.view.foreground_hit(point)))
    }

    pub fn hides_native(&mut self, instance: u32) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.hides_native(instance, |_| true)))
    }

    pub fn cursor_at(&mut self, point: Point, button_pointer: bool) -> Result<Option<&str>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.cursor_at(point, button_pointer)))
    }

    pub fn cursor_kind_at(&mut self, point: Point, button_pointer: bool) -> Result<Option<u32>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.cursor_kind_at(point, button_pointer)))
    }

    pub fn tooltip_at(&mut self, point: Point) -> Result<Option<&str>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.tooltip_at(point)))
    }

    pub fn tooltip_target_at(
        &mut self,
        point: Point,
    ) -> Result<Option<(crate::identity::InstanceId, crate::model::Frame)>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.tooltip_target_at(point)))
    }

    pub fn tooltip_for_identity(
        &mut self,
        identity: crate::identity::InstanceId,
    ) -> Result<Option<(&str, crate::model::Frame)>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.tooltip_for_identity(identity)))
    }

    pub fn tooltip_regions(
        &mut self,
        clip: crate::model::Frame,
    ) -> Result<Vec<crate::controls::tooltip::TooltipRegion>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .map(|state| state.view.tooltip_regions(clip))
            .unwrap_or_default())
    }

    pub fn has_text_action(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_text_actions()))
    }

    pub fn text_action_handler(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<crate::controls::text_actions::TextActionHandler>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.text_action_handler(id)))
    }

    pub fn text_action_target_at(
        &mut self,
        point: Point,
    ) -> Result<Option<crate::controls::text_actions::TextActionTarget>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.text_action_target_at(point)))
    }

    pub fn hovered_text_action(&self) -> Option<&crate::controls::text_actions::TextActionHit> {
        self.interaction
            .as_ref()
            .and_then(|state| state.text_action_hover.current())
    }

    pub fn perform_text_action(
        &mut self,
        hit: &crate::controls::text_actions::TextActionHit,
        phase: &str,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if self.failed {
            return Err(Error::PageFault);
        }
        let result = catch_unwind(AssertUnwindSafe(|| -> Result<bool> {
            self.sync_controls()?;
            let Some((disabled, busy, handler)) = self
                .interaction
                .as_ref()
                .and_then(|state| state.view.text_action_target_state(hit.target))
            else {
                return Ok(false);
            };
            if phase != "exit" && (disabled || busy) {
                return Ok(false);
            }
            let captured = self
                .interaction
                .as_ref()
                .map(|state| state.controls.capture_instances(self.session.instances()));
            let before = self.session.revision();
            hit.payload.with_input(|payload| {
                let args = [
                    Input::Text(phase),
                    Input::Text(hit.id.as_str()),
                    payload,
                    Input::Double(hit.frame.x),
                    Input::Double(hit.frame.y),
                    Input::Double(hit.frame.width),
                    Input::Double(hit.frame.height),
                ];
                self.session.step(&[Event::ActivateWith {
                    instance: handler.owner_instance,
                    property: crate::controls::text_actions::ON_TEXT_ACTION,
                    arguments: &args,
                }])
            })?;
            if self.session.revision() != before {
                self.pager_turns.clear();
                self.present_with_field(self.surface, host, false, None, captured)?;
            }
            Ok(true)
        }))
        .unwrap_or(Err(Error::PageFault));
        self.failed = result.is_err();
        if matches!(result, Ok(true)) {
            self.leave_unseen_focus(host)?;
        }
        result
    }

    pub fn reveal_spoiler(
        &mut self,
        target: crate::identity::InstanceId,
        frame: crate::model::Frame,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let hit = crate::controls::text_actions::TextActionHit::new(target, 0, "spoiler")
            .with_frame(frame);
        self.perform_text_action(&hit, "reveal", host)
    }

    pub fn update_text_action_hover(
        &mut self,
        next: Option<crate::controls::text_actions::TextActionHit>,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if self.failed {
            return Err(Error::PageFault);
        }
        self.sync_controls()?;
        let Some(transition) = self
            .interaction
            .as_mut()
            .and_then(|state| state.text_action_hover.update(next))
        else {
            return Ok(false);
        };
        let mut dispatched = false;
        if let Some(old) = transition.exit {
            dispatched |= self.perform_text_action(&old, "exit", host)?;
        }
        if let Some(now) = transition.enter {
            dispatched |= self.perform_text_action(&now, "enter", host)?;
        }
        Ok(dispatched)
    }

    pub fn take_unhandled_link(&mut self) -> Option<String> {
        self.interaction.as_mut()?.actions.unhandled_link.take()
    }

    pub fn takes_drops(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.takes_drops()))
    }

    pub fn drop_shield(&mut self, bounds: crate::model::Frame) -> Result<Option<DropShield>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.drop_shield(bounds, |_| true)))
    }

    pub fn drag_over(
        &mut self,
        point: Point,
        contents: &DropContents,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        self.step(&[], &[], surface, host)?;
        if contents.kinds.is_empty() {
            return Ok(false);
        }
        if self.move_drag(Some(point), contents, surface, host)? {
            self.move_drag(Some(point), contents, surface, host)?;
        }
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| !state.drops.is_empty()))
    }

    pub fn drag_left(
        &mut self,
        contents: &DropContents,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        self.step(&[], &[], surface, host)?;
        self.move_drag(None, contents, surface, host)?;
        Ok(())
    }

    pub fn drop_at(
        &mut self,
        point: Point,
        contents: &DropContents,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        self.step(&[], &[], surface, host)?;
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let target = state
            .view
            .drop_target(point, |target| lands(target, contents.kinds));
        self.report_drag(target, Vec::new(), contents, surface, host)?;
        Ok(target.is_some())
    }

    fn move_drag(
        &mut self,
        point: Option<Point>,
        contents: &DropContents,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let kinds = contents.kinds;
        let under = point.and_then(|point| {
            state
                .view
                .drop_target(point, |target| accepts(target, kinds))
        });
        let chain = state.view.drop_chain(under, kinds);
        self.report_drag(None, chain, contents, surface, host)
    }

    fn report_drag(
        &mut self,
        dropped: Option<u32>,
        chain: Vec<crate::identity::InstanceId>,
        contents: &DropContents,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let change = state.drops.change(&chain, self.session.instances());
        let calls = change.calls(dropped, state.view.targets());
        if !calls.is_empty() {
            let captured = state
                .controls
                .capture_instances(self.session.instances());
            let session = &mut self.session;
            let ran = catch_unwind(AssertUnwindSafe(|| {
                contents.report(&calls, session.trust(), |events| session.step(events))
            }));
            self.failed = ran.is_err();
            ran.unwrap_or(Err(Error::PageFault))?;
            self.pager_turns.clear();
            self.present_with_field(surface, host, false, None, Some(captured))?;
        }
        if let Some(state) = &mut self.interaction {
            state.drops.hold(chain);
        }
        Ok(!change.is_empty())
    }

    pub fn link_frames(&mut self, row: u32, host: &mut impl TextHost) -> Result<Vec<Option<Frame>>> {
        let Some(node) = self.access.get(row as usize) else { return Ok(Vec::new()) };
        let links = access::text_links(&self.session, &self.layout, node)?;
        if links.is_empty() {
            return Ok(Vec::new());
        }
        match self.layout.text_spot(&self.session, node.instance, Point::default())? {
            Some(spot) => Ok(host.link_frames(spot, &links, &self.session)),
            None => Ok(vec![None; links.len()]),
        }
    }

    fn sync_controls(&mut self) -> Result<()> {
        let interaction = self.interaction.get_or_insert_with(Box::default);
        if interaction.revision != self.revision || !self.layout.tilts.is_empty() {
            interaction.view.sync(&self.session, &mut self.layout)?;
            interaction.revision = self.revision;
        }
        Ok(())
    }

    fn control(
        &mut self,
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        self.failed = true;
        let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
            self.sync_controls()?;
            let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
            for choice in &mut interaction.view.choices {
                choice.scroll(|instance| {
                    let element = self.layout.element(instance as usize).unwrap_or_default();
                    let scene = self.display.drawing();
                    scene.map_or(0., |s| s.segment_offset(&self.layout, element))
                });
            }
            let before = self.session.revision();
            let changed = self.session.project(|session| {
                interaction.view.reduces_motion = surface.reduces_motion;
                interaction.controls.reduces_motion = surface.reduces_motion;
                let time = (!surface.reduces_motion).then_some(surface.now);
                interaction.view.step(
                    &mut interaction.controls,
                    &mut interaction.actions,
                    session,
                    &mut self.layout,
                    inputs,
                    tap,
                    |spot, session| host.text_link(spot, session),
                )?;
                let changes = interaction.controls.changes();
                let mut changed = interaction.view.row_dirty || before != session.revision();
                for input in inputs {
                    if let crate::controls::batch::Input::Hover { point, .. } = input.event {
                        changed |= self.layout.point_at(Some([point.x, point.y]));
                    }
                }
                let mut redraws = false;
                let mut chosen = Vec::new();
                for &change in changes {
                    changed |= matches!(
                        change,
                        Change::Focus(_) | Change::PressLook(_) | Change::HoverColor(_) | Change::HoverContent(_)
                    );
                    if let Change::Preview { instance, fraction } = change
                        && let Some(target) = interaction.view.targets().get(instance as usize)
                        && let Some(scene) = self.display.drawing_mut()
                    {
                        redraws |= scene.preview_bar(target.identity, fraction);
                    }
                    if let Change::TouchTitles { instance, touch } = change {
                        let id = session.instances()[instance as usize].identity;
                        if let Some(scene) = self.display.drawing_mut() {
                            scene.touch_titles(id, touch, time);
                        }
                        redraws = true;
                    }
                    if let Change::RowSwipe(gesture) = change {
                        let targets = interaction.view.targets();
                        let busy = targets.get(gesture.instance as usize).is_none_or(|t| t.control.busy);
                        let (moved, choice) =
                            self.layout.track_row(gesture, session, host, busy, surface.reduces_motion)?;
                        changed |= moved;
                        chosen.extend(choice.map(Change::RevealOption));
                    }
                    if let Change::Scroll { instance, .. } = change {
                        let e = self
                            .layout
                            .element(instance as usize)
                            .ok_or(Error::InvalidReference)?;
                        self.layout.cancel_scroll(e);
                        changed = true;
                    }
                }
                if !chosen.is_empty() {
                    let captured = interaction.controls.capture_instances(session.instances());
                    let targets = interaction.view.targets();
                    interaction.actions.dispatch(session, targets, &chosen, |_, _, _| Tap::default())?;
                    interaction.controls.rebind_instances(captured, session.instances());
                }
                let held = interaction.controls.held_titles();
                let held = held.map(|at| session.instances()[at as usize].identity);
                if let Some(scene) = self.display.drawing_mut() {
                    redraws |= scene.let_titles_go(held, time);
                }
                redraws |= self.display.show_thumbs(interaction.controls.thumbs(surface.now));
                if redraws {
                    self.layout.redraw();
                }
                Ok(changed || redraws)
            })?;
            let field = interaction.controls.pending_field.take().and_then(|index| {
                match inputs[index].event {
                    crate::controls::batch::Input::Field(update) => Some(update),
                    _ => None,
                }
            });
            if changed || field.is_some() {
                let captured = interaction
                    .controls
                    .capture_instances(self.session.instances());
                self.present_with_field(surface, host, false, field, Some(captured))?;
            }
            Ok(())
        }))
        .unwrap_or(Err(Error::PageFault));
        self.failed = result.is_err();
        result?;
        self.leave_unseen_focus(host)
    }

    fn advance(
        &mut self,
        events: &[Event<'_>],
        scrolls: &[Scroll],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        surface.validate()?;
        for scroll in scrolls {
            if !scroll.distance.is_finite()
                || self.layout.element(scroll.instance as usize).is_none()
            {
                return Err(Error::InvalidReference);
            }
        }
        let captured = self
            .interaction
            .as_ref()
            .map(|state| state.controls.capture_instances(self.session.instances()));
        let prior = self.session.revision();
        self.session.step_with_more(&mut self.layout, events)?;
        let scene_frame = surface.now > self.surface.now && self.session.scene_moving();
        if surface.now > self.surface.now {
            self.session.advance_scene(surface.now)?;
            self.session.advance_physics(self.display.drawing(), surface.now)?;
        }
        self.pager_turns.clear();
        let mut changed = std::mem::take(&mut self.host_changed)
            || scene_frame
            || prior != self.session.revision()
            || self.display.drawing().and_then(|s| s.next(self.surface.now)).is_some_and(|due| surface.now >= due)
            || self.slides.moving() && self.surface.now != surface.now
            || self.layout.is_moving()
            || self.layout.awaits_rows()
            || (self.layout.has_entrances() || self.layout.content_moving()) && self.surface.now != surface.now
            || Surface {
                now: surface.now,
                ..self.surface
            } != surface;
        for scroll in scrolls {
            let e = self
                .layout
                .element(scroll.instance as usize)
                .ok_or(Error::InvalidReference)?;
            self.layout.cancel_scroll(e);
            let mut distance = scroll.distance;
            if self.slides.moving()
                && let Some((_, target)) = self
                    .slides
                    .targets(&mut self.layout)
                    .into_iter()
                    .find(|(strip, _)| *strip == e)
            {
                self.slides.stop(self.layout.identity(e));
                distance += target - self.layout.layout.tree.offset(e).x;
            }
            changed |= self.layout.follow_scroll(e, distance);
            if self.looks_ahead {
                self.layout.look_ahead(e, scroll.distance);
            }
        }
        if changed {
            self.present_with_field(surface, host, false, None, captured)?;
            self.leave_unseen_focus(host)?;
        }
        Ok(())
    }

    fn leave_unseen_focus(&mut self, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(state) = &mut self.interaction else { return Ok(()) };
        let removed = std::mem::take(&mut state.controls.focus_is_removed) && state.controls.focus.is_none();
        let focused = state.controls.focus.and_then(|instance| self.layout.element(instance as usize));
        if !removed && !focused.is_some_and(|e| self.layout.is_out_of_sight(e)) {
            return Ok(());
        }
        self.failed = true;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
            state.controls.set_focus(None);
            let captured = state.controls.capture_instances(self.session.instances());
            self.session.project(|session| {
                state.actions.dispatch(session, state.view.targets(), &[Change::Focus(None)], |_, _, _| Tap::default())
            })?;
            self.present_with_field(self.surface, host, false, None, Some(captured))
        }))
        .unwrap_or(Err(Error::PageFault));
        self.failed = result.is_err();
        result
    }

    fn present(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        environment_changed: bool,
    ) -> Result<()> {
        self.present_with_field(surface, host, environment_changed, None, None)
    }

    fn present_with_field(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        environment_changed: bool,
        field: Option<crate::controls::field_display::FieldUpdate<'_>>,
        captured: Option<CapturedInstances>,
    ) -> Result<()> {
        self.failed = true;
        if let Some(media) = &mut self.media {
            media.follow(surface.now, host);
        }
        self.layout.layout.scale = surface.grid.factor * surface.grid.backing;
        self.layout.layout.right_to_left = surface.right_to_left;
        self.layout.row_keep = surface.row_keep;
        self.layout.reduces_transparency = surface.reduces_transparency;
        self.layout.builds_rows_later = true;
        let theme_changed = surface.dark != self.surface.dark;
        if self.revision == 0 {
            self.layout.theme = self.session.theme(surface.dark);
        } else if theme_changed || environment_changed {
            self.layout.sync(&self.session)?;
            self.layout
                .wear(self.session.theme(surface.dark), &self.session)?;
        }
        if self.revision == 0
            || environment_changed
            || theme_changed
            || surface.right_to_left != self.surface.right_to_left
            || surface.resources != self.surface.resources
            || surface.grid != self.surface.grid
        {
            self.resources = self
                .resources
                .checked_add(1)
                .ok_or(Error::Limit("resources"))?;
            if self.revision != 0 {
                let root = self.layout.root();
                self.layout.layout.tree.invalidate_subtree(root);
            }
        }
        self.layout.build_more_rows();
        self.session
            .show(&mut self.layout, host, surface.viewport)?;
        self.session.dispatch_scrolls(&mut self.layout)?;
        let moved = self.layout.move_scrolls(
            &mut self.session,
            host,
            surface.viewport,
            Moment {
                now: surface.now,
                reduces_motion: surface.reduces_motion,
            },
        )?;
        self.session.dispatch_scrolls(&mut self.layout)?;
        self.layout.follow_rows(&self.session, host, surface.now, surface.reduces_motion)?;
        self.pager_turns.extend(moved.turns);
        let stage = crate::display::Stage {
            reduces_motion: surface.reduces_motion,
            media_offset: self.media.map_or(0.0, |media| media.offset),
            ..crate::display::Stage::at(surface.now)
        };
        if let Some(state) = &mut self.interaction {
            let pointed = match &captured {
                Some(captured) => captured.pointed(),
                None => state.controls.pointed(self.session.instances()),
            };
            self.layout.point(&self.session, pointed)?;
            self.layout.focus_outline_at(&self.session, state.controls.focus, &mut state.view, surface.now, field, None)?;
        }
        self.layout.outlined_at(surface.now, self.session.revision());
        if self.slides.display(&mut self.layout, stage, surface.viewport, surface.grid, &mut self.display)
            && !self.display.skip_field_labels
            && !self.display.flat_dirty
        {
            self.display.append_field_labels(&self.layout, &self.session)?;
        }
        if !self.display.is_complete() {
            return Err(Error::Limit("display layers"));
        }
        if let Some(events) = self
            .display
            .drawing_mut()
            .map(|scene| std::mem::take(&mut scene.timer_events))
            && !events.is_empty()
        {
            static HALF_ARG: [Input<'static>; 1] = [Input::Text("half")];
            static TIMEOUT_ARG: [Input<'static>; 1] = [Input::Text("timeout")];
            let calls: Vec<_> = events
                .into_iter()
                .filter(|note| {
                    self.session
                        .instances()
                        .get(note.instance as usize)
                        .is_some_and(|instance| instance.identity == note.id)
                })
                .map(|note| Event::ActivateWith {
                    instance: note.instance,
                    property: 36,
                    arguments: if note.event == "half" { &HALF_ARG } else { &TIMEOUT_ARG },
                })
                .collect();
            if !calls.is_empty() {
                self.session.step(&calls)?;
            }
        }
        self.layout.look_for_more(&self.session)?;
        if let (Some(state), Some(captured)) = (&mut self.interaction, captured) {
            state.controls.rebind_instances(captured, self.session.instances());
        }
        if surface.accessibility {
            self.access = self.spoken_nodes(host)?;
        } else {
            self.access.clear();
        }
        self.surface = surface;
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(Error::Limit("revision"))?;
        self.failed = false;
        Ok(())
    }
}

pub mod hosted;

#[cfg(test)]
mod control_table;
