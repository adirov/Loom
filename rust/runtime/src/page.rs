use crate::{
    access::{self, AccessHost, AccessNode},
    binary::DecodeProfile,
    controls::{
        Point,
        field_drag::FieldRoom,
        field_style::FieldHost,
        actions::{Actions, Tap},
        batch::{CapturedInstances, Change, Controls, Pinch, TimedInput},
        drops::{DropContents, DropShield, DropTargets, accepts, lands},
        edit_menu::{Correction, EditMenu, EditMenus, EditOffer, ShownEditMenu},
        hover::{CursorName, cursor_kind},
        page::ControlPage,
    },
    display::{Display, Exits, FoundMark, Grid, Sign},
    document::decode,
    identity::InstanceId,
    layout::{
        box_model::Size,
        drafts::Draft,
        flights::{Moment, Turn},
        page::{PageLayout, ShownText, TextHost},
        tree::Kind,
    },
    model::{Frame, SlotId, Trust},
    session::{Event, HostRows, Input, OpenError, PendingAnimation, Session},
    values::{Error, Result},
};
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};

use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub enum ContextMenu {
    None,
    Fallback,
    Hit(crate::controls::hit::Hit),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonFeedback {
    pub enabled: bool,
    pub hover: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    pub button_feedback: ButtonFeedback,
    pub indicator: Option<crate::controls::scroll::Indicator>,
    pub viewport: Size,
    pub now: f64,
    pub reduces_motion: bool,
    pub reduces_transparency: bool,
    pub flat_glass: bool,
    pub nests_glass: bool,
    pub overflows_viewport: bool,
    pub inactive: bool,
    pub app_active: bool,
    pub draws_below: f64,
    pub renders_frames: bool,
    pub capturing: bool,
    pub layout_only: bool,
    pub fields: FieldHost,
    pub grid: Grid,
    pub dark: bool,
    pub right_to_left: bool,
    pub row_keep: Option<f64>,
    pub resources: u64,
    pub accessibility: bool,
    pub rests: bool,
}

pub struct HostPlacement {
    pub curve: Option<loom_motion::Curve>,
    pub heights: Vec<(u32, Vec<f64>)>,
    pub holds_hidden_pages: bool,
    pub resize: bool,
    pub reflow: bool,
    pub margin: f64,
    pub least_pass_limit: usize,
    pub measures_per_view: usize,
    pub fractional: bool,
}

impl Surface {
    pub fn apply_grid(&self, layout: &mut PageLayout) {
        layout.layout.scale = self.grid.density();
        layout.layout.interface_scale = self.grid.factor;
        layout.layout.right_to_left = self.right_to_left;
    }

    fn validate(self) -> Result<()> {
        let density = self.grid.factor * self.grid.backing;
        if !self.now.is_finite()
            || self.row_keep.is_some_and(|n| !n.is_finite() || n < 0.)
            || self.indicator.is_some_and(|style| !style.valid())
            || !self.fields.text_field_inset.is_finite()
            || ![self.viewport.width, self.viewport.height, self.draws_below, self.viewport.height + self.draws_below]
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

pub enum PointerTransform<'a> {
    Frame,
    Roll(&'a str, f64),
    Freeze(bool),
    Suspend(bool),
    Reset,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LoopPause {
    #[default]
    FollowWindow,
    None,
    All,
    Below(String),
}

#[derive(Clone, Copy, Debug)]
pub struct Scroll {
    pub instance: u32,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AccessAction {
    Press,
    Menu(Option<usize>),
    SetSlider(f64),
    Increment,
    Decrement,
    Named(u32),
    Swipe(u32),
    Link(u32),
    Segment(u32),
    ScrollTo(f64),
    StepField(u32, bool),
    SetField(u32, f64),
    Token(u32),
    Reveal(Option<u32>),
    Chart(u32),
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
    pub viewport: Size,
    pub tooltip: Option<crate::controls::tooltip::ShownTooltip<'s>>,
    pub edit_menus: [Option<ShownEditMenu<'s>>; 2],
}

impl Snapshot<'_, '_> {
    pub fn spoken_field(&self, row: u32) -> Result<Option<access::SpokenField<'_>>> {
        match self.access.get(row as usize) {
            Some(node) => access::spoken_field(self.session, self.layout, node),
            None => Ok(None),
        }
    }

    pub fn has_tab_bar(&self) -> bool {
        self.layout.tabs.element().is_some()
    }
}

struct ToldView<'a> {
    view: &'a ControlPage,
    area: crate::model::Frame,
}

impl access::ToldPlaces for ToldView<'_> {
    fn frame(&self, instance: u32, part: Option<crate::model::Frame>) -> Option<(crate::model::Frame, Option<crate::model::Frame>)> {
        self.view.told_frame(instance, part, self.area)
    }

    fn is_interactive(&self, instance: u32) -> bool {
        self.view.answers(instance)
    }

    fn text_action_owner(&self, instance: u32) -> Option<u32> {
        if !self.view.has_text_actions() { return None }
        self.view.text_action_handler_for_instance(instance).map(|handler| handler.owner_instance)
    }
}

#[derive(Default)]
struct Interaction {
    controls: Controls,
    actions: Actions,
    view: ControlPage,
    drops: DropTargets,
    edit_menus: EditMenus,
    text_action_hover: crate::controls::text_actions::TextActionHover,
    revision: Option<u64>,
    rich_text: Option<(u64, u32, bool)>,
    resting: crate::controls::tooltip::RestingPointer,
    typing: Option<crate::controls::typing::Typing>,
    typing_system: Option<crate::controls::input_keys::System>,
    entry: Option<crate::identity::InstanceId>,
    entry_clicks: i64,
    activation: Option<(u64, InstanceId)>,
}

fn typing_lines(session: &Session<'_>, props: &[crate::session::EvaluatedProperty]) -> (bool, bool, usize) {
    use crate::controls::{editing::FieldActions, field_label::{LINE_LIMIT, SECURE}};
    let values = session.values();
    let value = |key| props.iter().rev().find(|p| p.key == key && p.action.is_none()).map(|p| p.value);
    let secure = value(SECURE).is_some_and(|v| values.truth(v).unwrap_or(true));
    let line_limit = value(LINE_LIMIT).and_then(|v| values.integer(v)).unwrap_or(1);
    let limit = value(64).and_then(|v| values.integer(v)).unwrap_or(0).max(0) as usize;
    let field = FieldActions { plain: true, line_limit, secure, ..Default::default() };
    (field.takes_lines(), secure, limit)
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
    follows_pointer: bool,
    reveals_focus: bool,
    framed_at: Option<f64>,
    slides: crate::layout::slides::Slides,
    session: Box<Session<'doc>>,
    layout: Box<PageLayout>,
    display: Box<Display>,
    access: Vec<AccessNode>,
    speech: access::PageSpeech,
    surface: Surface,
    session_id: u64,
    resources: u64,
    revision: u64,
    failed: bool,
    retries: bool,
    reports_edits: bool,
    host_changed: bool,
    why: String,
    why_ids: Vec<u64>,
    told_offsets: Vec<(InstanceId, [f64; 2])>,
    pending_environment: bool,
    host_animation: Option<PendingAnimation>,
    host_timers: bool,
    looks_ahead: bool,
    loop_pause: LoopPause,
    media: Option<MediaTime>,
    cancelled_row_move: Option<(InstanceId, u32, u32)>,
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
    exits: Exits,
    native_loops: bool,
    host_insets: Option<[f64; 2]>,
    host_rows: Vec<HostRows>,
    wallpaper: Option<(crate::display::HostWallpaper, i64)>,
    draws_pins: bool,
    host_animates: bool,
    loop_pause: LoopPause,
}

fn settle_switches(choices: &mut Vec<crate::controls::widgets::ToggleChoice>, session: &Session<'_>) {
    if choices.is_empty() {
        return;
    }
    choices.retain_mut(|choice| {
        let Some(instance) = session.instances().iter().find(|instance| instance.identity == choice.id) else {
            return false;
        };
        let Some(properties) = instance.properties.slice(session.properties()) else {
            return false;
        };
        let mut stamp = std::hash::DefaultHasher::new();
        for property in properties {
            property.key.hash(&mut stamp);
            match session.values().text(property.value) {
                Ok(text) => text.hash(&mut stamp),
                Err(_) => format!("{:?}", property.value).hash(&mut stamp),
            }
        }
        let value = crate::controls::tracking::current(session, properties) != 0.;
        choice.outlives_render(stamp.finish() as u32, value)
    });
}

fn show_switches(controls: &Controls, session: &Session<'_>, scene: &mut crate::display::Scene) -> bool {
    let identity = |at: u32| session.instances().get(at as usize).map(|instance| instance.identity);
    let held = controls.held_switch().and_then(|(at, preview)| Some((identity(at)?, preview)));
    let chosen = controls.switch_choices.iter().map(|choice| (choice.id, choice.side));
    scene.switches(held, chosen)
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
            false, false, false, LoopPause::FollowWindow, host,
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
        draws_pins: bool,
        host_animates: bool,
        loop_pause: LoopPause,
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
                exits: Exits::Hosted,
                native_loops: cfg!(target_vendor = "apple") && !surface.renders_frames,
                deferred,
                host_insets,
                host_rows,
                wallpaper: Some(wallpaper),
                draws_pins,
                host_animates,
                loop_pause,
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
            Self::open_configured(Box::new(session), surface, config, host).map_err(OpenError::Runtime)
        }))
        .unwrap_or(Err(OpenError::Runtime(Error::PageFault)))
    }

    pub fn open(
        session: Session<'doc>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Self> {
        Self::open_configured(Box::new(session), surface, OpenConfig::default(), host)
    }

    #[inline(never)]
    fn open_configured(
        session: Box<Session<'doc>>,
        surface: Surface,
        config: OpenConfig,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Self> {
        surface.validate()?;
        if config.host_insets.is_some_and(|all| all.iter().any(|n| !(0.0..=1e7).contains(n))) {
            return Err(Error::InvalidReference);
        }
        let mut display = Box::<Display>::default();
        display.scene_only = config.scene_only;
        let facts = session.document().facts();
        display.exits = config.exits;
        display.skip_field_labels = facts.skip_field_labels;
        let reads_media = facts.reads_media;
        let mut layout = Box::<PageLayout>::default();
        if session.has_lazy_rows() {
            layout.reuse_row_buffers();
        }
        layout.layout.holds_hidden_pages = matches!(config.exits, Exits::Hosted) && facts.holds_hidden_pages;
        layout.limits.draws_pins = config.draws_pins;
        layout.host_animates = config.host_animates;
        layout.entrances.retained = config.exits == Exits::Hosted;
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
            follows_pointer: false,
            reveals_focus: false,
            framed_at: None,
            slides: Default::default(),
            session,
            layout,
            display,
            access: Vec::new(),
            speech: access::PageSpeech::default(),
            surface,
            session_id: NEXT_ID
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| Error::Limit("session id"))?,
            resources: 0,
            revision: 0,
            failed: false,
            retries: false,
            reports_edits: config.exits == Exits::Hosted,
            host_changed: config.deferred,
            why: String::new(),
            why_ids: Vec::new(),
            told_offsets: Vec::new(),
            pending_environment: false,
            host_animation: None,
            host_timers: config.deferred,
            looks_ahead: false,
            loop_pause: config.loop_pause,
            cancelled_row_move: None,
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
        let active = self.interaction.as_mut().filter(|state| state.controls.tracks_instances());
        let held = active.map(|state| (state.controls.capture(&mut self.session), state));
        let answer = catch_unwind(AssertUnwindSafe(|| run(&mut self.session)));
        if self.session.revision() != before {
            { self.host_changed = true; crate::why::host(line!()); }
            if let Some(asked) = self.session.pending_animation()
                && self.host_animation.is_none_or(|kept| asked.curve.duration > kept.curve.duration)
            {
                self.host_animation = Some(asked);
            }
            if let Some((captured, state)) = held {
                state.controls.rebind(captured, &mut self.session);
            }
        }
        answer.unwrap_or_else(|_| {
            self.failed = true;
            Err(Error::PageFault)
        })
    }

    pub fn take_cancelled_row_move(&mut self, list: InstanceId, from: u32, to: u32) -> bool {
        self.cancelled_row_move.take() == Some((list, from, to))
    }

    pub fn keep_measured_changes(&mut self, keeps: bool) {
        self.session.keeps_measured = keeps;
    }

    pub fn project_changes(&mut self, mut rows: Vec<HostRows>, only: Option<InstanceId>) -> Result<()> {
        let instances = self.session.instances();
        for held in self.interaction.iter().flat_map(|state| state.controls.held_instances()).flatten() {
            let mut at = instances.get(held as usize);
            while let Some(item) = at {
                at = item.parent.and_then(|list| instances.get(list as usize));
                if let (Some(row), Some(list)) = (item.row_index, at) {
                    if only.is_none_or(|id| id == list.identity) {
                        rows.iter_mut().filter(|host| host.node == list.node.0).for_each(|host| host.keep(row));
                    }
                }
            }
        }
        self.with_session(|session| session.project_list_changes(&rows, only))
    }

    pub fn suppress_row_motion(&mut self, suppress: bool) {
        self.layout.movers.updates.suppress_rows = suppress;
    }

    pub fn hold_row_content(&mut self, holds: bool) {
        self.layout.movers.updates.rigid_rows = holds;
    }

    pub fn set_structural_animation(&mut self, duration: f64) {
        self.layout.structural_animation = duration;
    }

    pub fn repeat_rows(&mut self) {
        if self.layout.reuses_rows && let Some(scene) = self.display.drawing_mut() {
            scene.repeat_rows();
        }
    }

    pub fn presented_rolls(&mut self, elements: &[u32]) {
        self.layout.presented_rolls(elements);
    }

    pub fn set_native_loops(&mut self) {
        self.layout.set_native_loops(true);
    }

    pub fn scene_pointer(&mut self, identity: u64, phase: u32, point: [f64; 2]) -> Option<(&'static str, String, [f64; 4])> {
        if !matches!(phase, 0..=3 | 8) || !point.iter().all(|v| v.is_finite()) { return None; }
        let mode = if phase == 0 && !self.session.has_handler("tap3d") { 9 } else { phase };
        let (id, [x, y, z]) = self.session.pointer_in_scene(identity, point, mode)?;
        let event = match phase {
            2 => "tap3d",
            3 => "hover3d",
            _ => "",
        };
        self.layout.redraw();
        { self.host_changed = true; crate::why::host(line!()); }
        Some((event, id, [x, y, z, 0.]))
    }

    pub fn physics_pointer(&mut self, phase: u32, point: [f64; 2]) -> Option<(&'static str, String, [f64; 4])> {
        let mut flags = phase;
        if self.session.has_handler("tap") { flags |= 8; }
        if self.session.has_handler("drag") || self.session.has_handler("drop") { flags |= 16; }
        let event = self.display.drawing()?.physics_pointer(flags, point, |key| {
            let at = self.layout.mounted_instance(key)?;
            Some(self.layout.element_origin(self.layout.element(at as usize)?))
        })?;
        self.layout.redraw();
        { self.host_changed = true; crate::why::host(line!()); }
        Some(event)
    }

    pub fn holds_body(&self) -> bool {
        self.display.drawing().is_some_and(|scene| scene.holds_body())
    }

    pub fn set_scene_only(&mut self, on: bool) {
        self.display.scene_only = on;
    }

    pub fn set_exits(&mut self, exits: Exits) {
        self.display.exits = exits;
        if exits == Exits::Skipped && let Some(scene) = self.display.drawing_mut() {
            scene.exits.clear();
        }
    }

    pub fn ensure_drawn(&mut self) -> Result<()> {
        if !self.failed && self.display.drawing().is_some_and(|scene| scene.is_behind(&self.layout)) {
            if crate::why::is_on() {
                let shown = self.display.drawing().and_then(|scene| scene.shown_stamp()).unwrap_or_default();
                self.why = format!("again {}", crate::why::parts(shown, self.layout.stamp()));
            }
            self.draw(self.surface)?;
            self.revision = self.revision.checked_add(1).ok_or(Error::Limit("revision"))?;
        }
        self.ensure_field_labels()
    }

    pub fn ensure_field_labels(&mut self) -> Result<()> {
        if self.display.skip_field_labels { Ok(()) } else { self.ensure_display() }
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
        if let Some(scene) = self.display.drawing_mut() { scene.session_id = self.session_id; }
        if !self.display.is_complete() {
            return Err(Error::Limit("display layers"));
        }
        self.refresh_needed_host_texts();
        Ok(())
    }

    fn follow_added_tokens(&mut self, host: &mut impl TextHost, viewport: Size) -> Result<()> {
        self.session.project(|session| {
            for _ in 0..4 {
                if !self.layout.follow_added_tokens(session, host)? {
                    break;
                }
                session.arrange(&mut self.layout, host, viewport)?;
            }
            Ok(())
        })
    }

    pub fn tell_offsets(&mut self, offsets: Vec<(InstanceId, [f64; 2])>) {
        self.told_offsets = offsets;
    }

    pub fn place_host_frames<H: TextHost>(&mut self, host: &mut H, surface: Surface, options: HostPlacement, previous: &[(u32, Option<u64>, [f64; 6], bool, bool)], kept: Vec<(u64, u32)>, opening: (bool, u8, Option<f64>)) -> Result<()> {
        self.validate_render(surface, &[], None)?;
        let laid = self.layout.stamp();
        let timed = crate::why::timed();
        let held = self.interaction.as_ref().map(|state| state.controls.capture(&mut self.session));
        self.layout.host_heights = options.heights;
        let mut windows = self.session.instances().iter().filter_map(|item| {
            let (count, range) = self.session.lazy_rows(item.identity)?;
            let host = self.layout.host_rows.iter().find(|rows| rows.node == item.node.0)?;
            let retained = self.session.retained_rows(item.identity).unwrap_or_default();
            (host.range.end <= count && (range != host.range || retained != host.retained))
                .then(|| Event::RowsWith(item.identity, host.range.clone(), &host.retained))
        }).collect::<Vec<_>>();
        if let Some(curve) = options.curve {
            windows.extend([Event::Animate(curve), Event::Refresh]);
        }
        let animation = self.session.pending_animation();
        if crate::why::is_on() {
            for w in &windows { if let Event::RowsWith(id, range, kept) = w { crate::why::timed().note("window", self.session_id, || format!("{:?} -> {range:?} kept {kept:?} was {:?}", self.session.lazy_rows(*id), self.session.retained_rows(*id))); } }
        }
        self.session.step(&windows)?;
        self.session.keep_animation(animation);
        if self.layout.element(0).is_none() {
            self.layout.learn(&mut self.session)?;
            self.layout.sync(&self.session)?;
        }
        let layout = &mut self.layout.layout;
        layout.holds_hidden_pages = options.holds_hidden_pages;
        layout.visible_resize_only = options.resize;
        layout.visible_reflow_only = options.reflow;
        layout.resize_margin = options.margin;
        layout.least_pass_limit = options.least_pass_limit;
        layout.measures_per_view = options.measures_per_view;
        layout.fractional_frames = options.fractional;
        layout.rows_resized = false;
        self.layout.row_keep = surface.row_keep;
        surface.apply_grid(&mut self.layout);
        let mut size = surface.viewport;
        let unbounded = size.width.is_infinite() || size.height.is_infinite();
        self.layout.ensure_by_identity();
        let mut seen = std::collections::HashSet::new();
        for &(node, id, [x, y, shown, keep, offset, reveal], elastic, stuck) in previous {
            let e = match id {
                Some(id) => self.layout.live(InstanceId(id)),
                None => self.session.instances().iter()
                    .filter(|item| item.node.0 == node && matches!(item.kind, 12 | 30))
                    .filter_map(|item| self.layout.live(item.identity))
                    .find(|&e| seen.insert(e)),
            };
            let Some(e) = e else { continue };
            if self.interaction.as_ref().is_some_and(|state| state.controls.holds_edge(self.layout.instance_of(e))) {
                continue;
            }
            let tree = &mut self.layout.layout.tree;
            let pager = tree.is_pager(e);
            let own = tree.own_scroll(e).offset;
            if !pager && [own.x, own.y] != [x, y] && self.told_offsets.iter().any(|told| Some(told.0.0) == id && told.1 == [x, y]) { continue; }
            let approaching_bottom = stuck && tree.anchors_bottom(e) && y >= 0. && y < tree.max_offset(e);
            let state = tree.own_scroll(e);
            if pager && unbounded { state.measures_pages = true; }
            let same = state.elastic == elastic && state.sticks_to_bottom == stuck;
            state.elastic = elastic;
            state.sticks_to_bottom = stuck;
            if same && state.offset.x == x && state.offset.y == y && (!pager ||
                (state.pager_shown == shown as i32 && state.pager_keep == keep as i32 && state.pager_offset == offset
                    && state.reveal_from.to_bits() == reveal.to_bits() && state.pager_shift == 0.)) { continue }
            { self.host_changed = true; crate::why::host(line!()); }
            let from = state.offset.x;
            state.offset.x = x;
            state.offset.y = y;
            if pager && from != x && state.pager_shown == shown as i32 && state.pager_keep == keep as i32
                && state.pager_offset == offset && state.reveal_from.to_bits() == reveal.to_bits()
            {
                tree.follow_pager(e, from);
            } else if pager {
                state.pager_shown = shown as i32;
                state.pager_keep = keep as i32;
                state.pager_offset = offset;
                state.reveal_from = reveal;
                state.pager_shift = 0.;
            }
            if !approaching_bottom {
                tree.invalidate_from(e);
            }
        }
        if unbounded {
            let measured = self.measure_host(host, size)?;
            if size.width.is_infinite() { size.width = measured.width }
            if size.height.is_infinite() { size.height = measured.height }
        }
        self.surface.viewport = size;
        self.layout.host_kept = kept;
        self.layout.set_host_margin(opening.2);
        self.layout.builds_rows_later = opening.0;
        if opening.1 == 2 || !opening.0 && self.layout.awaits_rows() {
            self.layout.open_rows(f64::INFINITY);
        } else if opening.1 == 1 {
            self.layout.build_more_rows();
        }
        self.layout.entrances.clear_edits();
        self.layout.frames_only = true;
        let result = self.session.show(&mut self.layout, host, size).and_then(|_| self.follow_added_tokens(host, size));
        let kept = if crate::why::is_on() { format!("host kept {:?} later {} step {}", self.layout.host_kept, opening.0, opening.1) } else { String::new() };
        self.layout.host_kept.clear();
        self.layout.frames_only = false;
        self.host_changed |= crate::why::host_if(self.layout.stamp() != laid, line!());
        timed.note("place", self.session_id, || format!("{} {} {kept}", crate::why::parts(laid, self.layout.stamp()), self.why_rows()));
        if let Some((state, held)) = self.interaction.as_mut().zip(held) {
            state.controls.rebind(held, &mut self.session);
            state.revision = None;
        }
        result
    }

    fn validate_scrolls(&self, scrolls: &[Scroll]) -> Result<()> {
        for scroll in scrolls {
            if !scroll.distance.is_finite()
                || self.layout.element(scroll.instance as usize).is_none()
            {
                return Err(Error::InvalidReference);
            }
        }
        Ok(())
    }

    pub fn validate_render(&self, mut surface: Surface, scrolls: &[Scroll], insets: Option<[f64; 2]>) -> Result<()> {
        if surface.viewport.width == f64::INFINITY { surface.viewport.width = 0.; }
        if surface.viewport.height == f64::INFINITY { surface.viewport.height = 0.; }
        surface.validate()?;
        self.validate_scrolls(scrolls)?;
        Self::validate_insets(insets)
    }

    fn validate_insets(insets: Option<[f64; 2]>) -> Result<()> {
        if insets.is_some_and(|all| all.iter().any(|n| !(0.0..=1e7).contains(n))) {
            return Err(Error::InvalidReference);
        }
        Ok(())
    }

    pub fn set_host_insets(&mut self, insets: Option<[f64; 2]>) -> Result<()> {
        Self::validate_insets(insets)?;
        self.host_changed |= crate::why::host_if(self.layout.set_host_insets(insets), line!());
        Ok(())
    }

    pub fn set_host_heights(&mut self, heights: Vec<(u32, Vec<f64>)>) {
        if self.layout.host_heights != heights {
            self.layout.host_heights = heights;
            { self.host_changed = true; crate::why::host(line!()); }
        }
    }

    pub fn set_host_rows(&mut self, rows: Vec<HostRows>) {
        self.host_changed |= crate::why::host_if(self.layout.set_host_rows(rows), line!());
    }

    pub fn begin_host_frame(&mut self) -> bool {
        self.session.batches_activations = true;
        self.session.has_pending_changes()
    }

    pub fn session(&self) -> &Session<'doc> {
        &self.session
    }

    pub fn set_host_texts(&mut self, names: &[&str]) -> Vec<u32> {
        let current = &self.layout.host_texts;
        if current.len() == names.len() && names.iter().all(|name| current.contains(*name)) {
            return Vec::new();
        }
        let next: std::collections::HashSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let old = std::mem::take(&mut self.layout.host_texts);
        let affected = self
            .layout
            .invalidate_host_texts(&self.session, |name| old.contains(name) != next.contains(name));
        self.layout.host_texts = next;
        self.layout.host_text_layouts.retain_names(&self.layout.host_texts);
        self.resources += 1;
        { self.host_changed = true; crate::why::host(line!()); }
        self.refresh_needed_host_texts();
        affected
    }

    pub fn put_host_text_layouts(
        &mut self,
        entries: Vec<(String, i64, crate::layout::host_text::HostTextEntry)>,
    ) -> Vec<u32> {
        if entries.is_empty() {
            return Vec::new();
        }
        let mut names = std::collections::HashSet::with_capacity(entries.len());
        let mut replaced = false;
        for (name, generation, entry) in entries {
            names.insert(name.clone());
            replaced |= self.layout.host_text_layouts.insert(name, generation, entry);
        }
        let affected = self.layout.invalidate_host_texts(&self.session, |name| names.contains(name));
        if replaced {
            self.resources += 1;
        }
        { self.host_changed = true; crate::why::host(line!()); }
        self.refresh_needed_host_texts();
        affected
    }

    pub fn drop_host_texts(&mut self, names: &[&str]) -> Vec<u32> {
        let mut removed = false;
        for &name in names {
            removed |= self.layout.host_text_layouts.remove(name);
        }
        if !removed {
            return Vec::new();
        }
        let affected = self.layout.invalidate_host_texts(&self.session, |name| names.contains(&name));
        self.resources += 1;
        { self.host_changed = true; crate::why::host(line!()); }
        self.refresh_needed_host_texts();
        affected
    }

    pub fn clear_host_text_layouts(&mut self) -> Vec<u32> {
        if !self.layout.host_text_layouts.clear() {
            return Vec::new();
        }
        let affected = self.layout.invalidate_host_texts(&self.session, |_| true);
        self.resources += 1;
        { self.host_changed = true; crate::why::host(line!()); }
        self.refresh_needed_host_texts();
        affected
    }

    pub fn needed_host_texts(&self) -> &[(String, i64)] {
        &self.layout.needed_host_texts
    }

    pub fn refresh_needed_host_texts(&mut self) {
        self.layout.needed_host_texts.clear();
        if self.layout.host_texts.is_empty() {
            return;
        }
        let instances = self.session.instances();
        let properties = self.session.properties();
        let values = self.session.values();
        let host_texts = &self.layout.host_texts;
        let cache = &mut self.layout.host_text_layouts;
        let limit = cache.limit();
        let needed = &mut self.layout.needed_host_texts;
        let mut seen = std::collections::HashSet::new();
        let mut visit = |instance: u32| {
            let Some(item) = instances.get(instance as usize) else {
                return;
            };
            if item.kind != crate::layout::tree::Kind::Text as u8 {
                return;
            }
            let Some(props) = item.properties.slice(properties) else {
                return;
            };
            if crate::controls::field_capture::uses_host_text(item.kind, props, values).unwrap_or(false) {
                return;
            }
            let Some((name, generation)) = crate::layout::host_text::host_text_ref(props, values) else {
                return;
            };
            if !host_texts.contains(name) || !seen.insert((name, generation)) {
                return;
            }
            if !cache.touch(name, generation) && seen.len() <= limit {
                needed.push((name.to_owned(), generation));
            }
        };
        if let Some(scene) = self.display.drawing() {
            let mut hidden_until = 0usize;
            for (at, cmd) in scene.commands.iter().enumerate() {
                match cmd.step {
                    crate::display::Step::Group {
                        effect: crate::display::Effect::Opacity(by),
                        end,
                    } if by <= 0.001 => {
                        hidden_until = hidden_until.max(end as usize);
                    }
                    crate::display::Step::Content(crate::display::Op::Text { .. }) if at >= hidden_until => {
                        visit(cmd.instance);
                    }
                    _ => {}
                }
            }
        } else {
            for (i, layer) in self.display.layers.iter().enumerate() {
                if layer.opacity <= 0.001 {
                    continue;
                }
                let end = self
                    .display
                    .layers
                    .get(i + 1)
                    .map_or(self.display.ops.len(), |next| next.ops as usize);
                if self
                    .display
                    .ops
                    .get(layer.ops as usize..end)
                    .is_some_and(|ops| ops.iter().any(|op| matches!(op, crate::display::Op::Text { .. })))
                {
                    visit(layer.instance);
                }
            }
        }
    }

    pub fn swiped_rows(&self) -> Vec<crate::controls::reveal::RowState> {
        self.layout.row_states()
    }

    pub fn restore_swiped_rows(&mut self, rows: Vec<crate::controls::reveal::RowState>) {
        self.layout.restore_rows(rows);
        { self.host_changed = true; crate::why::host(line!()); }
    }

    pub fn held_swipe(&self) -> Option<crate::controls::swipe::Held> {
        self.interaction.as_ref()?.controls.held_swipe()
    }

    pub fn begin_host_list_moves(&mut self, lists: &[u32]) {
        for &at in lists {
            if let Some(list) = self.layout.element(at as usize) {
                self.layout.row_moves.hosted.push(self.layout.view(list));
            }
        }
    }

    pub fn end_host_list_moves(&mut self) {
        self.layout.row_moves.hosted.clear();
    }

    pub fn follow_row_moves(&mut self, fades: bool, backdrop: Option<&str>) {
        if self.layout.follow_row_moves(fades, backdrop) && self.display.drawing().is_some() {
            self.layout.redraw();
            { self.host_changed = true; crate::why::host(line!()); }
        }
    }

    pub fn set_looks_ahead(&mut self, on: bool) {
        self.looks_ahead = on;
    }

    pub fn set_flat_tabs(&mut self, flat: bool) {
        self.host_changed |= crate::why::host_if(std::mem::replace(&mut self.layout.tabs.flat, flat) != flat, line!());
    }

    pub fn set_tab_motion(&mut self, differs: bool) {
        self.host_changed |= crate::why::host_if(std::mem::replace(&mut self.layout.tabs.turns_motion, differs) != differs, line!());
    }

    pub fn set_loop_pause(&mut self, pause: LoopPause) {
        if self.loop_pause != pause {
            self.loop_pause = pause;
            { self.host_changed = true; crate::why::host(line!()); }
        }
    }

    pub fn set_wallpaper(&mut self, wallpaper: crate::display::HostWallpaper, phase: i64) {
        self.layout.set_wallpaper(wallpaper, phase);
    }

    pub fn align_media(&mut self, time: f64) {
        if let Some(media) = &mut self.media {
            media.asked = Some(self.surface.now);
            media.offset = time - self.surface.now;
        }
    }

    pub fn keep_view_size(&mut self, size: Size) {
        self.session.keep_view_size(size);
    }

    pub fn set_host_timer_wall(&mut self, wall: f64, roots: Option<Vec<crate::identity::InstanceId>>) {
        self.set_timer_wall(Some(wall));
        if let Some(scene) = self.display.drawing_mut() {
            scene.presented_roots = roots;
        }
    }

    pub fn set_gradient_spaces(
        &mut self,
        version: i64,
        spaces: Vec<(&str, f64, i64)>,
        sample: impl Fn(&str, &[f64]) -> Option<Vec<crate::display::Rgba>> + Send + Sync + 'static,
    ) {
        self.layout.host_gradient_spaces(version, spaces, std::sync::Arc::new(sample));
        self.show_rows_again();
    }

    pub fn set_timer_wall(&mut self, wall: Option<f64>) {
        { self.host_changed = true; crate::why::host(line!()); }
        self.display.set_timer_wall(wall);
    }

    pub fn hold_row(&mut self, instance: Option<u32>, key: Option<crate::session::Input<'_>>, offset: f64, once: bool) -> Result<()> {
        self.host_changed |= crate::why::host_if(self.layout.hold_row(&self.session, instance, key, offset, once)?, line!());
        Ok(())
    }

    pub fn host_load_more(&mut self) -> Result<Vec<String>> {
        self.layout.track_more_requests(&self.session)?;
        Ok(self.layout.take_more_requests())
    }

    pub fn set_editor_wheel(&mut self, id: crate::identity::InstanceId, offset: f64, limit: f64) -> Option<()> {
        self.sync_controls().ok()?;
        let at = self.layout.instance_of(self.layout.live(id)?);
        self.interaction.as_mut()?.controls.editor_wheel = Some(crate::controls::chain::Target::new(
            id, at, crate::controls::wheel::Axis::Vertical, offset.clamp(0., limit.max(0.)), limit,
        ));
        Some(())
    }

    pub fn take_editor_wheel(&mut self) -> Option<f64> {
        Some(self.interaction.as_mut()?.controls.editor_wheel.take()?.offset)
    }

    pub fn wheel_axis(&self) -> Option<crate::controls::wheel::Axis> {
        self.interaction.as_ref()?.controls.wheel_axis()
    }

    pub fn glide_owner(&self) -> Option<(crate::identity::InstanceId, u32)> {
        let id = self.interaction.as_ref()?.controls.glide_owner()?;
        Some((id, self.layout.mounted_instance(id)?))
    }

    pub fn scroll_offsets(&self, id: InstanceId) -> Option<(crate::layout::tree::Point, Option<f64>)> {
        let e = self.layout.live(id)?;
        let tree = &self.layout.layout.tree;
        let shown = tree.offset(e);
        let goal = match tree.n(e).kind {
            Kind::Scroll => self.layout.reveal_goal(id, shown.y),
            Kind::HScroll | Kind::TokenField => None,
            _ => return None,
        };
        Some((shown, goal))
    }

    pub fn host_token_edit(&mut self, field: crate::identity::InstanceId, text: &str) -> Option<()> {
        let instance = self.layout.instance_of(self.layout.live(field)?);
        self.layout.hear_typing(&self.session, &[Event::ActivateWith {
            instance,
            property: crate::controls::token_input::ON_CHANGE,
            arguments: &[crate::session::Input::Text(text)],
        }]);
        Some(())
    }

    pub fn take_cleared_tokens(&mut self) -> Vec<(crate::identity::InstanceId, u32)> {
        self.layout.take_cleared_tokens()
    }

    pub fn request_scroll(&mut self, request: crate::layout::request::ScrollRequest) {
        self.layout.scroll_to(request);
    }

    pub fn request_scroll_after(&mut self, request: crate::layout::request::ScrollRequest, previous: Option<&str>) {
        self.layout.scroll_after(request, previous);
    }

    pub fn point_out(&mut self, name: &str, sign: Sign) -> Result<()> {
        if self.failed {
            return Err(Error::PageFault);
        }
        if let Sign::Pulse { start } | Sign::Light { start } = sign
            && !start.is_finite()
        {
            return Err(Error::InvalidReference);
        }
        self.layout.signs.ask(name, sign);
        Ok(())
    }

    pub fn scroll_moved_by(&mut self, request: &crate::layout::request::ScrollRequest) -> Option<(u32, f64)> {
        if self.failed {
            return None;
        }
        self.layout.scroll_moved_by(&mut self.session, request).ok()?
    }

    pub fn slide_motion(&mut self, instance: u32) -> Option<(f64, f64, f64, loom_motion::Curve)> {
        let element = self.layout.element(instance as usize)?;
        self.slides.motion(&mut self.layout, element)
    }

    pub fn slide_targets(&mut self) -> Vec<(u32, f64)> {
        self.slides.targets(&mut self.layout)
    }

    pub fn motion_schedule(&self) -> (bool, f64) {
        self.schedule_without(false)
    }

    pub fn set_host_clock(&mut self, clock: f64) {
        if let Some(scene) = self.display.drawing_mut() {
            scene.clock = clock;
        }
    }

    pub fn adjust_step(&mut self, identity: u64, direction: i32) -> Option<usize> {
        use crate::controls::widgets::Kind::StepSlider;
        self.sync_controls().ok()?;
        let state = self.interaction.as_mut()?;
        let id = InstanceId(identity);
        let instance = state.view.targets().iter().position(|target| {
            target.identity == id && target.control.kind == StepSlider && !target.control.disabled && !target.control.busy
        })? as u32;
        match state.controls.adjust(instance, id, direction)? {
            Change::Pick { index, .. } => Some(index),
            Change::Adjust { .. } => match state.actions.adjustment(&self.session, instance, StepSlider, direction).ok()?? {
                Input::Int(index) => usize::try_from(index).ok(),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn step_thumb(&self, identity: u64, time: f64) -> Option<(f64, Option<f64>)> {
        let controls = &self.interaction.as_ref()?.controls;
        let thumb = controls.step_thumb(crate::identity::InstanceId(identity))?;
        Some((thumb.position(time), controls.step_wake(time)))
    }

    pub fn schedule_without(&self, turns: bool) -> (bool, f64) {
        let wake = self.display.drawing().and_then(|s| if turns { s.wake } else { s.next_wake() });
        let immediate = self.layout.charts.waits()
            || self.layout.content_moving()
            || self.slides.moving()
            || self.layout.is_moving()
            || self.layout.awaits_rows()
            || wake.is_none() && self.layout.needs_entrance_frames()
            || self.layout.asks_for_more()
            || self.layout.answers.is_due
            || self.layout.signs.is_due()
            || self.layout.row_drag.as_ref().is_some_and(|drag| drag.moves(self.surface.now))
            || self
                .interaction
                .as_ref()
                .is_some_and(|i| i.controls.steps_move(self.surface.now) || i.edit_menus.moves())
            || self.session.scene_moving()
            || self.display.drawing().is_some_and(|s| s.host_physics_moving())
            || wake.is_some_and(|delay| delay <= 0.0 || self.surface.renders_frames && delay <= crate::display::FRAME);
        let due = [
            if self.host_timers { None } else { self.session.next_deadline() },
            self.display.drawing().and_then(|s| s.next(self.surface.now, turns)),
            self.tips().and_then(|tips| tips.next_due()),
            self.layout.row_drag.as_ref().and_then(|drag| drag.due()),
            self.interaction.as_ref().and_then(|i| i.controls.step_wake(self.surface.now)).map(|wait| self.surface.now + wait),
            self.interaction.as_ref().and_then(|i| i.typing.as_ref()?.drag.scrolls_at()),
        ]
        .into_iter()
        .flatten()
        .fold(f64::INFINITY, f64::min);
        (immediate, due)
    }

    pub fn spoken_frame(
        &mut self,
        instance: u32,
        identity: crate::identity::InstanceId,
        slide: (u32, f64),
        viewport: crate::model::Frame,
        clipped: bool,
    ) -> Result<Option<crate::model::Frame>> {
        self.sync_controls()?;
        Ok(self.interaction.as_ref().and_then(|state| {
            state.view.spoken_frame(instance, identity, slide, viewport, clipped)
        }))
    }

    pub fn spoken_chart_step(&mut self, instance: u32, index: usize) -> Result<Option<access::SpokenChartChange>> {
        if !access::can_adjust(&self.session, instance)? {
            return Ok(None);
        }
        self.layout.spoken_chart_step(&self.session, instance, index)
    }

    pub fn spoken_nodes(&mut self, host: &impl AccessHost) -> Result<Vec<AccessNode>> {
        let mut rows = self.access_rows(host, false)?;
        access::label_controls(&mut rows);
        Ok(rows)
    }

    pub fn told(&mut self, host: &impl AccessHost, area: crate::model::Frame, text: &mut impl TextHost) -> Result<Option<Vec<access::Told>>> {
        Ok(self.told_nodes(host, area, text, None)?.map(|(_, rows)| rows))
    }

    pub fn told_nodes(&mut self, host: &impl AccessHost, area: Frame, text: &mut impl TextHost, target: Option<u32>) -> Result<Option<(Vec<AccessNode>, Vec<access::Told>)>> {
        self.sync_controls()?;
        let mut nodes = self.access_rows(host, true)?;
        if let Some(instance) = target { nodes.retain(|n| n.instance == instance); }
        let Some(state) = &self.interaction else { return Ok(None) };
        let places = ToldView { view: &state.view, area };
        let Some(rows) = (access::Teller { session: &self.session, layout: &self.layout, scene: self.display.drawing(), places, host }).tell(&nodes, text)? else { return Ok(None) };
        Ok(Some((nodes, rows)))
    }

    pub fn follow_told(&mut self, identity: u64, part: Option<u32>, name: Option<u32>, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        self.sync_controls()?;
        let nodes = self.access_rows(host, true)?;
        let is_told = |node: &AccessNode| {
            node.role != access::Role::ScrollBar && self.session.instances()[node.instance as usize].identity.0 == identity
        };
        let Some(row) = nodes.iter().position(is_told) else { return Ok(false) };
        let action = match (part, name) {
            (Some(part), _) if self.layout.has_segment(nodes[row].element, part as usize) => AccessAction::Reveal(Some(part)),
            (None, Some(name)) => {
                let offered = access::offered_actions(&self.session, &self.layout, nodes[row].instance)?.into_iter().nth(name as usize);
                match offered.map(|offered| offered.action) {
                    Some(action @ (AccessAction::Chart(_) | AccessAction::MoveBack | AccessAction::MoveForward)) => action,
                    _ => return Ok(false),
                }
            }
            _ => return Ok(false),
        };
        self.act_on_told(nodes, row, action, self.surface.now, host)
    }

    pub fn turn_told(&mut self, identity: u64, action: AccessAction, now: f64, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        if !now.is_finite() || !matches!(action, AccessAction::Increment | AccessAction::Decrement | AccessAction::ScrollTo(_)) {
            return Ok(false);
        }
        self.sync_controls()?;
        let nodes = self.access_rows(host, true)?;
        let Some(row) = nodes.iter().position(|node| {
            node.role == access::Role::ScrollBar && self.session.instances()[node.instance as usize].identity.0 == identity
        }) else { return Ok(false) };
        self.act_on_told(nodes, row, action, now, host)
    }

    pub fn act_on_told(&mut self, nodes: Vec<AccessNode>, row: usize, action: AccessAction, now: f64, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        let Some(node) = nodes.get(row) else { return Ok(false) };
        let tap = self.spoken_tap(node, action).unwrap_or_default();
        let kept = std::mem::replace(&mut self.access, nodes);
        let previous = std::mem::replace(&mut self.surface.now, now);
        let follows = self.accessibility_action(self.revision, row as u32, action, tap, host);
        if !matches!(follows, Ok(true)) {
            self.surface.now = previous;
            self.access = kept;
        }
        follows
    }

    fn spoken_tap(&mut self, node: &AccessNode, action: AccessAction) -> Option<Tap> {
        let view = &mut self.interaction.as_mut()?.view;
        let AccessAction::Menu(segment) = action else { return view.tap_at(node.instance, None) };
        let owner = std::iter::successors(Some(node.instance), |&at| self.session.instances().get(at as usize)?.parent)
            .find(|&at| view.targets().get(at as usize).is_some_and(|target| target.on_menu.is_some()))?;
        let Some(segment) = segment else { return view.tap_at(owner, None) };
        let slot = access::segments(&self.session, &self.layout, self.display.drawing(), node).ok()?.items.get(segment)?.frame?;
        let tap = view.tap_at(node.instance, Some(Point { x: slot.x + slot.width / 2., y: slot.y + slot.height / 2. }))?;
        let scene = view.scene()?;
        let local = crate::controls::hit::HitWalk::default().local_point(&scene.tree, scene.root, owner, tap.window)?;
        Some(Tap { local, ..tap })
    }

    fn access_rows(&mut self, host: &impl AccessHost, drawn_controls: bool) -> Result<Vec<AccessNode>> {
        let controls = self.interaction.as_ref().map(|state| &state.controls);
        let focus = controls.and_then(|controls| controls.focus);
        let mut nodes = self.layout.access_rows(&self.session, host, focus, controls, drawn_controls)?;
        self.layout.mark_focus(&mut nodes, focus, host.spoken());
        Ok(nodes)
    }

    pub fn revision(&self) -> Result<u64> {
        if self.failed { return Err(Error::PageFault) }
        Ok(self.revision)
    }

    pub fn snapshot(&self) -> Result<Snapshot<'_, 'doc>> {
        let revision = self.revision()?;
        Ok(Snapshot {
            session_id: self.session_id,
            seconds: self.surface.now,
            moves_on: self.layout.charts.waits() || self.layout.content_moving() || self.slides.moving() || self.layout.is_moving() || self.layout.awaits_rows() || self.layout.needs_entrance_frames() || self.layout.asks_for_more() || self.layout.answers.is_due || self.layout.signs.is_due() || self.interaction.as_ref().is_some_and(|i| i.controls.steps_move(self.surface.now) || i.edit_menus.moves()) || self.display.drawing().is_some_and(|s| s.next_wake().is_some()),
            pager_turns: &self.pager_turns,
            resources: self.resources,
            revision,
            session: &self.session,
            layout: &self.layout,
            display: &self.display,
            access: &self.access,
            viewport: self.surface.viewport,
            tooltip: self.tooltip(),
            edit_menus: self.interaction.as_ref().map_or_else(Default::default, |state| state.edit_menus.shown()),
        })
    }

    pub fn step(
        &mut self,
        events: &[Event<'_>],
        scrolls: &[Scroll],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<Snapshot<'_, 'doc>> {
        self.layout.draws_frame = self.framed_at != Some(surface.now);
        self.framed_at = Some(surface.now);
        self.layout.answers.is_paused = surface.layout_only;
        let result = self.step_events(events, scrolls, surface, host);
        self.layout.draws_frame = false;
        let result = result.and_then(|()| self.look_again(surface, host));
        self.layout.answers.is_paused = surface.renders_frames;
        result?;
        self.snapshot()
    }

    fn catch_up(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        self.step_events(&[], &[], surface, host)?;
        self.look_again(surface, host)
    }

    fn step_events(
        &mut self,
        events: &[Event<'_>],
        scrolls: &[Scroll],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        if self.failed {
            if !std::mem::take(&mut self.retries) {
                return Err(Error::PageFault);
            }
            self.failed = false;
            { self.host_changed = true; crate::why::host(line!()); }
        }
        match catch_unwind(AssertUnwindSafe(|| {
            self.advance(events, scrolls, surface, host)
        })) {
            Ok(result) => {
                if self.failed {
                    self.settle(&result);
                }
                result?;
            }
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
        if surface.layout_only { Ok(()) } else { self.time_row(surface, host) }
    }

    pub fn defer_environment(&mut self, environment: crate::environment::Environment<'doc>) -> Result<()> {
        self.with_session(|session| session.refresh_environment(environment))?;
        self.pending_environment = true;
        { self.host_changed = true; crate::why::host(line!()); }
        Ok(())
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
                .map(|state| state.controls.capture(&mut self.session));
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
        let on_control = matches!(
            action,
            AccessAction::Press | AccessAction::Menu(_) | AccessAction::SetSlider(_) | AccessAction::Increment | AccessAction::Decrement | AccessAction::ScrollTo(_) | AccessAction::Link(_) | AccessAction::Segment(_)
                | AccessAction::StepField(..) | AccessAction::SetField(..) | AccessAction::Token(_)
        );
        let permitted_tap = action == AccessAction::Press && self.session.trust() != Trust::App
            && access::allowed(&self.session, node)?.has(access::Allowed::PRESS);
        if revision != self.revision || on_control && !node.enabled && !permitted_tap {
            return Ok(false);
        }
        let instance = node.instance;
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let AccessAction::Reveal(part) = action {
                return self.reveal(row, part, host);
            }
            let node = &self.access[row as usize];
            let link = match action {
                AccessAction::Press => node.link.clone(),
                AccessAction::Link(index) => {
                    let links = access::text_links(&self.session, &self.layout, node)?;
                    let Some(link) = links.into_iter().nth(index as usize) else { return Ok(false) };
                    Some(link.target)
                }
                AccessAction::Segment(index) if !self.layout.has_segment(node.element, index as usize) => return Ok(false),
                _ => None,
            };
            let state = self.interaction.get_or_insert_with(Box::default);
            if state.revision != Some(self.revision) {
                state.view.sync_drawn(&self.session, &mut self.layout, self.display.drawing())?;
                state.revision = Some(self.revision);
            }
            let scene = state.view.scene().ok_or(Error::InvalidReference)?;
            let target = scene
                .targets
                .get(instance as usize)
                .ok_or(Error::InvalidReference)?;
            if on_control && target.control.disabled && !permitted_tap || target.control.busy {
                return Ok(false);
            }
            let pressed = Change::Activate { instance, local: Some(tap.local) };
            let mut change = None;
            if let AccessAction::Token(index) = action {
                let keys = if node.role == access::Role::Tokens { crate::controls::token_input::token_keys(&self.session, instance)? } else { Vec::new() };
                let Some(&token) = keys.get(index as usize) else { return Ok(false) };
                if access::answers_press(&self.session, instance)? {
                    change = Some(pressed);
                } else {
                    self.layout.measure_tokens(&self.session, host)?;
                    self.layout.choose_token(&self.session, instance, Some(token), &mut Vec::new())?;
                    if state.controls.focus != Some(instance) {
                        state.controls.set_focus(Some(instance));
                        change = Some(Change::Focus(Some(instance)));
                    }
                }
            }
            if let AccessAction::Chart(index) = action {
                if !access::can_adjust(&self.session, instance)? {
                    return Ok(false);
                }
                change = match self.layout.chart_step(&self.session, instance, index as usize)? {
                    Some(crate::controls::charts::ChartStep::Change(change)) => Some(change),
                    Some(crate::controls::charts::ChartStep::Page(_)) => None,
                    None => return Ok(false),
                };
            }
            let slider = match action {
                AccessAction::SetSlider(value) => state.actions.slider_value(&self.session, instance, target.control.kind, value)?,
                _ => None,
            };
            let menu = if let AccessAction::Menu(segment) = action {
                let mut owner = instance;
                loop {
                    let item = scene.targets.get(owner as usize).ok_or(Error::InvalidReference)?;
                    if item.control.disabled || item.control.busy { return Ok(false); }
                    if let Some(action) = item.on_menu {
                        break Some(Change::ContextMenu { instance: owner, action, local: tap.local, window: tap.window, segment });
                    }
                    let Some(parent) = self.session.instances()[owner as usize].parent else { return Ok(false); };
                    owner = parent;
                }
            } else { None };
            let captured = state.controls.capture(&mut self.session);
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
                _ if node.role == access::Role::ScrollBar => Ok(target.scroll.is_some_and(|position| {
                    let turns = access::turn(&self.session, &mut self.layout, node.element, position, action);
                    if turns && !position.horizontal {
                        state.controls.bars.scrolled = Some((self.layout.identity(node.element), self.surface.now));
                    }
                    turns
                })),
                AccessAction::StepField(..) | AccessAction::SetField(..) if node.role == access::Role::TimePicker => {
                    access::change_time(&mut self.session, instance, action)
                }
                AccessAction::Token(_) | AccessAction::Chart(_) => change.map_or(Ok(true), |change| dispatch(change).map(|_| true)),
                _ if !node.has_actions() => Ok(false),
                _ if let Some(target) = link => state.actions.follow_link(&mut self.session, instance, target).map(|()| true),
                AccessAction::Press => dispatch(pressed),
                AccessAction::Menu(_) => dispatch(menu.ok_or(Error::InvalidReference)?),
                AccessAction::SetSlider(_) => {
                    match slider {
                        Some(Input::Int(index)) => dispatch(Change::Pick { instance, index: index as usize }),
                        Some(Input::Double(value)) => dispatch(Change::Slider { instance, value }),
                        _ => Ok(false),
                    }
                }
                AccessAction::Increment => dispatch(Change::Adjust {
                    instance,
                    direction: 1,
                }),
                AccessAction::Decrement => dispatch(Change::Adjust {
                    instance,
                    direction: -1,
                }),
                AccessAction::Segment(index) => dispatch(Change::Pick {
                    instance,
                    index: index as usize,
                }),
                AccessAction::Link(_) | AccessAction::ScrollTo(_) | AccessAction::StepField(..) | AccessAction::SetField(..) | AccessAction::Reveal(_) => Ok(false),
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
        self.settle(&result);
        if matches!(result, Ok(true)) {
            self.leave_unseen_focus(host)?;
        }
        result
    }

    fn reveal(&mut self, row: u32, part: Option<u32>, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        self.sync_controls()?;
        let node = &self.access[row as usize];
        let (role, instance) = (node.role, node.instance);
        let identity = self.session.instances()[instance as usize].identity;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        if state.view.targets().get(instance as usize).is_none_or(|target| target.control.busy) {
            return Ok(false);
        }
        let index = part.map(|part| part as usize);
        let frame = match (role, index) {
            (access::Role::Tokens, None) => return Ok(false),
            (access::Role::Tokens, Some(index)) if index >= crate::controls::token_input::token_keys(&self.session, instance)?.len() => return Ok(false),
            (access::Role::CodeField, Some(index)) if index >= access::code_cells(&self.session, &self.layout, node)?.items.len() => return Ok(false),
            (access::Role::TimePicker, Some(index)) if index >= access::time_fields(&self.session, &self.layout, node)?.items.len() => return Ok(false),
            (access::Role::Tokens | access::Role::CodeField | access::Role::TimePicker, _) | (_, None) => None,
            (_, Some(index)) if self.layout.has_segment(node.element, index) => {
                let scene = self.display.drawing_mut();
                let offset = scene.map_or(0., |scene| scene.reveal_segment(&self.layout, node.element, index));
                self.layout.segment_layout(node.element).and_then(|layout| layout.slots(offset).nth(index))
            }
            (_, Some(index)) => {
                let Some(frame) = self.link_frames(row, host)?.into_iter().nth(index) else { return Ok(false) };
                frame
            }
        };
        if self.layout.has_tokens(&self.session, instance) {
            self.layout.measure_tokens(&self.session, host)?;
            self.layout.reveal_token(&self.session, instance, index);
        }
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let captured = state.controls.capture(&mut self.session);
        if self.layout.awaits_rows() {
            self.layout.open_rows(f64::INFINITY);
            self.session.project(|session| session.show(&mut self.layout, host, self.surface.viewport))?;
            state.view.sync_drawn(&self.session, &mut self.layout, self.display.drawing())?;
        }
        let instance = self.session.instances().iter().position(|node| node.identity == identity).ok_or(Error::InvalidReference)?;
        for (scroll, distance) in state.view.reveal_steps(instance as u32, frame) {
            let Some(e) = self.layout.element(scroll as usize) else { continue };
            self.layout.cancel_scroll(e);
            self.slides.stop(self.layout.identity(e));
            self.layout.follow_scroll(e, distance);
        }
        self.layout.redraw();
        self.pager_turns.clear();
        self.present_with_field(self.surface, host, false, None, Some(captured))?;
        Ok(true)
    }

    pub fn step_inputs(
        &mut self,
        events: &[Event<'_>],
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<(Snapshot<'_, 'doc>, &[Change])> {
        self.cancelled_row_move = None;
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
        if self.layout.has_keyed_flight() {
            for input in inputs {
                use crate::controls::batch::Input;
                if let Input::Wheel { point, dx, dy, .. } = input.event
                    && dy.abs() > dx.abs()
                    && let Some(instance) = self.wheel_hit(Some(point), false, false, None)?
                    && let Some(e) = self.layout.element(instance as usize)
                {
                    self.layout.catch_keyed(e);
                }
                if let Input::Press { point } | Input::ClickPress { point, .. } = input.event {
                    for hit in self.hits_at(point)? {
                        if let Some(e) = self.layout.element(hit.instance as usize) {
                            self.layout.catch_keyed(e);
                        }
                    }
                }
            }
        }
        if let Some(state) = &mut self.interaction { state.activation = None; }
        self.layout.answers.is_paused = true;
        let stepped = self
            .step_events(events, &[], surface, host)
            .and_then(|()| {
                if self.takes_rows(inputs) {
                    self.control_rows(inputs, surface, host, tap)
                } else {
                    self.control(inputs, surface, host, tap)
                }
            })
            .and_then(|()| {
                use crate::controls::batch::Input;
                let tap = self.interaction.as_mut().and_then(|s| s.controls.take_text_action());
                let hover = inputs.iter().any(|i| matches!(i.event, Input::Hover { .. } | Input::LeaveLook | Input::HoverAction { point: None, .. }));
                if tap.is_some() || hover && (host.pointer_action().is_some() || self.hovered_text_action().is_some()) {
                    Session::project_with(self, |page| &mut page.session, |page| {
                        if let Some(action) = tap {
                            page.perform_text_action(&action, "tap", host)?;
                        }
                        if hover {
                            page.update_text_action_hover(host.pointer_action().cloned(), host)?;
                        }
                        Ok(())
                    })?;
                }
                if self.tips().is_some() { self.look_again(surface, host) } else { Ok(()) }
            });
        self.layout.answers.is_paused = surface.renders_frames;
        stepped?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        if let Some((revision, _)) = &mut state.activation { *revision = self.revision; }
        state.controls.ask_for_hover();
        self.input_result()
    }

    pub fn retry_hover(
        &mut self,
        input: TimedInput<'_>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<(Snapshot<'_, 'doc>, &[Change])> {
        if !matches!(input.event, crate::controls::batch::Input::Hover { content_changed: true, .. }) {
            return Err(Error::InvalidReference);
        }
        Session::project_with(self, |page| &mut page.session, |page| {
            page.step_inputs(&[], &[input], surface, host, tap).map(|_| ())
        })?;
        self.input_result()
    }

    fn input_result(&self) -> Result<(Snapshot<'_, 'doc>, &[Change])> {
        let changes = self.interaction.as_ref().ok_or(Error::PageFault)?.controls.changes();
        Ok((self.snapshot()?, changes))
    }

    pub fn activated(&self) -> Option<InstanceId> {
        let (revision, target) = self.interaction.as_ref()?.activation?;
        (self.revision == revision).then_some(target)
    }

    pub fn text_point(&mut self, point: Point, instance: u32) -> Option<Point> {
        self.sync_controls().ok()?;
        let scene = self.interaction.as_mut()?.view.scene()?;
        crate::controls::hit::HitWalk::default().local_point(&scene.tree, scene.root, instance, point)
    }

    pub fn takes_click(&mut self, point: Point, paints_background: bool) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .is_some_and(|state| state.view.takes_click(point, paints_background)))
    }

    pub fn scroll_instance(&self, name: Option<&str>) -> Option<u32> {
        let root = self.layout.root();
        if self.failed || root == crate::layout::tree::NIL {
            return None;
        }
        let e = match name {
            None => self.layout.first_scroll(root)?,
            Some(name) => self.layout.find(&self.session, name).ok()??,
        };
        if self.layout.layout.tree.n(e).kind != crate::layout::tree::Kind::Scroll {
            return None;
        }
        self.layout.instance(e)
    }

    pub fn keep_pressed_host(&mut self, id: Option<InstanceId>) {
        let media = id.filter(|&id| self.layout.live(id).is_some_and(|e| self.layout.layout.tree.n(e).kind == crate::layout::tree::Kind::Media));
        self.layout.keep_pressed_host(media);
    }

    pub fn keep_spoken_row(&mut self, name: &str) {
        let name = if self.session.trust() == crate::model::Trust::App { name } else { "" };
        self.host_changed |= crate::why::host_if(self.layout.set_spoken_row(name), line!());
    }

    pub fn reveal_row(&mut self, name: &str, scale: f64, animated: bool, flash: bool) -> bool {
        if !scale.is_finite() || scale <= 0. || !self.reveal_ready(name) { return false; }
        if let Some(element) = self.named_instance(name).and_then(|i| self.layout.element(i as usize))
            && self.layout.is_hidden(element)
        {
            return false;
        }
        self.layout.reveal_row(name, scale, animated, flash);
        true
    }

    pub fn reveal_ready(&mut self, name: &str) -> bool {
        !self.failed && !name.is_empty() && (self.named_instance(name).is_some()
            || self.layout.matching_row(&mut self.session, name, None).ok().flatten().is_some())
    }

    pub fn named_instance(&self, name: &str) -> Option<u32> {
        let element = self.layout.find(&self.session, name).ok()??;
        self.layout.instance(element)
    }

    pub fn named_descendant(&self, name: &str, ancestor: u32) -> Option<u32> {
        let root = self.layout.element(ancestor as usize)?;
        let element = self.layout.find_in(&self.session, name, Some(root)).ok()??;
        self.layout.instance(element)
    }

    pub fn pin_scroll(&self) -> Option<&crate::display::PinScroll> {
        self.layout.pin_scroll.as_deref()
    }

    pub fn track_pins(&mut self, spans: &[(InstanceId, f64, crate::display::PinSpan)], offset: f64, scale: f64) -> Result<Option<Box<crate::display::PinScroll>>> {
        let mut plan = crate::display::PinScroll::plan(spans, offset, scale).ok_or(Error::InvalidReference)?;
        plan.shape = self.layout.shape();
        self.sync_controls()?;
        let view = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.view;
        view.position_pins(&self.session, &self.layout, plan.positions().collect())?;
        view.pin_offset = plan.offset;
        if self.layout.limits.draws_pins {
            let changed = self.layout.place_pins(&plan.local);
            let previous = self.layout.pin_scroll.as_deref();
            if changed || previous.is_none_or(|old| old.fixed != plan.fixed) {
                self.layout.redraw();
                { self.host_changed = true; crate::why::host(line!()); }
            } else if previous.is_some_and(|old| old.offset != plan.offset) && plan.local.len() > plan.fixed.len() {
                self.slide_pin_groups(plan.offset);
            }
        }
        Ok(self.layout.pin_scroll.replace(Box::new(plan)))
    }

    pub fn slide_pins(&mut self, offset: f64) -> bool {
        let shape = self.layout.shape();
        let Some(plan) = self.layout.pin_scroll.as_mut().filter(|p| p.shape == shape) else { return false };
        let previous = plan.offset;
        if !plan.slide(offset) { return false; }
        if previous != plan.offset {
            if let Some(input) = &mut self.interaction { input.view.pin_offset = plan.offset; }
            if self.layout.limits.draws_pins && plan.local.len() > plan.fixed.len() {
                let y = plan.offset;
                self.slide_pin_groups(y);
            }
        }
        true
    }

    fn slide_pin_groups(&mut self, offset: f64) {
        if !self.display.drawing_mut().is_some_and(|scene| scene.scroll_pins(offset)) { self.layout.redraw(); }
        { self.host_changed = true; crate::why::host(line!()); }
    }

    pub fn position_pins(&mut self, pins: std::collections::HashMap<crate::identity::InstanceId, f64>) -> Result<()> {
        self.layout.pin_scroll = None;
        if pins.len() > crate::values::COLLECTION_LIMIT || pins.values().any(|shift| !shift.is_finite()) { return Err(Error::InvalidReference) }
        self.sync_controls()?;
        if self.layout.limits.draws_pins && self.layout.place_pins(&pins) && self.display.drawing().is_some() {
            self.layout.redraw();
            { self.host_changed = true; crate::why::host(line!()); }
        }
        let view = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.view;
        view.pin_offset = 0.;
        view.position_pins(&self.session, &self.layout, pins.into_iter().map(|(id, y)| (id, crate::display::PinPosition::Viewport(y))).collect())
    }

    pub fn mark_text(&mut self, marked: Option<(crate::identity::InstanceId, crate::layout::page::MarkedText)>) {
        if self.layout.mark_text(marked) {
            self.layout.redraw();
            { self.host_changed = true; crate::why::host(line!()); }
        }
    }

    pub fn follow_other_page(&mut self, offset: Option<Option<f64>>) -> Result<()> {
        if offset.flatten().is_some_and(|offset| !offset.is_finite()) {
            return Err(Error::InvalidReference);
        }
        if self.layout.follow_other_page(offset) {
            self.show_rows_again();
        }
        Ok(())
    }

    pub fn moves_itself(&mut self, id: InstanceId) -> bool {
        self.layout.ensure_by_identity();
        self.layout.live(id).is_some_and(|e| self.layout.movers.displaces(e))
    }

    pub fn slide_rows(&mut self, slides: impl IntoIterator<Item = (crate::identity::InstanceId, crate::display::RowSlide)>) {
        if self.layout.slide_rows(slides) {
            self.show_rows_again();
        }
    }

    pub fn take_drafts(&mut self, drafts: Vec<Draft>) {
        if self.layout.take_drafts(&self.session, drafts) {
            self.show_rows_again();
        }
    }

    pub fn watch_leaving_row(&mut self, id: crate::identity::InstanceId) {
        if self.layout.watch_leaving_row(id) {
            self.show_rows_again();
        }
    }

    pub fn fade_leaving_row(&mut self, id: crate::identity::InstanceId, place: [f64; 2], start: f64, seconds: f64) {
        self.layout.fade_leaving_row(id, place, start, seconds);
        self.show_rows_again();
    }

    pub fn drop_leaving_rows(&mut self, ids: Vec<crate::identity::InstanceId>) {
        self.layout.drop_leaving_rows(ids);
        self.show_rows_again();
    }

    pub fn uncover_text(&mut self, id: crate::identity::InstanceId, since: Option<f64>) -> Result<bool> {
        let is_uncovered = self.layout.uncover_text(&self.session, id, since)?;
        if since.is_some() {
            self.show_rows_again();
        }
        Ok(is_uncovered)
    }

    pub fn list_children(&mut self, enabled: bool, reuse_rows: bool) {
        self.layout.lists_children = enabled;
        self.layout.reuses_rows = reuse_rows;
        self.show_rows_again();
    }

    pub fn show_rows_again(&mut self) {
        self.layout.redraw();
        { self.host_changed = true; crate::why::host(line!()); }
    }

    pub fn land_motions(&mut self, ids: impl IntoIterator<Item = crate::identity::InstanceId>) {
        if self.layout.land_motions(ids) {
            self.show_rows_again();
        }
    }

    pub fn follow_pointer(&mut self) {
        self.follows_pointer = true;
    }

    pub fn skip_next_entrances(&mut self) {
        self.layout.entrances.skips_next = true;
    }

    pub fn conceal(&mut self, ids: impl IntoIterator<Item = crate::identity::InstanceId>) -> bool {
        self.place_flights(ids, [], [0.; 2], Vec::new())
    }

    pub fn place_flights(&mut self, hidden: impl IntoIterator<Item = crate::identity::InstanceId>, lifting: impl IntoIterator<Item = crate::identity::InstanceId>, slide: [f64; 2], covers: Vec<crate::display::FlightCover>) -> bool {
        let changes = self.layout.conceal(hidden, lifting, slide, covers);
        if changes {
            self.show_rows_again();
        }
        changes
    }

    pub fn hold_for_host(&mut self, id: Option<crate::identity::InstanceId>, time: f64) -> Result<()> {
        self.layout.hold_for_host(&self.session, id, time, self.surface.reduces_motion)
    }

    pub fn pointer_pose(&self, id: InstanceId) -> Option<[f64; 6]> {
        let e = self.layout.live(id)?;
        let instance = self.layout.instance(e)?;
        if crate::controls::field_capture::protected_ancestor(&self.session, instance as usize) { return None; }
        self.layout.tilts.pose(e, self.layout.effects.get(&e)?.tilt()?)
    }

    pub fn pointer_flags(&self) -> (bool, bool) { self.layout.tilts.flags() }

    pub fn pointer_transform(&mut self, action: PointerTransform<'_>) -> (bool, bool) {
        let frame = matches!(action, PointerTransform::Frame);
        let flags = self.layout.tilts.control(action);
        if !frame { self.show_rows_again(); }
        flags
    }

    pub fn shown_opacity(&self, id: crate::identity::InstanceId, time: f64) -> Option<f64> {
        self.layout.shown_opacity(id, time)
    }

    pub fn shown_shader_frames(&self, id: crate::identity::InstanceId) -> u64 {
        self.display.drawing().map_or(0, |scene| scene.shown_shader_frames(id))
    }

    pub fn original_pin_frame(&mut self, at: u32) -> Result<Frame> {
        self.sync_controls()?;
        self.interaction.as_ref().and_then(|state| state.view.original_pin_frame(&self.session, at)).ok_or(Error::InvalidReference)
    }

    pub fn control_frame(&mut self, instance: u32) -> Result<crate::model::Frame> {
        self.sync_controls()?;
        let state = self.interaction.as_ref().ok_or(Error::PageFault)?;
        state.view.translated_frame(instance).ok_or(Error::PageFault)
    }

    pub fn unposed_frame(&mut self, instance: u32) -> Result<Frame> {
        self.sync_controls()?;
        self.interaction.as_ref().and_then(|state| state.view.unposed_frame(instance)).ok_or(Error::PageFault)
    }

    pub fn inspected_frame(&mut self, instance: u32) -> Result<Frame> {
        self.inspected_frame_in(instance, None)
    }

    pub fn inspected_frame_in(&mut self, instance: u32, container: Option<u32>) -> Result<Frame> {
        self.sync_controls()?;
        self.interaction.as_ref().and_then(|state| state.view.inspected_frame_in(instance, container)).ok_or(Error::PageFault)
    }

    pub fn context_hit(&mut self, point: Point, text_menu: bool) -> Result<Option<crate::controls::hit::Hit>> {
        Ok(match self.context_menu(point, text_menu)? {
            ContextMenu::Hit(hit) => Some(hit),
            ContextMenu::None | ContextMenu::Fallback => None,
        })
    }

    pub fn context_menu(&mut self, point: Point, text_menu: bool) -> Result<ContextMenu> {
        let (text, menu) = self.menu_hits(point, None)?;
        Ok(if text_menu && text.is_some() { ContextMenu::Fallback } else { menu.map_or(ContextMenu::None, ContextMenu::Hit) })
    }

    pub fn menu_hits(&mut self, point: Point, slide: Option<Scroll>) -> Result<(Option<crate::controls::hit::Hit>, Option<crate::controls::hit::Hit>)> {
        self.after_slide(slide, |controls, scene, _| {
            let text = Self::text_target(scene, point, |_, _| true);
            (text, controls.menu_hit(scene, point))
        })
    }

    pub fn is_on_hidden_page(&mut self, instance: u32, keep_pagers: bool) -> bool {
        let mut held = instance;
        let mut next = self.session.instances().get(instance as usize).and_then(|item| item.parent);
        while let Some(at) = next {
            let (Some(owner), Some(page)) = (self.layout.element(at as usize), self.layout.element(held as usize)) else { return false };
            let tree = &mut self.layout.layout.tree;
            if !keep_pagers && tree.is_pager(owner) && !tree.page_attached(owner, page) || tree.n(owner).kind == crate::layout::tree::Kind::Fits && tree.chosen(owner) != page {
                return true;
            }
            if !tree.n(owner).kind.transparent() {
                held = at;
            }
            next = self.session.instances().get(at as usize).and_then(|item| item.parent);
        }
        false
    }

    pub fn strip_slot(&self, id: crate::identity::InstanceId, x: f64) -> Option<usize> {
        self.display.drawing()?.strip_slot(id, x)
    }

    pub fn strip_slots(&self, id: crate::identity::InstanceId) -> Option<Vec<crate::model::Frame>> {
        self.display.drawing()?.strip_slots(id)
    }

    pub fn measure_proposal<H: TextHost>(&mut self, host: &mut H, proposal: Size, surface: &Surface, settled: Option<&mut Vec<(u32, crate::model::Frame)>>) -> Result<Size> {
        let layout = &mut self.layout.layout;
        let saved = (layout.scale, layout.interface_scale, layout.right_to_left);
        surface.apply_grid(&mut self.layout);
        let fields = std::mem::replace(&mut self.layout.fields, surface.fields);
        let result = if let Some(moves) = settled {
            let previous = self.layout.layout.left_places.replace(Vec::new());
            let size = self.measure_host(host, proposal);
            *moves = std::mem::replace(&mut self.layout.layout.left_places, previous).unwrap_or_default();
            size
        } else {
            self.measure_root(host, proposal)
        };
        let layout = &mut self.layout.layout;
        (layout.scale, layout.interface_scale, layout.right_to_left) = saved;
        self.layout.fields = fields;
        result
    }

    pub fn finish_host_resize(&mut self) -> bool {
        if !self.layout.layout.take_deferred_resize() { return false; }
        self.layout.invalidate_layout();
        true
    }

    pub fn invalidate_media_measurements(&mut self, matches: impl Fn(&Session<'_>, usize) -> bool) {
        let mut changed = false;
        for (at, item) in self.session.instances().iter().enumerate() {
            if item.kind == Kind::Media as u8 && matches(&self.session, at) && let Some(e) = self.layout.element(at) {
                self.layout.layout.tree.invalidate(e);
                changed = true;
            }
        }
        if changed {
            self.layout.invalidate_layout();
            { self.host_changed = true; crate::why::host(line!()); }
        }
    }

    pub fn invalidate_text_measurements(&mut self, instances: &[u32]) {
        for &instance in instances {
            if let Some(e) = self.layout.element(instance as usize) && self.layout.layout.tree.n(e).kind == Kind::Text {
                self.layout.layout.tree.invalidate(e);
            }
        }
        self.layout.invalidate_layout();
        { self.host_changed = true; crate::why::host(line!()); }
    }

    pub fn measure_host<H: TextHost>(&mut self, host: &mut H, proposal: Size) -> Result<Size> {
        self.prepare_host_rows()?;
        self.host_element(host, None, proposal, None, false).map(|v| v.0)
    }

    pub fn capture_host_grid(&mut self, id: InstanceId, offset: f64) {
        self.layout.ensure_by_identity();
        let Some(list) = self.layout.live(id) else { return };
        let layout = &mut self.layout.layout;
        if !layout.tree.is_lazy(list) || layout.tree.rows(list).cells.is_none() { return; }
        let Some(grid) = layout.tree.host(list) else { return };
        let Some((scroll, _, _)) = layout.content_top(grid) else { return };
        layout.tree.own_scroll(scroll).offset.y = offset;
        layout.capture_grid_anchor(list, true);
    }

    pub fn invalidate_host_layout(&mut self) {
        if let Some(root) = self.layout.element(0) {
            self.layout.layout.tree.invalidate_subtree(root);
            self.layout.invalidate_layout();
        }
    }

    pub fn host_row_facts(&mut self, id: InstanceId) -> Result<&crate::session::RowFacts> {
        self.layout.learn(&mut self.session)?;
        self.layout.row_facts(id, self.session.revision()).ok_or(Error::InvalidReference)
    }

    pub fn prepare_host_rows(&mut self) -> Result<()> {
        let first: Vec<_> = self.session.instances().iter().filter_map(|item| {
            let (count, window) = self.session.lazy_rows(item.identity)?;
            (count > 0 && window.is_empty() && self.session.retained_rows(item.identity).is_none_or(|r| r.is_empty()))
                .then_some(Event::RowsWith(item.identity, 0..1, &[]))
        }).collect();
        if !first.is_empty() { self.session.step(&first)?; }
        self.layout.learn(&mut self.session)
    }

    pub fn host_element<H: TextHost>(&mut self, host: &mut H, id: Option<InstanceId>, proposal: Size, origin: Option<crate::controls::Point>, stale: bool) -> Result<(Size, crate::model::Frame, Size, u8)> {
        self.layout.frames_only = true;
        let result = self.layout.host_element(&self.session, host, id, proposal, origin, stale);
        self.layout.frames_only = false;
        if let Some(state) = &mut self.interaction { state.revision = None; }
        result
    }

    pub fn measure_root<H: TextHost>(&mut self, host: &mut H, proposal: Size) -> Result<Size> {
        self.layout.measure_root(&self.session, host, proposal)
    }

    pub fn check_press_target(&mut self, window: bool, topmost: bool) {
        if let Some(state) = &mut self.interaction {
            state.controls.check_press_target(window, topmost);
        }
    }

    pub fn indicator_strength(&self, id: InstanceId) -> Option<f64> {
        Some(self.layout.indicator_strength(self.layout.live(id)?))
    }

    pub fn holds_scroll_thumb(&self) -> bool {
        self.interaction.as_ref().is_some_and(|i| i.controls.holds_thumb())
    }

    pub fn checks_window(&self) -> bool {
        self.interaction.as_ref().is_some_and(|i| i.controls.window_press().is_some())
    }

    pub fn window_press_local(&mut self, point: Point) -> Result<Option<Point>> {
        self.sync_controls()?;
        let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = interaction.view.scene().ok_or(Error::PageFault)?;
        let Some(pressed) = interaction.controls.window_press() else { return Ok(None) };
        Ok(interaction.controls.hit(&scene, point, |id, _| id == pressed).map(|hit| hit.point))
    }

    pub fn holding_text(&self) -> bool {
        self.interaction.as_ref().is_some_and(|state| state.controls.presses_link())
    }

    pub fn hold_deadline(&self) -> Option<f64> {
        self.interaction.as_ref()?.controls.hold_deadline()
    }

    pub fn forward_glass_presses(&mut self, presses: impl IntoIterator<Item = (InstanceId, [f64; 4])>) {
        self.layout.forward_glass_presses(presses);
    }

    pub fn glass_press(&mut self, point: Point) -> Result<crate::controls::page::GlassPress> {
        self.press_targets(point).map(|(glass, _)| glass)
    }

    pub fn press_targets(&mut self, point: Point) -> Result<(crate::controls::page::GlassPress, Option<crate::controls::hit::Hit>)> {
        self.sync_controls()?;
        let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = interaction.view.scene().ok_or(Error::PageFault)?;
        scene.press_targets(&self.session, &self.layout, point)
    }

    pub fn needs_platform_pointer(&mut self, point: Point, press: bool) -> Result<bool> {
        Ok(self.pointer_route(point, press)? == crate::controls::page::PointerRoute::Platform)
    }

    pub fn pointer_route(&mut self, point: Point, press: bool) -> Result<crate::controls::page::PointerRoute> {
        self.pointer_route_with_reorder(point, press, true)
    }

    pub fn pointer_route_with_reorder(&mut self, point: Point, press: bool, platform_reorder: bool) -> Result<crate::controls::page::PointerRoute> {
        self.pointer_route_with_text(point, press, platform_reorder, true, true, |_, _| false)
    }

    pub fn pointer_route_with_covers(
        &mut self, point: Point, press: bool, platform_reorder: bool,
        mut covered: impl FnMut(&crate::layout::page::TextSpot, &Session<'_>) -> bool,
    ) -> Result<crate::controls::page::PointerRoute> {
        self.pointer_route_with_text(point, press, platform_reorder, false, true, move |spot, session| {
            !press || !covered(spot, session)
        })
    }

    pub fn pointer_route_with_platform(
        &mut self, point: Point, press: bool, platform_controls: bool, platform_ripples: bool,
        text_hit: impl FnMut(&crate::layout::page::TextSpot, &Session<'_>) -> bool,
    ) -> Result<crate::controls::page::PointerRoute> {
        self.pointer_route_with_text(point, press, platform_controls, false, platform_ripples, text_hit)
    }

    fn pointer_route_with_text(
        &mut self, point: Point, press: bool, platform_controls: bool, platform_text: bool,
        platform_ripples: bool,
        mut text_hit: impl FnMut(&crate::layout::page::TextSpot, &Session<'_>) -> bool,
    ) -> Result<crate::controls::page::PointerRoute> {
        self.sync_controls()?;
        let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = interaction.view.scene().ok_or(Error::PageFault)?;
        let (session, layout, revision, known) = (&self.session, &self.layout, self.revision, &mut interaction.rich_text);
        Ok(scene.pointer_route(session, point, press, platform_controls, platform_ripples, platform_text, |hit, selectable| {
            let instance = hit.instance;
            let interactive = selectable || match *known {
                Some((at, text, is_rich)) if (at, text) == (revision, instance) => is_rich,
                _ => {
                    let is_rich = access::answers_pointer(session, layout, instance).unwrap_or(true);
                    *known = Some((revision, instance, is_rich));
                    is_rich
                }
            };
            layout.text_spot(session, instance, hit.point).ok().flatten().is_some_and(|spot| {
                if platform_text {
                    !access::answers_pointer(session, layout, instance).unwrap_or(true)
                } else {
                    interactive && text_hit(&spot, session)
                }
            })
        }))
    }

    pub fn finger_reach(&mut self, point: Point, in_scroll: bool) -> Result<crate::controls::gesture::Reach> {
        self.after_slide(None, |controls, scene, session| controls.finger_reach(scene, point, in_scroll, session))
    }

    pub fn control_hit(&mut self, point: Point) -> Result<Option<crate::controls::hit::Hit>> {
        self.hit_where(None, point, |_, control| control.interactive() && !control.busy)
    }

    pub fn field_at(&mut self, wanted: u8, point: Point) -> Result<Option<u64>> {
        let hit = self.hit_where(None, point, |kind, control| kind == wanted && !control.busy)?;
        Ok(hit.map(|h| self.session.instances()[h.instance as usize].identity.0))
    }

    pub fn search_state(&self, identity: InstanceId) -> Option<(std::borrow::Cow<'_, str>, bool, bool)> {
        let instance = self.layout.mounted_instance(identity)?;
        let node = self.session.instances().get(instance as usize)?;
        if node.identity != identity || node.kind != Kind::SearchField as u8
            || access::is_secret(&self.session, instance).ok()?
        {
            return None;
        }
        self.search_contents(instance, identity).ok()
    }

    fn search_contents(&self, instance: u32, identity: InstanceId) -> Result<(std::borrow::Cow<'_, str>, bool, bool)> {
        let (open, active) = self.layout.search_focus(instance, identity);
        let text = match active {
            Some(field) => field.edit.text().into(),
            None => self.layout.content(&self.session, instance)?.0.into(),
        };
        Ok((text, open, active.is_some()))
    }

    fn search_at(
        &mut self,
        identity: InstanceId,
        point: Point,
    ) -> Result<Option<(u32, crate::controls::search::Search, crate::controls::search::Layout, Point)>> {
        let Some(instance) = self.session.instances().iter().position(|item| item.identity == identity) else { return Ok(None) };
        let Some(element) = self.layout.element(instance) else { return Ok(None) };
        if self.session.instances()[instance].kind != Kind::SearchField as u8 { return Ok(None) }
        let frame = self.layout.shifted_frame(element);
        let instance = u32::try_from(instance).map_err(|_| Error::InvalidReference)?;
        let (text, focused, _) = self.search_contents(instance, identity)?;
        let has_query = !crate::controls::search::query(&text).is_empty();
        let style = self.layout.layout.tree.style(element);
        let layout = crate::controls::search::Layout {
            size: Point { x: frame.width, y: frame.height },
            clear_size: Point { x: 16., y: 16. },
            left: has_query,
            bare_insets: style.has(crate::layout::style::flag::BARE_SEARCH).then_some((style.padding.leading, style.padding.trailing)),
            ..Default::default()
        };
        let mut local = Point { x: point.x - frame.x, y: point.y - frame.y };
        if self.layout.layout.tree.n(element).has(crate::layout::tree::bit::RTL) {
            local.x = frame.width - local.x;
        }
        let search = crate::controls::search::Search {
            focused,
            text: has_query,
            loading: self.layout.search_is_loading(element),
            bare: style.has(crate::layout::style::flag::BARE_SEARCH),
            ..Default::default()
        };
        Ok(Some((instance, search, layout, local)))
    }

    fn search_control_at(&mut self, point: Point) -> Result<Option<InstanceId>> {
        self.after_slide(None, |_, scene, session| {
            let at = scene.control_under(point)? as usize;
            let node = session.instances().get(at)?;
            (node.kind == Kind::SearchField as u8 && !scene.targets[at].control.disabled).then_some(node.identity)
        })
    }

    pub fn search_clear_press(&mut self, point: Point, scale: f64) -> Result<Option<InstanceId>> {
        let Some(identity) = self.search_control_at(point)? else { return Ok(None) };
        let Some((_, search, layout, local)) = self.search_at(identity, point)? else { return Ok(None) };
        Ok(search.presses_clear(local, layout, scale).then_some(identity))
    }

    pub fn search_clear_release(&mut self, identity: InstanceId, point: Point, scale: f64) -> Result<Option<(u32, bool)>> {
        if self.search_control_at(point)? != Some(identity) { return Ok(None); }
        let Some((instance, search, layout, local)) = self.search_at(identity, point)? else { return Ok(None) };
        let release = search.release(local, true, true, layout, scale);
        Ok(matches!(release, crate::controls::search::Release::Cancel).then_some((instance, search.cancellation() == crate::controls::search::Cancellation::Clear)))
    }

    pub fn search_field_place(&mut self, identity: InstanceId) -> Result<Option<usize>> {
        self.sync_controls()?;
        let state = self.interaction.as_ref().ok_or(Error::PageFault)?;
        let mut fields = state.view.targets().iter().enumerate().filter(|(_, target)| target.control.kind == crate::controls::widgets::Kind::Field);
        Ok(fields.position(|(instance, _)| self.session.instances().get(instance).is_some_and(|node| node.identity == identity)))
    }

    pub fn text_drop_at(&mut self, point: Point) -> Result<Option<crate::controls::hit::Hit>> {
        use crate::{controls::field_label::{SECRET_FIELD, SECURE}, layout::tree::Kind, model::Value};
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let mut walk = crate::controls::hit::HitWalk::default();
        let found = walk.first(&scene.tree, scene.root, point, |hit| scene.targets[hit.instance as usize].takes_press());
        let Some(hit) = found else { return Ok(None) };
        let (node, values) = (self.session.instances()[hit.instance as usize], self.session.values());
        let target = &scene.targets[hit.instance as usize];
        let is_field = matches!(Kind::from_code(node.kind), Some(Kind::TextField | Kind::SearchField | Kind::TokenField));
        let is_open = !target.declines_focus || self.layout.active_field(hit.instance).is_some();
        if !is_field || !is_open || target.control.disabled {
            return Ok(None);
        }
        for property in node.properties.slice(self.session.properties()).unwrap_or_default() {
            let is_secret = match property.key {
                SECURE => values.truth(property.value)?,
                SECRET_FIELD => property.value != Value::Null && !values.text(property.value)?.is_empty(),
                _ => false,
            };
            if is_secret {
                return Ok(None);
            }
        }
        Ok(Some(hit))
    }

    pub fn segment_wheel_at(&mut self, point: Point, slide: Option<Scroll>) -> Result<Option<(u64, f64)>> {
        use crate::layout::tree::Kind;
        if !self.session.document().facts().has_segments {
            return Ok(None);
        }
        let Some(hit) = self.hit_where(slide, point, |kind, _| kind == Kind::Segments as u8)? else { return Ok(None) };
        let id = self.session.instances()[hit.instance as usize].identity;
        Ok(self.display.drawing().and_then(|scene| scene.strip_limit(id)).map(|limit| (id.0, limit)))
    }

    pub fn request_segment(&mut self, instance: u32, index: usize) -> Option<()> {
        let element = self.layout.element(instance as usize)?;
        let (titles, _) = self.layout.segment_titles(element)?;
        if !titles.overlapping || titles.disabled { return None }
        let key = (*titles.keys.get(index)?)?;
        self.display.drawing_mut()?.request_segment(self.layout.identity(element), key)
    }

    pub fn turn_segment_wheel(&mut self, id: u64, x: f64, y: f64, shift: bool) -> Option<bool> {
        if !x.is_finite() || !y.is_finite() { return None; }
        let changed = self.display.drawing_mut()?.turn_strip(crate::identity::InstanceId(id), x, y, shift)?;
        if changed { self.layout.redraw(); }
        Some(changed)
    }

    pub fn horizontal_swipe(&mut self, point: Point) -> Result<(u8, f64, f64)> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        if state.controls.hit(&scene, point, |_, t| {
            t.scroll.is_some_and(|s| s.horizontal && s.furthest > 0.) && !t.scroll_policy.pager
        }).is_some() {
            return Ok((1, 0., 0.));
        }
        if self.segment_wheel_at(point, None)?.is_some_and(|(_, limit)| limit > 0.) {
            return Ok((1, 0., 0.));
        }
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        if let Some(hit) = state.controls.hit(&scene, point, |_, t| t.reveal_edge.is_some()) {
            let width = scene.tree.nodes[hit.instance as usize].frame.width;
            return Ok((2, hit.point.x, width));
        }
        Ok((0, 0., 0.))
    }

    pub fn rest_pager(&mut self, instance: u32) -> Option<()> {
        let e = self.layout.element(instance as usize)?;
        let tree = &mut self.layout.layout.tree;
        if !tree.is_pager(e) || !tree.n(e).has(crate::layout::tree::bit::LAID) {
            return None;
        }
        let rest = tree.pager_rest(e);
        let state = tree.own_scroll(e);
        state.offset.x = rest;
        state.pager_offset = 0.;
        state.reveal_from = f64::NAN;
        self.slides.stop(self.layout.identity(e));
        self.layout.redraw();
        { self.host_changed = true; crate::why::host(line!()); }
        self.keep_page(instance, -1)
    }

    pub fn keep_page(&mut self, instance: u32, index: i32) -> Option<()> {
        let e = self.layout.element(instance as usize)?;
        let tree = &mut self.layout.layout.tree;
        if !tree.is_pager(e) || index < -1 || index >= 0 && index as usize >= tree.laid(e).len() {
            return None;
        }
        if std::mem::replace(&mut tree.own_scroll(e).pager_keep, index) != index {
            tree.invalidate(e);
            self.layout.invalidate_layout();
            self.layout.redraw();
            { self.host_changed = true; crate::why::host(line!()); }
        }
        Some(())
    }

    pub fn pager_blocks_swipe_back(&mut self) -> Result<bool> {
        use crate::layout::style::flag;
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let instances = self.session.instances();
        let mut hidden = vec![false; instances.len()];
        for (i, item) in instances.iter().enumerate() {
            let Some(e) = self.layout.element(i) else { continue };
            let is_hidden = item.parent.is_some_and(|p| hidden[p as usize])
                || !self.layout.layout.tree.is_live(e)
                || self.layout.layout.tree.style(e).has(flag::HIDDEN);
            hidden[i] = is_hidden;
            if !is_hidden
                && scene.targets.get(i).is_some_and(|t| t.scroll_policy.pager && !t.control.disabled)
                && self.layout.layout.tree.selected_page(e) > 0
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn swipe_target(&mut self, point: Point, row: bool, slide: Option<Scroll>) -> Result<Option<u32>> {
        let facts = self.session.document().facts();
        if row && !facts.has_reveal || !row && !facts.has_swipe {
            return Ok(None);
        }
        self.after_slide(slide, |controls, scene, _| controls.swipe_hit(scene, point, row, false).map(|hit| hit.instance))
    }

    pub fn wheel_handler(&mut self, point: Point, slide: Option<Scroll>) -> Result<Option<u32>> {
        if !self.session.document().facts().has_wheel_handler {
            return Ok(None);
        }
        self.after_slide(slide, |controls, scene, _| controls.wheel_handler(scene, point))
    }

    pub fn monitors_pinches(&mut self) -> Result<bool> {
        if !self.session.document().facts().has_pinch {
            return Ok(false);
        }
        self.after_slide(None, |controls, scene, _| controls.monitors_pinches(scene, true))
    }

    pub fn pinch_handler(&mut self, kind: Pinch, point: Point, slide: Option<Scroll>) -> Result<Option<u32>> {
        if !self.session.document().facts().has_pinch {
            return Ok(None);
        }
        self.after_slide(slide, |controls, scene, _| controls.pinch_handler(scene, kind, point))
    }

    pub fn wheel_blocked(&mut self, point: Point, paging: bool, slide: Option<Scroll>) -> Result<bool> {
        if paging || !self.session.document().facts().has_swallows_scroll {
            return Ok(false);
        }
        self.after_slide(slide, |controls, scene, _| {
            scene.targets.get(scene.root as usize).is_some_and(|t| t.swallows_in_tree) && controls.wheel_blocked(scene, point)
        })
    }

    /// True when a swipe or wheel that starts at `point` must not page a `Pager`:
    /// the topmost drawn view there is flagged `blocksPaging`, or is inside one.
    pub fn paging_blocked(&mut self, point: Point, slide: Option<Scroll>) -> Result<bool> {
        if !self.session.document().facts().has_blocks_paging {
            return Ok(false);
        }
        self.after_slide(slide, |controls, scene, _| {
            scene.targets.get(scene.root as usize).is_some_and(|t| t.blocks_paging_in_tree) && controls.paging_blocked(scene, point)
        })
    }

    pub fn wheel_hit(&mut self, point: Option<Point>, horizontal: bool, bounce: bool, slide: Option<Scroll>) -> Result<Option<u32>> {
        let Some(point) = point else {
            return Ok(crate::controls::page::ControlPage::keyboard_scroll(&mut self.layout, horizontal));
        };
        let can_bypass = self
            .interaction
            .as_ref()
            .is_none_or(|state| state.revision != Some(self.revision) && !state.view.has_host_pins());
        if can_bypass
            && let Some(found) = crate::controls::page::ControlPage::wheel_hit_direct(
                &self.session,
                &mut self.layout,
                point,
                horizontal,
                bounce,
                slide,
            )?
        {
            return Ok(found);
        }
        self.after_slide(slide, |_, scene, _| {
            let matches = |index: usize, elastic: bool| {
                let target = &scene.targets[index];
                let policy = &target.scroll_policy;
                target.scroll.is_some_and(|s| s.horizontal == horizontal && !(horizontal && policy.pager)
                    && if elastic { policy.elastic_start || policy.elastic_end } else { s.furthest > 0. })
            };
            let mut walk = crate::controls::hit::HitWalk::default();
            for elastic in [false, true] {
                if elastic && !bounce { break; }
                if let Some(hit) = walk.first(&scene.tree, scene.root, point, |hit| matches(hit.instance as usize, elastic)) {
                    return Some(hit.instance);
                }
            }
            None
        })
    }

    pub fn scroll_frame(&mut self, instance: u32, slide: Option<Scroll>) -> Result<Option<crate::model::Frame>> {
        self.layout.follow_page();
        let Some(scroll) = self.layout.element(instance as usize) else { return Ok(None) };
        let tree = &self.layout.layout.tree;
        let mut path = std::iter::successors(Some(scroll), |&e| Some(tree.n(e).parent).filter(|&e| e != crate::layout::tree::NIL));
        if self.layout.tilts.is_empty()
            && self.interaction.as_ref().is_none_or(|state| !state.view.has_host_pins())
            && !path.any(|e| crate::controls::page::moves_content(&self.layout, e))
        {
            return Ok(Some(self.layout.frame_after(scroll, slide)));
        }
        let slide = slide.filter(|&move_by| !self.layout.held_during_slide(scroll, move_by));
        self.sync_controls()?;
        Ok(self.interaction.as_ref().and_then(|state| state.view.slid_frame(instance, slide)))
    }

    pub fn text_hit(&mut self, point: Point) -> Result<Option<crate::controls::hit::Hit>> {
        self.transformed_text_hit(point, &[], |_, _, _| true)
    }

    pub fn host_shapes_pointer(&mut self, point: Point) -> Result<bool> {
        if self.hit_where(None, point, |_, control| control.kind == crate::controls::widgets::Kind::ChartPreview)?.is_some() {
            return Ok(true);
        }
        let Some(hit) = self.text_hit(point)? else { return Ok(false) };
        Ok(self.selectable_text_at(point)?.is_some() || access::answers_pointer(&self.session, &self.layout, hit.instance)?)
    }

    pub fn transformed_text_hit(
        &mut self,
        point: Point,
        transforms: &[(u32, [f64; 9])],
        accepts: impl Fn(&Session<'_>, u32, &crate::controls::batch::Target) -> bool,
    ) -> Result<Option<crate::controls::hit::Hit>> {
        self.sync_controls()?;
        let view = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.view;
        view.with_hit_poses(transforms, |scene| {
            Self::text_target(scene, point, |at, target| accepts(&self.session, at, target))
        }).ok_or(Error::PageFault)
    }

    fn text_target(
        scene: &crate::controls::batch::Scene<'_>, point: Point,
        accepts: impl Fn(u32, &crate::controls::batch::Target) -> bool,
    ) -> Option<crate::controls::hit::Hit> {
        crate::controls::hit::HitWalk::default().first(&scene.tree, scene.root, point, |hit| {
            let target = &scene.targets[hit.instance as usize];
            target.takes_text && (!target.is_text || accepts(hit.instance, target))
        }).filter(|hit| {
            let target = &scene.targets[hit.instance as usize];
            target.is_text && !target.control.busy
        })
    }

    fn after_slide<T>(
        &mut self,
        slide: Option<Scroll>,
        ask: impl FnOnce(&mut Controls, &crate::controls::batch::Scene<'_>, &Session<'_>) -> T,
    ) -> Result<T> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        let at = slide.map_or(usize::MAX, |slide| slide.instance as usize);
        let still = scene.tree.nodes.get(at).and_then(|node| node.scroll_offset);
        if let (Some(slide), Some(offset)) = (slide, still) {
            scene.tree.nodes[at].scroll_offset = Some(Point { x: offset.x, y: offset.y + slide.distance });
        }
        let answer = ask(&mut state.controls, &scene, &self.session);
        if still.is_some() {
            scene.tree.nodes[at].scroll_offset = still;
        }
        Ok(answer)
    }

    pub fn hits_at(&mut self, point: Point) -> Result<Vec<crate::controls::hit::Hit>> {
        self.transformed_hits_at(point, &[])
    }

    pub fn transformed_hits_at(&mut self, point: Point, transforms: &[(u32, [f64; 9])]) -> Result<Vec<crate::controls::hit::Hit>> {
        self.sync_controls()?;
        let view = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.view;
        view.with_hit_poses(transforms, |scene| {
            let mut hits = Vec::new();
            crate::controls::hit::HitWalk::default().first(&scene.tree, scene.root, point, |hit| {
                hits.push(hit);
                false
            });
            hits
        }).ok_or(Error::PageFault)
    }

    pub fn hit_target(
        &mut self,
        point: Point,
        mut accepts: impl FnMut(u32, &crate::controls::batch::Target) -> bool,
    ) -> Result<Option<crate::controls::hit::Hit>> {
        self.after_slide(None, |_, scene, _| {
            crate::controls::hit::HitWalk::default().first(&scene.tree, scene.root, point, |hit| {
                accepts(hit.instance, &scene.targets[hit.instance as usize])
            })
        })
    }

    fn hit_where(
        &mut self,
        slide: Option<Scroll>,
        point: Point,
        accepts: impl Fn(u8, crate::controls::widgets::Control) -> bool,
    ) -> Result<Option<crate::controls::hit::Hit>> {
        self.after_slide(slide, |_, scene, session| {
            crate::controls::hit::HitWalk::default().first(&scene.tree, scene.root, point, |hit| {
                let at = hit.instance as usize;
                accepts(session.instances()[at].kind, scene.targets[at].control)
            })
        })
    }

    pub fn shows_busy(&mut self) -> Result<bool> {
        self.speech.is_busy(&self.session)
    }

    pub fn announce(&mut self, text: &str) {
        self.speech.said.add(text);
    }

    pub fn speech(&mut self, frame: u32, time: f64, is_covered: bool) -> Result<access::Speech> {
        if !self.surface.accessibility {
            self.speech.said.clear();
            return Ok(access::Speech::default());
        }
        self.speech.told(&self.session, frame, time, is_covered)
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

    pub fn presentation_hit(&mut self, owner: u32, local: Point) -> Result<Option<bool>> {
        if self.anchor(owner, None)?.is_none() {
            return Ok(None);
        }
        let Some(state) = &mut self.interaction else { return Ok(None) };
        Ok(Some(state.view.foreground_in(owner, local, true)))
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
        if self.layout.holds_tab() {
            return Ok(Some(CursorName::ClosedHand.as_str()));
        }
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.cursor_at(point, button_pointer)))
    }

    pub fn cursor_kind_at(&mut self, point: Point, button_pointer: bool) -> Result<Option<u32>> {
        Ok(self
            .cursor_at(point, button_pointer)?
            .map(cursor_kind))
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

    pub fn mark_misspelled(
        &mut self,
        field: crate::identity::InstanceId,
        text: &str,
        marks: &[std::ops::Range<usize>],
    ) -> Result<()> {
        self.host_changed |= crate::why::host_if(self.layout.mark_misspelled(&self.session, field, text, marks)?, line!());
        Ok(())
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

    pub fn hover_moves(&mut self, point: Point, slide: Option<(u32, f64)>) -> Result<bool> {
        self.sync_controls()?;
        let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let mut scene = interaction.view.scene().ok_or(Error::PageFault)?;
        Ok(interaction.controls.hears_hover(&scene) && interaction.controls.hover_moves(&mut scene, point, slide))
    }

    pub fn set_keeps_hovered(&mut self, on: bool) {
        self.interaction.get_or_insert_with(Box::default).controls.keeps_hovered = on;
    }

    pub fn set_looks_again(&mut self, on: bool) {
        self.interaction.get_or_insert_with(Box::default).controls.looks_again = on;
    }

    pub fn set_keeps_tooltip(&mut self, on: bool) {
        let tips = &mut self.interaction.get_or_insert_with(Box::default).controls.tips;
        if tips.is_some() != on {
            *tips = on.then(Default::default);
        }
    }

    pub fn edit_offer(
        &self,
        field: crate::identity::InstanceId,
        edit: &crate::controls::field::TextEdit,
        correction: Option<Correction>,
    ) -> Result<EditOffer> {
        use crate::controls::edit_menu::{EditCommand, OfferedCommand};
        let instances = self.session.instances();
        let index = instances.iter().position(|node| node.identity == field).ok_or(Error::InvalidReference)?;
        let is_code = Kind::from_code(instances[index].kind) == Some(Kind::CodeField);
        let is_secret = access::is_secret(&self.session, index as u32)?;
        let correction = correction.filter(|_| !is_code && !is_secret);
        let commands = correction.as_ref().map_or_else(|| EditCommand::EDITING.to_vec(), Correction::commands);
        let offered = |command: EditCommand| OfferedCommand {
            title: command.title(|key| self.session.translation(key).map(str::to_owned)),
            enabled: if is_code { command == EditCommand::Paste } else { command.works_on(edit, is_secret) },
            command,
        };
        Ok(EditOffer { commands: commands.into_iter().map(offered).collect(), correction })
    }

    pub fn show_edit_menu(&mut self, click: Point, offer: EditOffer, widest_title: f64) {
        let menu = EditMenu::new(click, offer, widest_title, self.surface.viewport, self.surface.right_to_left);
        let state = self.interaction.get_or_insert_with(Box::default);
        if let Some(tips) = &mut state.controls.tips {
            tips.leave_for_menu();
        }
        state.edit_menus.show(menu, click);
    }

    pub fn edit_menus(&mut self) -> &mut EditMenus {
        &mut self.interaction.get_or_insert_with(Box::default).edit_menus
    }

    pub fn tooltip(&self) -> Option<crate::controls::tooltip::ShownTooltip<'_>> {
        let view = &self.interaction.as_ref()?.view;
        self.tips()?.current(|id| view.tooltip_for_identity(id).map(|(text, _)| text))
    }

    fn tips(&self) -> Option<&crate::controls::tooltip::TooltipState> {
        self.interaction.as_ref()?.controls.tips.as_ref()
    }

    fn follow_tooltip(&mut self, now: f64) -> Result<()> {
        if !self.tips().and_then(|tips| tips.next_due()).is_some_and(|due| now >= due) {
            return Ok(());
        }
        self.sync_controls()?;
        if let Some(state) = &mut self.interaction
            && let Some(tips) = &mut state.controls.tips
        {
            tips.advance(now);
        }
        Ok(())
    }

    fn places(&self) -> [u64; 2] {
        [self.session.revision(), self.layout.layout.tree.shape()]
    }

    fn follow_places(&mut self) -> Result<()> {
        let is_shown = self.tips().is_some_and(|tips| tips.is_shown());
        if self.tips().is_none() && !self.interaction.as_ref().is_some_and(|state| state.controls.looks_again) {
            return Ok(());
        }
        let is_moving = self.layout.is_moving() || self.slides.moving() || self.layout.needs_entrance_frames();
        let places = self.places();
        let is_new = self.interaction.as_mut().is_some_and(|state| state.resting.stir(places, is_moving));
        if !is_shown {
            return Ok(());
        }
        self.sync_controls()?;
        if is_new
            && let Some(Interaction { controls, view, .. }) = self.interaction.as_deref_mut()
            && let Some(tips) = &mut controls.tips
        {
            tips.follow(|id, point| view.is_over(id, point));
        }
        Ok(())
    }

    fn look_again(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(point) = self.interaction.as_ref().and_then(|state| state.controls.resting_pointer()) else {
            return Ok(());
        };
        let (is_moving, due) = self.motion_schedule();
        let draws_soon = is_moving || due - surface.now <= 1. / 30.;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        if !state.resting.looks_again(point, surface.now, draws_soon) {
            return Ok(());
        }
        self.failed = true;
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.sync_controls()?;
            let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
            let scene = state.view.scene().ok_or(Error::PageFault)?;
            if state.controls.look_again(&scene, point, surface.now) {
                let captured = state.controls.capture(&mut self.session);
                self.present_with_field(surface, host, false, None, Some(captured))?;
            }
            let places = self.places();
            self.interaction.as_mut().ok_or(Error::PageFault)?.resting.settle(places);
            Ok(())
        }))
        .unwrap_or(Err(Error::PageFault));
        self.settle(&result);
        result
    }

    pub fn allow_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<&str>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.allow_for_identity(id)))
    }

    pub fn sync_field_allow(
        &mut self,
        id: crate::identity::InstanceId,
        edit: &mut crate::controls::field::TextEdit,
    ) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.sync_field_allow(id, edit)))
    }

    pub fn allows_field_text(
        &mut self,
        id: crate::identity::InstanceId,
        text: &str,
    ) -> Result<bool> {
        let pattern = self.allow_for_identity(id)?.unwrap_or("");
        Ok(crate::controls::filter::allows(pattern, text))
    }

    pub fn content_type_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<crate::controls::batch::TextContentType>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.content_type_for_identity(id)))
    }

    pub fn has_morph_radius(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_morph_radius()))
    }

    pub fn has_embed_state(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_embed_state()))
    }

    pub fn embed_state(
        &mut self,
        instance: u32,
    ) -> Result<Option<&crate::controls::child_document::ChildValue>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.embed_state(instance)))
    }

    pub fn embed_state_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<&crate::controls::child_document::ChildValue>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.embed_state_for_identity(id)))
    }

    pub fn morph_radius_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<crate::controls::batch::MorphRadius>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.morph_radius_for_identity(id)))
    }

    pub fn morph_corner_radius_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
        layer_radius: f64,
    ) -> Result<Option<f64>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.morph_corner_radius_for_identity(id, layer_radius)))
    }

    pub fn has_declines_focus(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_declines_focus()))
    }

    pub fn declines_focus_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.declines_focus_for_identity(id)))
    }

    pub fn declines_focus_at(&mut self, point: Point) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .is_some_and(|state| state.view.declines_focus_at(point)))
    }

    pub fn tooltip_regions(
        &mut self,
        clip: crate::model::Frame,
    ) -> Result<Vec<crate::controls::tooltip::TooltipRegion>> {
        self.slid_tooltip_regions(clip, None)
    }

    pub fn slid_tooltip_regions(
        &mut self,
        clip: crate::model::Frame,
        slide: Option<(u32, f64)>,
    ) -> Result<Vec<crate::controls::tooltip::TooltipRegion>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .map(|state| state.view.slid_tooltip_regions(clip, slide))
            .unwrap_or_default())
    }

    pub fn has_text_action(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_text_actions()))
    }

    pub fn has_selectable_text(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_selectable_text()))
    }

    pub fn selectable_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<crate::controls::batch::TextSelectionMode>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.selectable_for_identity(id)))
    }

    pub fn selectable_text_at(
        &mut self,
        point: Point,
    ) -> Result<Option<crate::controls::batch::SelectableTextTarget>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.selectable_text_at(point)))
    }

    pub fn move_disabled_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.move_disabled_for_identity(id)))
    }

    pub fn is_movable_row_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.is_movable_row_for_identity(id)))
    }

    pub fn movable_range_for_loop(
        &mut self,
        loop_id: crate::identity::InstanceId,
        index: usize,
        reach: usize,
    ) -> Result<Option<std::ops::RangeInclusive<usize>>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.movable_range_for_loop(loop_id, index, reach)))
    }

    pub fn has_look_handlers(&mut self) -> Result<bool> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .is_some_and(|state| state.view.has_look_handlers()))
    }

    pub fn look_handler_for_identity(
        &mut self,
        id: crate::identity::InstanceId,
    ) -> Result<Option<crate::model::ActionId>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.look_handler_for_identity(id)))
    }

    pub fn look_target_at(
        &mut self,
        point: Point,
    ) -> Result<Option<crate::controls::batch::LookTarget>> {
        self.sync_controls()?;
        Ok(self
            .interaction
            .as_mut()
            .and_then(|state| state.view.look_target_at(point)))
    }

    pub fn perform_look(
        &mut self,
        id: crate::identity::InstanceId,
        look: crate::controls::pointer_lock::Look,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if self.failed {
            return Err(Error::PageFault);
        }
        let result = catch_unwind(AssertUnwindSafe(|| -> Result<bool> {
            self.sync_controls()?;
            let Some((instance, disabled, busy, _action)) = self
                .interaction
                .as_ref()
                .and_then(|state| state.view.look_target_state(id))
            else {
                return Ok(false);
            };
            if look.locked && (disabled || busy) {
                return Ok(false);
            }
            let captured = self
                .interaction
                .as_ref()
                .map(|state| state.controls.capture(&mut self.session));
            let before = self.session.revision();
            let args = [
                Input::Double(look.dx),
                Input::Double(look.dy),
                Input::Bool(look.locked),
            ];
            self.session.step(&[Event::ActivateWith {
                instance,
                property: crate::controls::pointer_lock::ON_LOOK,
                arguments: &args,
            }])?;
            if self.session.revision() != before {
                self.pager_turns.clear();
                self.present_with_field(self.surface, host, false, None, captured)?;
            }
            Ok(true)
        }))
        .unwrap_or(Err(Error::PageFault));
        self.settle(&result);
        if matches!(result, Ok(true)) {
            self.leave_unseen_focus(host)?;
        }
        result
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
                .map(|state| state.controls.capture(&mut self.session));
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
        self.settle(&result);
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

    pub fn menu_frame(&mut self, row: usize) -> Option<Frame> {
        use crate::layout::tree::{Kind, NIL};
        let at = self.named_instance(&format!("menu.{row}"))?;
        let mut frame = self.control_frame(at).ok()?;
        let tree = &self.layout.layout.tree;
        let mut e = self.layout.element(at as usize)?;
        while tree.n(e).parent != NIL {
            e = tree.n(e).parent;
            if tree.n(e).kind == Kind::Scroll {
                if let Some(goal) = self.layout.scroll_goal(e) {
                    frame.y += self.layout.layout.offset(e).y - goal;
                }
                break;
            }
        }
        Some(frame)
    }

    pub fn menu_rows(&mut self, entries: &[crate::controls::submenu::Entry], at: Point, highlight: bool) -> Result<crate::controls::submenu::Rows> {
        let mut frames = vec![None; entries.len()];
        self.sync_controls()?;
        let state = self.interaction.as_ref().ok_or(Error::PageFault)?;
        let size = self.surface.viewport;
        let viewport = Frame { width: size.width, height: size.height, ..Default::default() };
        for index in 0..self.session.instances().len() {
            let Some(e) = self.layout.element(index) else { continue };
            let name = self.layout.id(&self.session, e);
            let Some(suffix) = name.strip_prefix("menu.") else { continue };
            if suffix.starts_with('0') && suffix.len() > 1 || !suffix.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                continue;
            }
            let Some(row) = suffix.parse::<usize>().ok().filter(|&i| i < entries.len()) else { continue };
            if frames[row].is_none() && entries[row].selectable {
                frames[row] = state.view.popover_anchor(index as u32, None, viewport);
            }
        }
        Ok(crate::controls::submenu::rows(entries, at, highlight, |i| frames[i]))
    }

    pub fn popover_anchor(&mut self, id: &str) -> Result<Option<crate::model::Frame>> {
        self.slid_popover_anchor(id, None)
    }

    pub fn hit_row(&mut self, point: Point, slide: Option<Scroll>, root: Option<u32>) -> Result<Option<u32>> {
        self.after_slide(slide, |_, scene, session| {
            let mut row = None;
            crate::controls::hit::HitWalk::default().first(&scene.tree, scene.root, point, |hit| {
                let mut current = Some(hit.instance);
                let mut candidate = None;
                while let Some(at) = current {
                    let item = &session.instances()[at as usize];
                    if candidate.is_none() && item.row_key.is_some() && item.row_index.is_some()
                        && item.parent.is_some_and(|p| session.lazy_rows(session.instances()[p as usize].identity).is_some())
                    {
                        candidate = Some(at);
                    }
                    if root == Some(at) || root.is_none() && candidate.is_some() {
                        row = candidate;
                        return row.is_some();
                    }
                    current = item.parent;
                }
                false
            });
            row
        })
    }

    pub fn visible_frame(&mut self, at: u32, slide: Option<Scroll>, top: f64) -> Result<Option<Frame>> {
        self.sync_controls()?;
        let size = self.surface.viewport;
        let viewport = Frame { width: size.width, height: size.height, ..Default::default() };
        let view = &self.interaction.as_ref().ok_or(Error::PageFault)?.view;
        let mut visible = view.visible_popover_anchor(at, viewport, slide);
        let mut current = self.session.instances().get(at as usize).and_then(|item| item.parent);
        while let (Some(parent), Some(frame)) = (current, visible) {
            let tree = &self.layout.layout.tree;
            if let Some(e) = self.layout.element(parent as usize)
                && let Some(scroll) = tree.scroll(e)
                && tree.n(e).kind == crate::layout::tree::Kind::Scroll
            {
                let (top, bottom) = (top.max(scroll.inset_top), scroll.inset_bottom.max(0.));
                if top != 0. || bottom != 0. {
                    visible = view.inset_scroll_frame(parent, slide, top, bottom)
                        .and_then(|bounds| crate::controls::popover::clipped_anchor(frame, bounds));
                }
            }
            current = self.session.instances()[parent as usize].parent;
        }
        Ok(visible)
    }

    pub fn slid_popover_anchor(&mut self, id: &str, slide: Option<Scroll>) -> Result<Option<Frame>> {
        let [Some(at), None] = self.layout.unique_instance(&self.session, id, None)? else { return Ok(None) };
        self.visible_frame(at, slide, 0.)
    }

    pub fn hosted_popover_anchor(&mut self, host: u32, inside: crate::model::Frame) -> Result<Option<crate::model::Frame>> {
        self.anchor(host, Some(inside))
    }

    pub fn anchor(&mut self, instance: u32, inside: Option<crate::model::Frame>) -> Result<Option<crate::model::Frame>> {
        self.sync_controls()?;
        let size = self.surface.viewport;
        let viewport = crate::model::Frame { width: size.width, height: size.height, ..Default::default() };
        Ok(self
            .interaction
            .as_ref()
            .and_then(|state| state.view.popover_anchor(instance, inside, viewport)))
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
        self.catch_up(surface, host)?;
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
        self.catch_up(surface, host)?;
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
        self.catch_up(surface, host)?;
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
                .capture(&mut self.session);
            let ran = Session::project_with(
                self,
                |page| &mut page.session,
                |page| {
                    let session = &mut page.session;
                    contents.report(&calls, session.trust(), |events| session.step(events))?;
                    page.pager_turns.clear();
                    page.present_with_field(surface, host, false, None, Some(captured))
                },
            );
            self.failed |= matches!(ran, Err(Error::PageFault));
            ran?;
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

    pub fn time_frames(&self, row: u32, host: &mut impl TextHost) -> Result<Vec<Frame>> {
        let Some(node) = self.access.get(row as usize) else { return Ok(Vec::new()) };
        access::time_frames(&self.session, &self.layout, node, host)
    }

    pub fn raise_in_scrolls(&mut self, parts: Vec<(InstanceId, usize)>) {
        self.host_changed |= crate::why::host_if(self.layout.raised_in_scrolls != parts, line!());
        self.layout.raised_in_scrolls = parts;
    }

    pub fn take_host_layers(&mut self, layers: impl IntoIterator<Item = (crate::identity::InstanceId, Vec<crate::display::HostLayer>)>) {
        if self.layout.take_host_layers(layers.into_iter().collect()) {
            self.layout.redraw();
            self.host_changed = true;
        }
    }

    pub fn mark_found(&mut self, marks: &[FoundMark]) {
        self.host_changed |= crate::why::host_if(self.layout.mark_found(marks), line!());
    }

    pub fn shown_text(&self, instance: u32, host: &mut impl TextHost) -> Result<Option<ShownText>> {
        let spot = self.layout.text_spot(&self.session, instance, Point::default())?;
        Ok(spot.and_then(|spot| host.shown_text(spot, &self.session)))
    }

    pub fn token_frames(&mut self, row: u32, host: &mut impl TextHost) -> Result<Option<access::TokenFrames>> {
        let Some(node) = self.access.get(row as usize).filter(|node| node.role == access::Role::Tokens) else { return Ok(None) };
        self.layout.measure_tokens(&self.session, host)?;
        Ok(self.layout.token_frames(&self.session, node.instance))
    }

    pub fn motion_end(&self) -> Option<f64> {
        self.display.drawing()?.cleanup
    }

    pub fn sample_motion(&mut self, now: f64) {
        self.layout.movers.read_time = now;
        if self.layout.entrances.hosted {
            self.layout.entrances.time = now;
            self.layout.matching.time = now;
        }
    }

    fn sync_controls(&mut self) -> Result<()> {
        let interaction = self.interaction.get_or_insert_with(Box::default);
        if interaction.revision != Some(self.revision) || !self.layout.tilts.is_empty() {
            interaction.view.sync_drawn(&self.session, &mut self.layout, self.display.drawing())?;
            interaction.revision = Some(self.revision);
        }
        interaction.view.project_motion(&self.layout);
        Ok(())
    }

    pub fn tab_stop(&mut self, current: Option<u32>, forward: bool) -> Result<Option<u32>> {
        self.sync_controls()?;
        let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = interaction.view.scene().ok_or(Error::PageFault)?;
        Ok(crate::controls::keyboard::FocusOrder::step(
            scene.focus_order, scene.focus_left_out, current, forward,
        ))
    }

    pub fn tab_reveal(&mut self, at: u32) -> Result<Vec<(u32, f64)>> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let mut scene = state.view.scene().ok_or(Error::PageFault)?;
        let mut steps = Vec::new();
        scene.reveal_focus(at, |_, scroll, delta| steps.push((scroll, delta)));
        Ok(steps)
    }

    pub fn first_editor(&mut self, after: Option<u32>) -> Result<Option<u32>> {
        self.sync_controls()?;
        let view = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.view;
        let scene = view.scene().ok_or(Error::PageFault)?;
        let items = self.session.instances();
        let is_input = |at: u32| items.get(at as usize)
            .and_then(|item| crate::layout::tree::Kind::from_code(item.kind))
            .is_some_and(crate::layout::tree::Kind::is_input);
        let order = scene.focus_order;
        let start = after.filter(|&at| !is_input(at)).and_then(|at| {
            order.iter().position(|&id| id == at).map(|index| index + 1)
                .or_else(|| scene.focus_left_out.iter().find(|&&(id, _)| id == at).map(|&(_, index)| index as usize))
        }).unwrap_or(0);
        Ok(order.iter().skip(start).chain(order.iter().take(start)).copied().find(|&at| {
            is_input(at) && self.layout.element(at as usize).is_some_and(|e| !self.layout.is_out_of_sight(e))
        }))
    }

    pub fn focus_takes_key(&mut self, at: u32, key: &str) -> Option<bool> {
        use crate::controls::{keyboard::{focused_key, KeyResult}, widgets::Kind};
        if !self.tab_visible(at) { return None; }
        let control = self.interaction.as_ref()?.view.targets().get(at as usize)?.control;
        Some(control.kind != Kind::Field && focused_key(key, control) != KeyResult::Pass)
    }

    pub fn tab_visible(&mut self, at: u32) -> bool {
        self.sync_controls().is_ok()
            && self.interaction.as_ref().and_then(|state| state.view.targets().get(at as usize)).is_some_and(|target| !target.control.disabled)
            && self.layout.element(at as usize).is_some_and(|e| !self.layout.is_out_of_sight(e))
    }

    pub fn tab_ring(&mut self, at: u32, slide: Option<(u32, f64)>) -> Option<crate::controls::focus::Ring> {
        self.sync_controls().ok()?;
        let mut scene = self.interaction.as_mut()?.view.scene()?;
        let corner = scene.targets.get(at as usize)?.corner_radius;
        let place = scene.slide(slide);
        let ring = scene.ring(at, corner, |index| scene.placed_focus_frame(index, true));
        scene.put_back(place);
        ring
    }

    pub fn reveal_focus_next(&mut self) {
        self.reveals_focus = true;
    }

    pub fn ring(&mut self, id: Option<InstanceId>) -> Result<bool> {
        self.sync_controls()?;
        if id.is_none() && self.layout.takes_typing() {
            return Ok(false);
        }
        let place = |id| self.session.instances().iter().position(|item| item.identity == id).ok_or(Error::InvalidReference);
        let next = id.map(place).transpose()?.map(|at| at as u32);
        let controls = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.controls;
        if controls.focus == next {
            return Ok(false);
        }
        (controls.focus, controls.pending_field) = (next, None);
        self.show_rows_again();
        Ok(true)
    }

    pub fn turn_switch(&mut self, id: InstanceId, side: bool) -> Result<()> {
        let controls = &mut self.interaction.as_mut().ok_or(Error::PageFault)?.controls;
        controls.switch_choices.retain(|old| old.id != id);
        controls.switch_choices.extend(crate::controls::widgets::ToggleChoice::new(id, side, false, false, false));
        self.show_rows_again();
        Ok(())
    }

    pub fn switch_side(&self, id: InstanceId) -> Option<bool> {
        self.interaction.as_ref()?.controls.kept_side(id)
    }

    pub fn focused_identity(&mut self) -> Option<crate::identity::InstanceId> {
        self.sync_controls().ok()?;
        let focus = self.interaction.as_ref()?.controls.focus?;
        self.session.instances().get(focus as usize).map(|node| node.identity)
    }

    pub fn typing(&mut self) -> Option<&mut crate::controls::typing::Typing> {
        self.interaction.as_mut()?.typing.as_mut()
    }

    pub fn press_field(&mut self, room: Option<FieldRoom>, before: Option<InstanceId>, is_held: bool, now: f64) {
        let focused = self.focused_identity();
        if let Some(typing) = self.typing().filter(|typing| Some(typing.identity) == focused) {
            typing.drag.press(room.filter(|_| before == focused).map(|room| room.view), is_held, now);
        }
    }

    pub fn drag_field(
        &mut self,
        point: Point,
        now: f64,
        room: fn(&PageLayout) -> Option<FieldRoom>,
        spot: fn(&PageLayout, Point, bool) -> Option<crate::controls::editing::Caret>,
    ) -> Option<crate::controls::editing::Caret> {
        let identity = self.layout.focused_field()?.1.identity;
        let typing = self.interaction.as_mut()?.typing.as_mut().filter(|typing| typing.identity == identity && typing.drag.is_held())?;
        let point = typing.drag.pull(room(&self.layout), typing.editor.edit.multiline, point, now);
        spot(&self.layout, point, typing.drag.unit.is_some())
    }

    pub fn offered_drag(&mut self) -> Option<&crate::controls::text_drag::TextDrag> {
        use crate::layout::tree::Kind;
        let state = self.interaction.as_mut()?;
        let field = state.typing.as_mut()?;
        let drag = field.active_drag()?;
        let current = state.controls.focus.is_some_and(|source| {
            let Some(node) = self.session.instances().get(source as usize) else { return false };
            let Some(shown) = self.layout.active_field(source) else { return false };
            let Some(target) = state.view.targets().get(source as usize) else { return false };
            matches!(Kind::from_code(node.kind), Some(Kind::TextField | Kind::SearchField | Kind::TokenField))
                && !target.control.disabled && !target.control.busy && !field.secure()
                && node.identity == field.identity && shown.identity == field.identity
                && drag.is_current(Some((field.identity, &field.editor.edit))) && shown.edit.stands_as(&field.editor.edit)
                && matches!(access::is_secret(&self.session, source), Ok(false))
        });
        if !current {
            field.cancel_text_drag();
            return None;
        }
        field.active_drag()
    }

    pub fn drop_field(
        &mut self,
        point: Point,
        flags: u32,
        rules: &impl crate::controls::characters::Characters,
        system: crate::controls::input_keys::System,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        spot: impl FnOnce(&PageLayout, Option<(InstanceId, &str)>) -> Option<usize>,
    ) -> Result<Option<usize>> {
        use crate::{controls::typing::Typing, layout::tree::Kind};
        if self.typing().is_some_and(|field| field.active_drag().is_some()) && self.offered_drag().is_none() {
            return Ok(None);
        }
        let Some(hit) = self.text_drop_at(point)? else { return Ok(None) };
        let Some((source, _)) = self.layout.focused_field() else { return Ok(None) };
        if source == hit.instance { return Ok(spot(&self.layout, None)) }
        let nodes = self.session.instances();
        let node = &nodes[hit.instance as usize];
        if node.kind != Kind::TextField as u8 || nodes[source as usize].kind != Kind::TextField as u8 {
            return Ok(None);
        }
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let Some(field) = state.typing.as_mut().filter(|field| field.identity == nodes[source as usize].identity) else { return Ok(None) };
        let Some(mut drag) = field.take_drag().filter(|drag| drag.is_active()) else { return Ok(None) };
        let text = self.layout.content(&self.session, hit.instance)?.0;
        let offset = if text.is_empty() {
            0
        } else {
            let Some(offset) = spot(&self.layout, Some((node.identity, &text))) else { return Ok(None) };
            offset
        };
        let props = node.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)?;
        let (multiline, secure, limit) = typing_lines(&self.session, props);
        let mut target = Typing::field(node.identity, &text, multiline, limit, system, secure);
        state.view.sync_field_allow(node.identity, &mut target.editor.edit);
        if target.land(&mut drag, rules, point, offset, flags).map_err(|_| Error::InvalidReference)? {
            self.move_focus(Some(hit.instance), surface, host)?;
            self.sync_controls()?;
            self.interaction.as_mut().ok_or(Error::PageFault)?.typing = Some(target);
        }
        Ok(None)
    }

    pub fn follow_field_text(&mut self, rules: &impl crate::controls::characters::Characters) -> Result<()> {
        if let Some(typing) = self.interaction.as_mut().and_then(|state| state.typing.as_mut()) {
            self.layout.follow_field_text(typing, rules)?;
        }
        Ok(())
    }

    pub fn field_edit(&self) -> Option<&crate::controls::field::TextEdit> {
        let state = self.interaction.as_ref()?;
        let focused = state.controls.focused(self.session.instances())?;
        let typing = state.typing.as_ref().filter(|typing| typing.identity == focused)?;
        if typing.secure() {
            return Some(&self.layout.active_field(state.controls.focus?)?.edit);
        }
        Some(&typing.editor.edit)
    }

    pub fn types_secret(&self) -> bool {
        self.focus().is_none_or(|field| access::is_secret(&self.session, field).unwrap_or(true))
    }

    pub fn focus_spoken(&mut self, id: InstanceId, part: u32, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        self.sync_controls()?;
        let Some(at) = self.layout.mounted_instance(id) else { return Ok(false) };
        if self.focus() != Some(at) {
            self.move_focus(Some(at), surface, host)?;
            self.sync_controls()?;
            if self.focused_identity() != Some(id) { return Ok(false) }
            if let Some(state) = &mut self.interaction { state.typing = None; }
        }
        let Some(at) = self.layout.mounted_instance(id) else { return Ok(false) };
        if self.is_code(at) {
            let Some(cell) = part.checked_sub(1) else { return Ok(false) };
            self.pick_cell(at, cell as usize, surface, host)?;
        } else if self.is_time(at) {
            let Some(field) = part.checked_sub(1) else { return Ok(false) };
            self.aim_time(field as usize, surface, host)?;
        }
        Ok(self.focused_identity() == Some(id))
    }

    fn field_to_focus(&mut self, place: Option<usize>, press: Option<crate::controls::typing::Press>) -> Result<(Option<u32>, bool)> {
        self.sync_controls()?;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let (None, Some(press)) = (place, press) else {
            let targets = state.view.targets().iter().enumerate();
            let mut fields = targets.filter(|(_, target)| target.control.kind == crate::controls::widgets::Kind::Field);
            return Ok((place.and_then(|place| fields.nth(place)).map(|(id, _)| id as u32), true));
        };
        let (point, focus) = (press.point, state.controls.focus);
        let mut control = state.view.scene().ok_or(Error::PageFault)?.control_under(point);
        let mut is_beside = false;
        if let Some(id) = control.filter(|&id| self.is_code(id)) {
            control = self.code_cell(id, point)?.map(|_| id);
            is_beside = control.is_none() && !self.acts_around(id);
        }
        let instances = self.session.instances();
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().ok_or(Error::PageFault)?;
        if let Some(field) = control.filter(|&id| scene.opens_field(instances, id)) {
            return Ok((Some(field), true));
        }
        let is_time = control.is_some_and(|id| instances[id as usize].kind == crate::layout::tree::Kind::TimePicker as u8);
        if is_time || state.view.declines_focus_at(point) {
            return Ok((focus, false));
        }
        let is_free = is_beside || control.is_none()
            && self.pointer_route_with_platform(point, true, false, false, |_, _| false)? == crate::controls::page::PointerRoute::Page;
        let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let scene = state.view.scene().filter(|_| is_free);
        Ok((scene.and_then(|scene| scene.field_near(self.session.instances(), point)), false))
    }

    pub fn set_typing_system(&mut self, system: crate::controls::input_keys::System) {
        self.interaction.get_or_insert_default().typing_system = Some(system);
    }

    pub fn type_into<'t>(
        &mut self,
        input: crate::controls::typing::Typed<'t>,
        rules: &impl crate::controls::characters::Characters,
        rows: &crate::controls::typing::Rows,
        system: crate::controls::input_keys::System,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<crate::controls::typing::Outcome<'t>> {
        self.edit_input(input, rules, rows, system, surface, host, false)
    }

    pub fn edit_input<'t>(
        &mut self,
        input: crate::controls::typing::Typed<'t>,
        rules: &impl crate::controls::characters::Characters,
        rows: &crate::controls::typing::Rows,
        system: crate::controls::input_keys::System,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        commit: bool,
    ) -> Result<crate::controls::typing::Outcome<'t>> {
        self.session.step(&[])?;
        self.continue_edit(input, rules, rows, system, surface, host, commit)
    }

    pub fn continue_edit<'t>(
        &mut self,
        input: crate::controls::typing::Typed<'t>,
        rules: &impl crate::controls::characters::Characters,
        rows: &crate::controls::typing::Rows,
        system: crate::controls::input_keys::System,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        commit: bool,
    ) -> Result<crate::controls::typing::Outcome<'t>> {
        let reports = self.reports_edits;
        self.reports_edits &= !commit;
        let result = Session::project_with(self, |page| &mut page.session, |page| {
            let mut outcome = page.type_in(input, rules, rows, system, surface, host)?;
            outcome.reports.splice(..0, page.turn_entry());
            Ok(outcome)
        });
        self.reports_edits = reports;
        result
    }

    fn type_in<'t>(
        &mut self,
        input: crate::controls::typing::Typed<'t>,
        rules: &impl crate::controls::characters::Characters,
        rows: &crate::controls::typing::Rows,
        system: crate::controls::input_keys::System,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<crate::controls::typing::Outcome<'t>> {
        use crate::controls::{field_display::FieldUpdate, input_keys::{editor_command, navigation}, secret, token_input, typing::{Keeper, Outcome, Report, Typed, Typing}};
        self.catch_up(surface, host)?;
        self.sync_controls()?;
        self.interaction
            .as_mut()
            .ok_or(Error::PageFault)?
            .typing_system = Some(system);
        if let Typed::Find(target, found) = input {
            return self.find_input(target, found, rules, rows, system, surface, host);
        }
        let (mut committed, mut takes_press, mut part, mut cell) = (None, None, None, None);
        let was = self.focus();
        if let Typed::Focus(place, press) = input {
            let (next, is_under) = self.field_to_focus(place, press)?;
            takes_press = press.map(|_| is_under);
            if let Some(instance) = next.filter(|&instance| is_under && self.is_time(instance)) {
                part = press.map_or(Ok(Some(0)), |press| self.time_part(instance, press.point, host))?;
                if part.is_none() {
                    let is_idle = self.interaction.as_ref().is_none_or(|state| state.controls.focus.is_none());
                    return Ok(Outcome { left: is_idle, ..Outcome::default() });
                }
            }
            if let Some((instance, press)) = next.filter(|&instance| is_under && self.is_code(instance)).zip(press) {
                cell = self.code_cell(instance, press.point)?;
            }
            if next != self.interaction.as_ref().and_then(|state| state.controls.focus) {
                if self.field_edit().is_some_and(|edit| edit.marked().is_some()) {
                    committed = self.type_in(Typed::Unmark, rules, rows, system, surface, host)?.stored;
                }
                let next = self.field_to_focus(place, press)?.0;
                self.move_focus(next, surface, host)?;
                self.sync_controls()?;
                if let Some(state) = &mut self.interaction {
                    state.typing = None;
                }
            }
        }
        if let Some(part) = part {
            return Ok(Outcome { stored: committed, ..self.aim_time(part, surface, host)? });
        }
        if let Some(instance) = self.interaction.as_ref().and_then(|state| state.controls.focus).filter(|&instance| self.is_time(instance)) {
            return self.type_time(instance, input, rules, surface, host);
        }
        if let Some(instance) = self.focus().filter(|&instance| self.is_code(instance)) {
            let outcome = match cell {
                Some(cell) => self.pick_cell(instance, cell, surface, host)?,
                None => self.type_code(instance, input, surface, host)?,
            };
            return Ok(Outcome { stored: committed, ..outcome });
        }
        if let Some(instance) = self.focus().filter(|&instance| self.is_entry(instance)) {
            let outcome = match input {
                Typed::Focus(_, Some(press)) if takes_press == Some(true) => self.point_entry(instance, "click", press, was == Some(instance))?,
                _ => self.type_entry(instance, input, rules, surface, host)?,
            };
            return Ok(Outcome { stored: committed, ..outcome });
        }
        if let Some(instance) = self.focus() && self.step_token(instance, input, surface, host)? {
            return Ok(Outcome { handled: true, stored: committed, ..Outcome::default() });
        }
        let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
        let focused = interaction.controls.focus.and_then(|id| {
            let target = interaction.view.targets().get(id as usize)?;
            (target.control.kind == crate::controls::widgets::Kind::Field && !target.control.disabled).then_some(id)
        });
        let Some(instance) = focused else {
            return Ok(Outcome { stored: committed, left: takes_press.is_some(), ..Outcome::default() });
        };
        let node = &self.session.instances()[instance as usize];
        let identity = node.identity;
        let props = node.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)?;
        let search = node.kind == crate::layout::tree::Kind::SearchField as u8;
        let (multiline, secure, limit) = typing_lines(&self.session, props);
        let has_secret_name = access::has_secret_name(&self.session, instance)?;
        let binding = props.iter().find(|p| p.key == 37).and_then(|p| p.binding);
        let changes = props.iter().any(|p| p.key == 36 && p.action.is_some());
        let text = self.layout.content(&self.session, instance)?.0;
        let typing = match &mut interaction.typing {
            Some(typing) if typing.identity == identity && typing.secure() == secure => typing,
            slot => slot.insert(Typing::field(identity, &text, multiline, limit, system, secure)),
        };
        typing.is_search = search;
        typing.follow(rules, &text).map_err(|_| Error::InvalidReference)?;
        typing.secret = secure || has_secret_name;
        typing.editor.edit.multiline = multiline;
        typing.editor.edit.limit = limit;
        interaction.view.sync_field_allow(identity, &mut typing.editor.edit);
        let has_tokens = self.layout.has_tokens(&self.session, instance);
        if has_tokens
            && let Some(active) = self.layout.active_field(instance)
            && let (shown, edit) = (&active.edit, &mut typing.editor.edit)
            && shown.text() == edit.text() && shown.marked().is_none() && edit.marked().is_none()
            && (shown.anchor(), shown.caret()) != (edit.anchor(), edit.caret())
        {
            edit.select(shown.anchor(), shown.caret());
        }
        if matches!(input, Typed::Key { code, .. } if navigation(code) == Some("delete"))
            && node.kind == crate::layout::tree::Kind::TextField as u8
            && typing.editor.edit.text().is_empty() && typing.editor.edit.marked().is_none()
            && token_input::takes_removal(&self.session, instance)
        {
            let reports = vec![(instance as usize, Report::Remove)];
            self.run_field(instance, &[(token_input::ON_REMOVE, crate::session::Input::Null)], None, surface, host)?;
            return Ok(Outcome { handled: true, reports, ..Outcome::default() });
        }
        let mut outcome = typing
            .apply(rules, rows, system, input)
            .map_err(|_| Error::InvalidReference)?;
        typing.keep_side();
        outcome.stored = committed;
        if has_tokens && let Typed::Key { code, letter, flags } = input {
            outcome.returned &= !props.iter().any(|p| p.key == 35 && p.action.is_some());
            if !matches!(editor_command(system, code, letter, flags), None | Some("copy:" | "cut:" | "insertNewline:")) {
                self.layout.drop_token(instance);
            }
        }
        if outcome.left {
            let end = typing.editor.edit.length();
            if node.kind == Kind::SearchField as u8 && end > 0 {
                let clear = Typed::Replace { range: [0, end], text: "", marked: None };
                outcome.stored = self.type_in(clear, rules, rows, system, surface, host)?.stored;
            }
            self.move_focus(None, surface, host)?;
            if let Some(state) = &mut self.interaction {
                state.typing = None;
            }
            return Ok(outcome);
        }
        if !outcome.handled {
            return Ok(outcome);
        }
        const HOST_BUSY: u32 = 1 << 31;
        let submits = outcome.returned && (search || node.kind == Kind::TextField as u8)
            && props.iter().any(|p| p.key == 35 && p.action.is_some())
            && !access::is_secret(&self.session, instance)?;
        outcome.returned &= !multiline && !submits;
        let submit = submits && !interaction.view.targets()[instance as usize].control.busy
            && !matches!(input, Typed::Key { flags, .. } if flags & HOST_BUSY != 0);
        self.layout.field_hold = Some((identity, typing.drag.hold()));
        let saved = if secure {
            let current = typing.editor.edit.text();
            (current != text).then_some(current)
        } else {
            typing.synced.unsaved(rules, &typing.editor, search).map_err(|_| Error::InvalidReference)?
        };
        let saved = saved.map(str::to_owned);
        let edit = typing.editor.edit.clone();
        let captured = interaction.controls.capture(&mut self.session);
        let report = saved.as_deref().filter(|_| has_secret_name).map(|typed| secret::Report::typed(&text, typed, edit.is_deleting()).fields());
        let value = [report.as_ref().map_or_else(|| Input::Text(saved.as_deref().unwrap_or_else(|| edit.text())), |fields| Input::Record(fields))];
        let mut events = Vec::new();
        let kept = (search && !typing.secret).then(|| edit.text());
        if kept.is_some_and(|kept| kept != text) {
            self.layout.keep_draft(&self.session, instance, edit.text())?;
        }
        if let Some(typed) = saved.as_deref() {
            match binding {
                Some(slot) => {
                    outcome.stored = Some((Keeper::Slot(slot.0), typed.to_string()));
                    events.push(Event::Set(slot, Input::Text(typed)));
                }
                None => {
                    if let Some(name) = self.layout.keep_draft(&self.session, instance, kept.unwrap_or(typed))? {
                        outcome.stored = Some((Keeper::Name(name), typed.to_string()));
                    }
                }
            }
            if changes {
                events.push(Event::ActivateWith { instance, property: 36, arguments: &value });
            }
        }
        if submit {
            events.push(Event::UserActivation { instance, property: 35, arguments: &value });
        }
        if !events.is_empty() {
            self.session.step_with_more(&mut self.layout, &events)?;
        }
        if saved.is_some() && let Some(element) = self.layout.live(identity) {
            self.layout.layout.tree.invalidate_from(element);
        }
        let update = FieldUpdate { identity, edit: &edit, key_window: !surface.inactive };
        self.present_with_field(surface, host, false, Some(update), Some(captured))?;
        self.leave_unseen_focus(host)?;
        if submit {
            self.follow_field_text(rules)?;
        }
        outcome.handled = takes_press.unwrap_or(true);
        Ok(outcome)
    }

    fn build_rows_with_fields(&mut self, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let controls = &self.interaction.get_or_insert_default().controls;
        let captured = controls.capture(&mut self.session);
        if self.layout.build_rows_with_fields(&mut self.session)? {
            self.layout.keeps_rows = true;
            let result = self.present_with_field(surface, host, false, None, Some(captured));
            self.layout.keeps_rows = false;
            result?;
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
            if inputs.iter().any(|input| matches!(input.event, crate::controls::batch::Input::Traverse { .. })) {
                self.build_rows_with_fields(surface, host)?;
            }
            self.sync_controls()?;
            let interaction = self.interaction.as_mut().ok_or(Error::PageFault)?;
            if self.layout.take_jump() {
                interaction.controls.stop_glide();
            }
            for choice in &mut interaction.view.choices {
                choice.scroll(|instance| {
                    let id = self.session.instances().get(instance as usize)?.identity;
                    self.display.drawing()?.strip_scroll(id)
                });
            }
            if inputs.iter().any(|input| matches!(input.event, crate::controls::batch::Input::Key(_))) {
                let Size { width, height } = surface.viewport;
                interaction.controls.keys_scroll = crate::controls::batch::KeysScroll {
                    middle: Point { x: width / 2., y: height / 2. },
                    first: self.layout.first_shown_scroll(),
                };
            }
            let stays = matches!(inputs, [TimedInput { event: crate::controls::batch::Input::Traverse { forward }, .. }, ..] if self.layout.tab_in_time(*forward));
            let inputs = if stays { &[] } else { inputs };
            let before = self.session.revision();
            let bars = interaction.controls.bars;
            let changed = self.session.project(|session| {
                interaction.view.reduces_motion = surface.reduces_motion;
                interaction.controls.reduces_motion = surface.reduces_motion;
                interaction.controls.reduces_transparency = surface.reduces_transparency || surface.flat_glass;
                let time = (!surface.reduces_motion).then_some(surface.now);
                if inputs.iter().any(|input| crate::controls::token_input::follows(input.event)) {
                    self.layout.measure_tokens(session, host)?;
                }
                interaction.view.step(
                    &mut interaction.controls,
                    &mut interaction.actions,
                    session,
                    &mut self.layout,
                    inputs,
                    tap,
                    |spot, session| host.text_press(spot, session),
                )?;
                let mut press_point = interaction.controls.take_press_point();
                let changes = interaction.controls.changes();
                self.follows_pointer = changes.iter().any(|change| match change {
                    Change::Drag { report, .. } => !report.ended,
                    Change::Wheel { .. } => true,
                    _ => false,
                });
                let mut changed = interaction.view.row_dirty || before != session.revision();
                for input in inputs {
                    use crate::controls::batch::Input;
                    match input.event {
                        Input::Hover { point, .. } => changed |= self.layout.point_at(Some([point.x, point.y])),
                        Input::LeaveLook => changed |= self.layout.point_at(None),
                        _ => {}
                    }
                }
                let mut redraws = stays;
                let mut chosen = Vec::new();
                let mut picked_values: Vec<(u32, String)> = Vec::new();
                for &change in changes {
                    if let Change::Activate { instance, .. } = change
                        && let Some(target) = interaction.view.targets().get(instance as usize)
                    {
                        interaction.activation = Some((self.revision, target.identity));
                    }
                    if let Change::TouchColor { instance, touch } = change
                        && let Some(target) = interaction.view.targets().get(instance as usize)
                        && let Some(element) = self.layout.element(instance as usize)
                        && let Some(scene) = self.display.drawing_mut()
                    {
                        let own = self.layout.layout.tree.n(element).frame;
                        let frame = self.layout.layer(element, own);
                        if let Some(rgb) = scene.touch_color(target.identity, frame, touch.moved(own.x - frame.x, own.y - frame.y)) {
                            picked_values.push((instance, format!("#{rgb:06x}")));
                        }
                        redraws = true;
                    }
                    changed |= matches!(
                        change,
                        Change::Focus(_)
                            | Change::PressLook(_)
                            | Change::HoverColor(_)
                            | Change::HoverContent(_)
                            | Change::Uncover { .. }
                    );
                    if let Change::Activate { instance, local: Some(point) } = change
                        && let Some(target) = interaction.view.targets().get(instance as usize)
                        && target.control.kind == crate::controls::widgets::Kind::PieChart
                        && !target.control.disabled
                        && let Some(element) = self.layout.element(instance as usize)
                        && let Some(pie) = self.layout.effects.get(&element).and_then(|fx| fx.pie())
                        && let Some(scene) = self.display.drawing_mut()
                    {
                        let frame = self.layout.layout.tree.n(element).frame;
                        if let Some(sector_id) = scene.click_pie(target.identity, pie, frame, [point.x, point.y], surface.now) {
                            picked_values.push((instance, sector_id));
                        }
                        redraws = true;
                    }
                    if let Change::Preview { instance, fraction } = change
                        && let Some(target) = interaction.view.targets().get(instance as usize)
                        && let Some(scene) = self.display.drawing_mut()
                    {
                        redraws |= scene.preview_bar(target.identity, fraction);
                    }
                    if let Change::PressLook(look) = change {
                        let point = look
                            .and_then(|i| press_point.take_if(|(id, _)| *id == i))
                            .map(|(_, p)| [p.x, p.y]);
                        let look = look.and_then(|i| self.layout.element(i as usize));
                        let scales = !interaction.controls.presses_link();
                        self.layout.show_press(session, look, point, surface.now, surface.reduces_motion, scales)?;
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
                    if let Change::ScrollByKey { instance, step, glides } = change {
                        let e = self.layout.element(instance as usize).ok_or(Error::InvalidReference)?;
                        self.layout.scroll_by_key(session, e, step, glides);
                        changed = true;
                    }
                    if let Change::Scroll { instance, .. } = change {
                        let e = self
                            .layout
                            .element(instance as usize)
                            .ok_or(Error::InvalidReference)?;
                        self.layout.cancel_scroll(e);
                        self.slides.stop(self.layout.identity(e));
                        changed = true;
                    }
                }
                if !self.layout.native_loops {
                    let is_held = interaction.controls.presses();
                    for input in inputs {
                        match input.event {
                            crate::controls::batch::Input::Press { point } | crate::controls::batch::Input::ClickPress { point, .. }
                                if is_held && !surface.reduces_motion && !interaction.controls.presses_link() =>
                            {
                                if let Some(scene) = interaction.view.scene()
                                    && let (crate::controls::page::GlassPress::Glass(glass), _) = scene.press_targets(session, &self.layout, point)?
                                {
                                    self.layout.press_glass(glass, point, surface.now);
                                    redraws = true;
                                }
                            }
                            crate::controls::batch::Input::MovePress { point, .. } if is_held => {
                                redraws |= self.layout.drag_glass(Some(point), surface.now);
                            }
                            _ => {}
                        }
                    }
                    if !is_held {
                        redraws |= self.layout.drag_glass(None, surface.now);
                    }
                }
                if !picked_values.is_empty() {
                    let captured = interaction.controls.capture(session);
                    for (instance, value) in picked_values {
                        let has_change = session
                            .instances()
                            .get(instance as usize)
                            .and_then(|entry| entry.properties.slice(session.properties()))
                            .is_some_and(|props| props.iter().any(|p| p.key == 36 && p.action.is_some()));
                        if has_change {
                            session.step(&[Event::ActivateWith {
                                instance,
                                property: 36,
                                arguments: &[crate::session::Input::Text(&value)],
                            }])?;
                            changed = true;
                        }
                    }
                    interaction.controls.rebind(captured, session);
                }
                if !chosen.is_empty() {
                    let captured = interaction.controls.capture(session);
                    let targets = interaction.view.targets();
                    interaction.actions.dispatch(session, targets, &chosen, |_, _, _| Tap::default())?;
                    interaction.controls.rebind(captured, session);
                }
                if let Some(scene) = self.display.drawing_mut() {
                    if inputs.iter().any(|input| matches!(input.event, crate::controls::batch::Input::CancelPress)) {
                        scene.cancel_switch();
                    }
                    redraws |= show_switches(&interaction.controls, session, scene);
                }
                let held = interaction.controls.held_titles();
                let held = held.map(|at| session.instances()[at as usize].identity);
                if let Some(scene) = self.display.drawing_mut() {
                    redraws |= scene.let_titles_go(held, time);
                }
                redraws |= self.display.show_thumbs(interaction.controls.thumbs(surface.now));
                let bar_changed = !self.layout.native_loops && bars != interaction.controls.bars;
                redraws |= bar_changed && (bars.shown != interaction.controls.bars.shown
                    || bars.scrolled.map(|b| b.0) != interaction.controls.bars.scrolled.map(|b| b.0));
                for input in inputs {
                    if let crate::controls::batch::Input::Key(key @ ("left" | "right")) = input.event
                        && let Some(focus) = interaction.controls.focus
                        && let Some(target) = interaction.view.targets().get(focus as usize)
                    {
                        let control = target.control;
                        redraws |= self.layout.move_time_field(key, control.busy, !control.disabled);
                    }
                }
                if redraws {
                    self.layout.redraw();
                }
                Ok(changed || redraws || bar_changed)
            })?;
            use crate::controls::{batch::Input, field_display::FieldUpdate};
            let pending = interaction.controls.pending_field.take().map(|index| inputs[index].event);
            let selected;
            let field = if let Some(Input::Field(update)) = pending {
                Some(update)
            } else if let Some(Input::Traverse { .. }) = pending
                && let Some(instance) = interaction.controls.focus
                && let Some(system) = interaction.typing_system
                && interaction.typing.as_ref().is_none_or(|typing| typing.editor.edit.marked().is_none())
                && let Some(node) = self.session.instances().get(instance as usize)
                && matches!(Kind::from_code(node.kind), Some(Kind::TextField | Kind::SearchField | Kind::TokenField))
                && let Some(props) = node.properties.slice(self.session.properties())
                && !props.iter().any(|p| p.key == crate::controls::field_label::SECRET_FIELD)
            {
                let text = self.layout.content(&self.session, instance)?.0;
                let (multiline, secure, limit) = typing_lines(&self.session, props);
                let typing = interaction.typing.get_or_insert_with(|| {
                    crate::controls::typing::Typing::field(node.identity, &text, multiline, limit, system, secure)
                });
                typing.tab_to(node.identity, &text, multiline, secure);
                selected = typing.editor.edit.for_display();
                Some(FieldUpdate { identity: node.identity, edit: &selected, key_window: !surface.inactive })
            } else {
                None
            };
            if changed || field.is_some() {
                let captured = interaction
                    .controls
                    .capture(&mut self.session);
                self.present_with_field(surface, host, false, field, Some(captured))?;
                if matches!(inputs, [TimedInput { event: Input::ReportSteps, .. }]) {
                    self.sync_controls()?;
                    let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
                    state.controls.follow_steps(&state.view.scene().ok_or(Error::PageFault)?, inputs);
                    self.display.show_thumbs(state.controls.thumbs(surface.now));
                }
            }
            Ok(())
        }))
        .unwrap_or(Err(Error::PageFault));
        self.settle(&result);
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
        self.sample_motion(surface.now);
        self.follow_tooltip(surface.now)?;
        if let Some(state) = &mut self.interaction {
            if surface.viewport != self.surface.viewport {
                state.edit_menus.resize(surface.viewport);
            }
            state.edit_menus.follow(surface.now, surface.reduces_motion);
        }
        self.validate_scrolls(scrolls)?;
        let captured = self
            .interaction
            .as_ref()
            .map(|state| state.controls.capture(&mut self.session));
        let prior = self.session.revision();
        self.layout.hear_typing(&self.session, events);
        self.session.step_with_more(&mut self.layout, events)?;
        self.session.keep_animation(self.host_animation.take());
        let scene_frame = surface.now > self.surface.now && self.session.scene_moving();
        if surface.now > self.surface.now {
            self.session.advance_scene_with_physics(self.display.drawing(), surface.now)?;
            self.session.advance_physics(self.display.drawing(), surface.now)?;
        }
        self.pager_turns.clear();
        if crate::why::is_on() {
            let scene = self.display.drawing();
            let later = self.surface.now != surface.now;
            let reasons = [
                ("host", self.host_changed),
                ("scene", scene_frame),
                ("session", prior != self.session.revision()),
                ("physics", scene.is_some_and(|s| self.layout.game_queries.is_some() && s.physics_changed())),
                ("due", scene.is_some_and(|s| s.next(self.surface.now, false).is_some_and(|due| surface.now >= due))),
                ("wake", scene.is_some_and(|s| surface.renders_frames && surface.now > self.surface.now && s.next_wake().is_some_and(|wake| wake <= crate::display::FRAME))),
                ("slides", self.slides.moving() && later),
                ("moving", self.layout.is_moving()),
                ("rows", self.layout.awaits_rows()),
                ("answers", self.layout.answers.is_due || self.layout.signs.is_due()),
                ("drag", self.layout.row_drag.as_ref().is_some_and(|drag| drag.moves(self.surface.now))),
                ("entrance", self.layout.needs_entrance_frames() && later),
                ("content", self.layout.content_moving() && later),
                ("signs", (self.layout.answers.moves() || !self.layout.signs.is_empty()) && later),
                ("surface", Surface { now: surface.now, ..self.surface } != surface),
                ("scrolls", !scrolls.is_empty()),
            ];
            let host = crate::why::take_host();
            self.why = reasons.iter().filter(|r| r.1).map(|r| if r.0 == "host" { format!("host({host})") } else { r.0.to_owned() }).collect::<Vec<_>>().join(" ");
            if self.why.is_empty() { crate::why::timed().note("still", self.session_id, String::new); }
        }
        let mut changed = std::mem::take(&mut self.host_changed)
            || scene_frame
            || prior != self.session.revision()
            || self.display.drawing().is_some_and(|scene| {
                self.layout.game_queries.is_some() && scene.physics_changed()
                    || surface.now < self.surface.now && scene.draws_emitters()
                    || scene.next(self.surface.now, false).is_some_and(|due| surface.now >= due)
                    || surface.renders_frames && surface.now > self.surface.now && scene.next_wake().is_some_and(|wake| wake <= crate::display::FRAME)
            })
            || self.slides.moving() && self.surface.now != surface.now
            || self.layout.is_moving()
            || self.layout.awaits_rows()
            || self.layout.answers.is_due
            || self.layout.signs.is_due()
            || self.layout.row_drag.as_ref().is_some_and(|drag| drag.moves(self.surface.now))
            || (self.layout.needs_entrance_frames() || self.layout.content_moving() || self.layout.answers.moves() || !self.layout.signs.is_empty()) && self.surface.now != surface.now
            || Surface {
                now: surface.now,
                ..self.surface
            } != surface;
        let shows_bar = !std::mem::take(&mut self.reveals_focus);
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
            let moved = self.layout.follow_scroll(e, distance);
            changed |= moved;
            let restoring = self.layout.layout.holds_hidden_pages;
            if moved && shows_bar && !restoring && self.layout.layout.tree.n(e).kind == crate::layout::tree::Kind::Scroll {
                let bars = &mut self.interaction.get_or_insert_with(Box::default).controls.bars;
                bars.scrolled = Some((self.layout.identity(e), surface.now));
            }
            if self.looks_ahead {
                self.layout.look_ahead(e, scroll.distance, surface.now - self.surface.now);
            }
        }
        if changed {
            self.present_with_field(surface, host, false, None, captured)?;
            self.leave_unseen_focus(host)?;
        }
        Ok(())
    }

    fn settle<T>(&mut self, result: &Result<T>) {
        self.failed = result.is_err();
        self.retries = !matches!(result, Ok(_) | Err(Error::PageFault));
        if let Some(state) = self.interaction.as_mut().filter(|_| result.is_err()) {
            state.controls.pending_field = None;
        }
    }

    fn leave_unseen_focus(&mut self, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        let Some(state) = &mut self.interaction else { return Ok(()) };
        let removed = std::mem::take(&mut state.controls.focus_is_removed) && state.controls.focus.is_none();
        let closed = state.controls.focus.is_some_and(|instance| self.layout.closes_field(&state.view, instance));
        let focused = state.controls.focus.and_then(|instance| self.layout.element(instance as usize));
        if removed {
            state.actions.leave_focused();
        } else {
            self.session.discard_focused();
        }
        if !removed && !closed && !focused.is_some_and(|e| self.layout.is_out_of_sight(e)) {
            return Ok(());
        }
        self.move_focus(None, self.surface, host)
    }

    fn move_focus(&mut self, next: Option<u32>, surface: Surface, host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        self.failed = true;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let state = self.interaction.as_mut().ok_or(Error::PageFault)?;
            state.controls.set_focus(next);
            let captured = state.controls.capture(&mut self.session);
            self.session.project(|session| {
                state.actions.dispatch(session, state.view.targets(), &[Change::Focus(next)], |_, _, _| Tap::default())
            })?;
            self.present_with_field(surface, host, false, None, Some(captured))
        }))
        .unwrap_or(Err(Error::PageFault));
        self.settle(&result);
        result
    }

    fn why_rows(&self) -> String {
        if !crate::why::is_on() { return String::new(); }
        self.session.instances().iter().filter_map(|item| self.session.lazy_rows(item.identity).map(|(count, range)| format!("[{count}: {range:?}+{:?}]", self.session.retained_rows(item.identity).unwrap_or_default()))).collect::<Vec<_>>().join(" ") + &format!(" n{}", self.session.instances().len())
    }

    fn draw(&mut self, surface: Surface) -> Result<()> {
        if !crate::why::is_on() { return self.draw_now(surface); }
        let before = self.display.drawing().map(|scene| scene.commands.clone()).unwrap_or_default();
        let ids: Vec<_> = self.session.instances().iter().map(|item| item.identity.0).collect();
        let renumbered = std::mem::replace(&mut self.why_ids, ids) != self.why_ids;
        let reason = if self.why.starts_with("again") { std::mem::take(&mut self.why) } else { "present".to_owned() };
        let timed = crate::why::timed();
        self.draw_now(surface)?;
        let (page, scene) = (self.session_id, self.display.drawing());
        let after = scene.map_or(&[][..], |scene| &scene.commands);
        timed.note("draw", page, || {
            let same = |a: &crate::display::Command, b: &crate::display::Command| (a.element, a.step) == (b.element, b.step);
            let what = if before == after { "same" } else if before.len() == after.len() && before.iter().zip(after).all(|(a, b)| same(a, b)) { "numbers only" } else { "changed" };
            format!("{reason} | {what} | rows {} | {} of {} kept", if renumbered { "renumbered" } else { "as before" }, scene.map_or(0, |s| s.kept_commands()) * 10 / after.len().max(1) * 10, 100)
        });
        Ok(())
    }

    fn draw_now(&mut self, surface: Surface) -> Result<()> {
        let pause_loops = match &self.loop_pause {
            LoopPause::FollowWindow => crate::display::PauseLoops::FollowWindow,
            LoopPause::None => crate::display::PauseLoops::None,
            LoopPause::All => crate::display::PauseLoops::All,
            LoopPause::Below(id) => crate::display::PauseLoops::Below(
                self.layout.find(&self.session, id)?.unwrap_or(crate::layout::tree::NIL),
            ),
        };
        let stage = crate::display::Stage {
            active: !surface.inactive || surface.app_active,
            pause_loops,
            reduces_motion: surface.reduces_motion,
            rests: surface.rests,
            is_tracking: std::mem::take(&mut self.follows_pointer),
            media_offset: self.media.map_or(0.0, |media| media.offset),
            ..crate::display::Stage::at(surface.now)
        };
        let unsent = self.display.drawing_mut().map(|scene| std::mem::take(&mut scene.timer_events)).unwrap_or_default();
        if self.slides.display(&mut self.layout, stage, surface.viewport, surface.grid, &mut self.display)
            && !self.display.skip_field_labels
            && !self.display.flat_dirty
        {
            self.display.append_field_labels(&self.layout, &self.session)?;
        }
        if let Some(scene) = self.display.drawing_mut() {
            scene.session_id = self.session_id;
            scene.timer_events.splice(0..0, unsent);
        }
        if !self.display.is_complete() {
            return Err(Error::Limit("display layers"));
        }
        self.refresh_needed_host_texts();
        Ok(())
    }

    fn present(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        environment_changed: bool,
    ) -> Result<()> {
        self.present_with_field(surface, host, environment_changed, None, None)
    }

    #[track_caller]
    fn present_with_field(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        environment_changed: bool,
        field: Option<crate::controls::field_display::FieldUpdate<'_>>,
        captured: Option<CapturedInstances>,
    ) -> Result<()> {
        let (timed, from) = (crate::why::timed(), std::panic::Location::caller().line());
        let first = self.present_pass(surface, host, environment_changed, field, captured);
        { let rows = self.why_rows(); timed.note("present", self.session_id, || format!("L{from} {} {rows}", std::mem::take(&mut self.why))); }
        let mut focus_events = first?;
        for _ in 0..8 {
            if focus_events.is_empty() {
                break;
            }
            self.leave_unseen_focus(host)?;
            self.failed = true;
            let captured = self.interaction.as_ref().map(|state| state.controls.capture(&mut self.session));
            self.session.step(&focus_events)?;
            focus_events = self.present_pass(surface, host, false, None, captured)?;
        }
        Ok(())
    }

    fn present_pass(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        environment_changed: bool,
        field: Option<crate::controls::field_display::FieldUpdate<'_>>,
        captured: Option<CapturedInstances>,
    ) -> Result<Vec<Event<'static>>> {
        self.failed = true;
        if let Some(media) = &mut self.media {
            // An overlay can be laid out on its own clock before it joins the window.
            if surface.renders_frames && !self.surface.renders_frames {
                media.asked = None;
            }
            media.follow(surface.now, host);
        }
        surface.apply_grid(&mut self.layout);
        self.layout.row_keep = surface.row_keep;
        if self.layout.draws_below != surface.draws_below {
            self.layout.draws_below = surface.draws_below;
            self.layout.redraw();
        }
        self.layout.reduces_transparency = surface.reduces_transparency;
        self.layout.nests_glass = surface.nests_glass;
        self.layout.overflows_viewport = surface.overflows_viewport;
        self.layout.button_feedback = surface.button_feedback;
        self.layout.scrollers.style = surface.indicator;
        if surface.renders_frames && self.layout.native_loops {
            self.layout.set_native_loops(false);
            self.layout.presented_rolls(&[]);
        }
        self.layout.physics_focused = !surface.inactive;
        self.layout.wave_seed = surface.capturing.then_some(1);
        self.layout.fields = surface.fields;
        self.layout.builds_rows_later = true;
        let environment_changed = std::mem::take(&mut self.pending_environment) || environment_changed;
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
            || surface.fields != self.surface.fields
            || surface.indicator != self.surface.indicator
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
        let moment = Moment {
            now: surface.now,
            reduces_motion: surface.reduces_motion,
        };
        self.slides.step(&mut self.layout, moment);
        let focused = match (&captured, &self.interaction) {
            (Some(captured), _) => captured.focused(),
            (None, state) => state.as_ref().and_then(|state| state.controls.focused(self.session.instances())),
        };
        self.layout.keep_focused(focused);
        self.layout.build_more_rows();
        self.session
            .show(&mut self.layout, host, surface.viewport)?;
        self.follow_added_tokens(host, surface.viewport)?;
        self.layout.follow_token_rooms(&self.session, self.resources, host)?;
        self.layout.place_held_rows(&mut self.session, host, surface.viewport)?;
        self.session.dispatch_scrolls(&mut self.layout)?;
        let moved = self.layout.move_scrolls(
            &mut self.session,
            host,
            surface.viewport,
            moment,
        )?;
        self.session.dispatch_scrolls(&mut self.layout)?;
        moved.strips.into_iter().for_each(|strip| self.slides.stop(strip));
        self.slides.start(&mut self.layout, &mut self.session, host, surface.viewport, moment)?;
        self.layout.follow_rows(&self.session, host, surface.now, surface.reduces_motion)?;
        self.pager_turns.extend(moved.turns);
        self.layout.prepare_letters(&self.session, self.resources, host)?;
        if surface.layout_only && self.layout.movers.lending {
            if let (Some(state), Some(captured)) = (&mut self.interaction, captured) {
                state.controls.rebind(captured, &mut self.session);
            }
            { self.host_changed = true; crate::why::host(line!()); }
            return Ok(Vec::new());
        }
        let mut focus_events = Vec::new();
        if let Some(state) = &mut self.interaction {
            let (pointed, focus) = match &captured {
                Some(captured) => (captured.pointed(), captured.focus(self.session.instances())),
                None => (state.controls.pointed(self.session.instances()), state.controls.focus),
            };
            self.layout.point(&self.session, pointed)?;
            let in_front = state.typing.as_ref().map(|_| !surface.inactive);
            let typing = state.typing.as_mut().zip(state.typing_system);
            focus_events = self.layout.focus_outline_at(&self.session, focus, &mut state.view, surface.now, field, in_front, typing)?;
            self.layout.follow_held_token(&self.session)?;
        }
        self.layout.follow_misspelled(&self.session)?;
        self.layout.outlined_at(surface.now, self.session.revision());
        self.layout.follow_press(&self.session, surface.now)?;
        self.layout.follow_signs(&self.session, surface.now)?;
        let bars = self.interaction.as_mut().map(|state| &mut state.controls.bars);
        self.layout.follow_scrollers(&self.session, bars.unwrap_or(&mut Default::default()), surface.now)?;
        if let Some(state) = &mut self.interaction
            && let Some(scene) = self.display.drawing_mut()
        {
            settle_switches(&mut state.controls.switch_choices, &self.session);
            show_switches(&state.controls, &self.session, scene);
        }
        self.place_row(surface.now)?;
        self.draw(surface)?;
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
                .filter_map(|note| {
                    let instance = self.session.instances().iter().position(|item| item.identity == note.id)?;
                    Some(Event::ActivateWith {
                        instance: instance as u32,
                        property: 36,
                        arguments: if note.event == "half" { &HALF_ARG } else { &TIMEOUT_ARG },
                    })
                })
                .collect();
            if !calls.is_empty() {
                self.session.step(&calls)?;
            }
        }
        self.session.report_tabs(&mut self.layout)?;
        self.layout.look_for_more(&self.session)?;
        if let (Some(state), Some(captured)) = (&mut self.interaction, captured) {
            state.controls.rebind(captured, &mut self.session);
        }
        if surface.accessibility {
            self.access = self.access_rows(host, true)?;
        } else {
            self.access.clear();
        }
        self.surface = surface;
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(Error::Limit("revision"))?;
        self.follow_places()?;
        self.failed = false;
        Ok(focus_events)
    }
}

pub mod hosted;
pub(crate) mod row_drag;

mod code_input;
mod entry_input;
mod find_input;
mod time_input;
mod token_keys;

#[cfg(test)]
mod control_table;

#[cfg(test)]
#[test]
fn a_page_moves_through_a_small_stack() {
    assert!(size_of::<Page<'_>>() <= 5 << 10);
}
