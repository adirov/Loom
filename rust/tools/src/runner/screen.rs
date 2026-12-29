use super::{
    Prepared,
    expression::{ALLOWED, Resolver},
    locale::Formats,
    mocks::Mocks,
    run::Log,
    values::{export, reason, with_inputs},
    viewport::{Fallback, Fonts, LayoutHost, Viewport},
};
use crate::{
    Value,
    protocol::{Fields, object},
    scenario::{Scenario, state_slot},
    theme_export,
};
use loom_compiler::{Builtin, Document, Instr, PropKey, Trust as Access, libraries::FunctionKind};
use loom_runtime::{
    binary::DecodeProfile,
    controls::{
        Point,
        actions::{Actions, Tap},
        batch::{CapturedInstances, Change, Controls, Input as ControlInput, TimedInput},
        caret_places::{CaretPlaces, Letter},
        choice::ChoiceInput,
        editing::FieldActions,
        hit::HitWalk,
        input_keys::{self, System},
        keyboard::{COMMAND, CONTROL, KeyChord, OPTION, SHIFT},
        page::ControlPage,
        reorder,
        typing::{Row, Rows, Segmented, Typed, Typing},
        widgets::Kind as ControlKind,
    },
    display::{Display, Grid, Stage, Theme},
    document::decode,
    environment::{Environment, Translations},
    host::{Binding, Effect, Kind, TextStyles},
    identity::InstanceId,
    journal::Recording,
    layout::tree::{Kind as LayoutKind, NIL},
    letters::letter_has_one_spelling,
    model::{Frame, SlotId, Trust},
    session::{EvaluatedProperty, Event, Input, Instance, Session},
};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

fn error(doc: &Document, e: loom_runtime::values::Error) -> String {
    use loom_runtime::values::Error;
    match e {
        Error::UnboundFunction(i) | Error::MissingReply(i)
            if (i as usize) < doc.functions.len() =>
        {
            format!("{}: {e:?}", doc.functions[i as usize])
        }
        _ => reason(e),
    }
}

const COLORS_AT_ONCE: usize = 64;

fn components(theme: &Theme, color: &Value) -> Value {
    let one = |color: &Value| {
        color
            .as_str()
            .and_then(|name| theme.resolve_color(name))
            .map_or(Value::Null, |rgba| {
                Value::list(rgba.map(Value::Double).to_vec())
            })
    };
    match color.as_list() {
        Some(colors) if colors.len() > COLORS_AT_ONCE => Value::Null,
        Some(colors) => Value::list(colors.iter().map(one).collect()),
        None => one(color),
    }
}

fn trust(t: Access) -> Trust {
    match t {
        Access::App => Trust::App,
        Access::User => Trust::User,
        Access::Untrusted => Trust::Untrusted,
    }
}
fn slot(doc: &Document, name: &str) -> Result<SlotId, String> {
    state_slot(doc, name)
        .map(|i| SlotId(i as u32))
        .ok_or_else(|| format!("unknown state slot {name}"))
}
fn answer(v: &Value) -> &Value {
    if ["value", "reply", "replies", "publish"]
        .iter()
        .any(|k| v.contains(k))
    {
        v.field("value")
    } else {
        v
    }
}

fn delay(v: &Value, name: &str) -> Result<f64, String> {
    if !v.contains("delayMs") {
        return Ok(0.);
    }
    v.field("delayMs")
        .as_double()
        .filter(|n| (0.0..=3_600_000.).contains(n))
        .ok_or_else(|| format!("{name}: delayMs is out of range"))
}

fn records(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .as_list()
        .unwrap_or_default()
        .iter()
        .filter(|v| v.as_record().is_some())
}

fn finished_handler<'v>(name: &str, args: &'v [Value]) -> Option<&'v str> {
    let (target, options) = match name {
        "effects.fly" => (args.get(2), args.get(3)),
        "effects.play" if args.first()?.as_str().is_some() => (args.get(1), args.get(2)),
        _ => return None,
    };
    target?.as_str()?;
    options?.string("then").filter(|then| !then.is_empty())
}

enum Target {
    Handler(String),
    Source(SlotId, u64),
    Reply(u64, u8, bool),
}
struct ClockDeadline {
    millis: f64,
    seconds: f64,
    order: u64,
}

struct Pending {
    time: f64,
    order: u64,
    target: Target,
    value: Value,
    call: Option<(String, Instant)>,
}

#[derive(Default)]
struct Keyboard {
    page: ControlPage,
    controls: Controls,
    actions: Actions,
    held: CapturedInstances,
    typing: Option<Typing>,
}

impl Keyboard {
    const SYSTEM: System = if cfg!(target_os = "macos") {
        System::Mac
    } else if cfg!(target_os = "windows") {
        System::Windows
    } else {
        System::Linux
    };

    fn field_editor(&mut self, identity: InstanceId, text: &str) -> &mut Typing {
        if self
            .typing
            .as_ref()
            .is_some_and(|t| t.identity != identity || t.editor.edit.text() != text)
        {
            self.typing = None;
        }
        self.typing
            .get_or_insert_with(|| Typing::new(identity, text, false, 0, Self::SYSTEM))
    }

    fn follow(&mut self, instances: &[Instance]) {
        let held = std::mem::take(&mut self.held);
        self.controls.rebind_instances(held, instances);
        self.held = self.controls.capture_instances(instances)
    }
}

pub(super) struct Drawn {
    pub frame: Frame,
    pub interactive: bool,
}

#[derive(Default)]
pub(super) struct Surface {
    pub scale: Option<f64>,
    pub palette: Option<Vec<(String, loom_runtime::display::Rgba)>>,
}

pub(super) struct Screen<'a> {
    pub sites: &'a [super::Site],
    functions: &'a super::Functions,
    strings: Vec<(&'a str, &'a str)>,
    translations: &'a Arc<Translations>,
    pub viewport: Viewport<'a>,
    pub doc: &'a Document,
    pub runtime: Session<'a>,
    pub events: Vec<(String, Vec<Value>)>,
    pub calls: Vec<(String, Vec<Value>)>,
    scenario: &'a Scenario,
    mocks: &'a Mocks<'a>,
    lookup: std::cell::RefCell<super::lookup::Lookup>,
    cursors: BTreeMap<String, usize>,
    pending: Vec<Pending>,
    landings: Vec<String>,
    pub(super) settled: bool,
    keyboard: Option<Box<Keyboard>>,
    journal: Option<Rc<Log>>,
    simulate_mocks: bool,
    active: Option<InstanceId>,
    time: f64,
    pub opened: std::time::Instant,
    observer: Option<Observer>,
    pub styles: Option<&'a TextStyles>,
}

/// Called at the points where a window would redraw: once the page is open and after every mocked reply.
pub(super) type Observer = Rc<dyn Fn(&mut Screen<'_>) -> Result<(), String>>;

impl Screen<'_> {
    pub fn run<T>(
        p: &Prepared,
        scenario: &Scenario,
        play: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        Self::run_rows(p, scenario, false, play)
    }

    pub fn run_rows<T>(
        p: &Prepared,
        scenario: &Scenario,
        nearest_only: bool,
        play: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        Self::run_on(p, scenario, nearest_only, Surface::default(), play)
    }

    pub(super) fn run_on<T>(
        p: &Prepared,
        scenario: &Scenario,
        nearest_only: bool,
        surface: Surface,
        play: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        match p.fonts {
            Fonts::Fixed => Self::run_with_layout(
                p,
                scenario,
                nearest_only,
                &mut Fallback,
                Some(Fallback),
                surface,
                play,
            ),
            Fonts::Host(open) => Self::run_with_layout(
                p,
                scenario,
                nearest_only,
                &mut *open(scenario),
                None,
                surface,
                play,
            ),
        }
    }

    pub(super) fn run_measured<T>(
        p: &Prepared,
        scenario: &Scenario,
        host: &mut dyn LayoutHost,
        backing: f64,
        play: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let surface = Surface {
            scale: Some(backing),
            palette: None,
        };
        Self::run_with_layout(p, scenario, false, host, None, surface, play)
    }

    fn run_with_layout<T>(
        p: &Prepared,
        scenario: &Scenario,
        nearest_only: bool,
        host: &mut dyn LayoutHost,
        letters: Option<Fallback>,
        surface: Surface,
        play: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let doc = &p.compiled;
        let dark = scenario.theme.as_deref() == Some("dark");
        let project = theme_export::for_appearance(&p.themes, dark);
        let dark = match project {
            Some(theme) if surface.palette.is_none() => theme.is_dark,
            _ => dark,
        };
        let styles = project.and_then(|theme| theme.fonts.as_ref());
        host.set_text_styles(styles);
        let palette = surface.palette.or_else(|| Some(project?.palette()));
        let simulate_mocks = p.simulate_mocks || p.journal.is_some();
        let mut values = scenario.state.values().collect::<Vec<_>>();
        let slots = scenario
            .state
            .keys()
            .map(|k| slot(doc, k))
            .collect::<Result<Vec<_>, _>>()?;
        let mut functions = Vec::new();
        for f in doc.functions.iter().flat_map(|name| {
            p.registry
                .function(name)
                .filter(|f| f.kind != FunctionKind::Async)
                .into_iter()
                .chain(p.registry.function_of_kind(name, FunctionKind::Async))
        }) {
            let name = f.name.as_str();
            let script = scenario.libraries.get(name);
            let source = simulate_mocks && f.kind == FunctionKind::Source;
            let result = if f.kind != FunctionKind::Pure && !source {
                None
            } else if let Some(v) = script {
                values.push(v);
                Some(values.len() - 1)
            } else if source || name == "time.media" {
                None
            } else if name.starts_with("format.")
                || name.starts_with("text.")
                || name.starts_with("time.")
                || name.starts_with("motion.")
            {
                continue;
            } else {
                values.push(&Value::Null);
                Some(values.len() - 1)
            };
            functions.push((f, result));
        }
        with_inputs(&values, |inputs| {
            let initial = slots
                .into_iter()
                .zip(inputs.iter().copied())
                .collect::<Vec<_>>();
            let mocks = Mocks::new(
                functions
                    .iter()
                    .filter_map(|(f, i)| Some((f.name.as_ref(), inputs[(*i)?]))),
                letters,
                host.text_queries(),
            );
            let bindings = functions
                .iter()
                .map(|(f, _)| Binding {
                    name: &f.name,
                    kind: match f.kind {
                        FunctionKind::Action => Kind::Action,
                        FunctionKind::Pure => Kind::Pure,
                        FunctionKind::Source => Kind::Source,
                        FunctionKind::Async => Kind::Async,
                    },
                    access: trust(f.access),
                    min_arguments: *f.arity().start() as u8,
                    max_arguments: *f.arity().end() as u8,
                    replies: &[],
                })
                .collect::<Vec<_>>();
            let strings = scenario
                .strings
                .iter()
                .filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)))
                .collect::<Vec<_>>();
            let symbols = host
                .symbols()
                .map(|draws| move |name: &str| draws(name, dark));
            let environment = Environment::new(&strings, &[])
                .map_err(reason)?
                .with_translations(p.translations.clone())
                .with_millisecond_clock()
                .with_test_clock_order()
                .with_pure_host(&mocks)
                .with_fact_host(&Formats::OPCODES, Formats::system().as_ref())
                .with_library_host(Formats::system().clone());
            let environment = if let Some(draws) = &symbols {
                environment.with_symbols(draws)
            } else {
                environment
            };
            let environment = if simulate_mocks {
                environment.with_source_host(&mocks)
            } else {
                environment
            };
            let environment = if let Some(colors) = &palette {
                environment
                    .with_palette(colors.iter().map(|(name, rgba)| (name.as_str(), *rgba)))
                    .map_err(reason)?
            } else {
                environment
            };
            let access = trust(p.trust);
            let _recording = p.journal.clone().map(|journal| Recording::start(journal));
            let runtime = if access == Trust::App {
                let decoded = decode(&p.bytes, DecodeProfile::Bundled).map_err(reason)?;
                Session::open_with_environment(decoded, access, &initial, &bindings, environment)
                    .map_err(|e| error(doc, e))?
            } else {
                Session::open_restricted_with_environment(
                    &p.bytes,
                    access,
                    &initial,
                    &bindings,
                    environment,
                )
                .map_err(reason)?
            };
            let theme = if palette.is_some() {
                runtime.theme(dark)
            } else {
                Theme::standard(dark)
            };
            let mut screen = Screen {
                sites: &p.sites,
                functions: &p.functions,
                strings,
                translations: &p.translations,
                viewport: Viewport::new(doc, scenario, host, surface.scale, theme),
                doc,
                runtime,
                events: vec![],
                calls: vec![],
                scenario,
                mocks: &mocks,
                lookup: Default::default(),
                cursors: BTreeMap::new(),
                pending: vec![],
                landings: vec![],
                settled: false,
                keyboard: None,
                journal: p.journal.clone(),
                simulate_mocks,
                active: None,
                time: 0.,
                opened: std::time::Instant::now(),
                observer: p.observer.clone(),
                styles,
            };
            screen.viewport.page.nearest_rows_only = nearest_only;
            if let Some(journal) = &screen.journal {
                journal.start();
            }
            let turned = slot(doc, "env.rtl")
                .ok()
                .filter(|_| screen.viewport.page.layout.right_to_left);
            if let Some(slot) = turned {
                screen.runtime.suspend_sources();
                screen
                    .runtime
                    .step(&[Event::Set(slot, Input::Bool(true))])
                    .map_err(|e| error(doc, e))?;
                screen.collect()?;
                screen.events.clear()
            }
            if simulate_mocks {
                mocks.start()
            }
            if simulate_mocks || turned.is_some() {
                screen.runtime.start_sources().map_err(|e| error(doc, e))?
            }
            screen.collect()?;
            screen.layout()?;
            screen.updated()?;
            screen.advance(0.)?;
            play(&mut screen)
        })
    }

    fn reduces_motion(&self) -> bool {
        self.scenario
            .libraries
            .get("motion.reduced")
            .is_some_and(Value::is_truthy)
    }
    pub(super) fn frame(&mut self, millis: f64) -> Result<(), String> {
        self.time += millis;
        self.runtime
            .step(&[Event::Clock(self.time / 1000.)])
            .map_err(|e| error(self.doc, e))?;
        self.record()
    }
    pub(super) fn draw(&mut self, display: &mut Display) -> bool {
        self.draw_at(Grid::default(), display)
    }

    pub(super) fn draw_at(&mut self, grid: Grid, display: &mut Display) -> bool {
        let mut stage = Stage::at(self.time / 1000.);
        stage.reduces_motion = self.reduces_motion();
        let size = self.viewport.size;
        self.viewport.page.display_at(stage, size, grid, display)
    }

    pub(super) fn seconds(&self) -> f64 {
        self.time / 1000.
    }

    pub(super) fn snapshot_scene(&mut self, grid: Grid, scene: &mut loom_runtime::display::Scene) {
        let mut stage = Stage::at(self.time / 1000.);
        stage.reduces_motion = self.reduces_motion();
        self.viewport
            .page
            .scene_at(stage, self.viewport.size, grid, scene);
    }

    pub(super) fn follow(&self, at: usize, identity: InstanceId) -> Option<usize> {
        let nodes = self.runtime.instances();
        match nodes.get(at) {
            Some(node) if node.identity == identity => Some(at),
            _ => nodes.iter().position(|node| node.identity == identity),
        }
    }

    pub(super) fn layout(&mut self) -> Result<(), String> {
        let known = self.runtime.effects().len();
        let size = self.viewport.size;
        self.runtime
            .project(|session| session.publish_view_size(size))
            .map_err(|e| error(self.doc, e))?;
        self.collect_from(known)?;
        for _ in 0..32 {
            let revision = self.runtime.revision();
            let known = self.runtime.effects().len();
            let reduces_motion = self.reduces_motion();
            self.viewport
                .show(&mut self.runtime, self.time / 1000., reduces_motion)?;
            if revision != self.runtime.revision() {
                self.collect_from(known)?
            }
            if !self
                .runtime
                .run_appearance_handlers(&mut self.viewport.page)
                .map_err(|e| error(self.doc, e))?
            {
                self.viewport
                    .page
                    .look_for_more(&self.runtime)
                    .map_err(reason)?;
                if self.viewport.page.asks_for_more() {
                    self.runtime
                        .step_with_more(&mut self.viewport.page, &[])
                        .map_err(|e| error(self.doc, e))?;
                    self.collect()?;
                    continue;
                }
                if let Some(keyboard) = &mut self.keyboard {
                    keyboard.follow(self.runtime.instances())
                }
                return Ok(());
            }
            self.collect()?;
        }
        Err("too many appearance updates".into())
    }
    fn record(&mut self) -> Result<(), String> {
        self.collect()?;
        self.land()
    }
    fn land(&mut self) -> Result<(), String> {
        self.settled = true;
        for name in std::mem::take(&mut self.landings) {
            if self.doc.handlers.iter().any(|h| *h.name == name) {
                self.runtime
                    .step(&[Event::Handler(&name, &[])])
                    .map_err(|e| error(self.doc, e))?;
                self.collect()?;
            }
        }
        self.layout()
    }
    pub(super) fn settle(&mut self) -> Result<(), String> {
        if self.landings.is_empty() {
            return Ok(());
        }
        self.land()?;
        self.advance(0.)
    }
    fn fault(&self, message: String) -> Result<(), String> {
        let Some(journal) = &self.journal else {
            return Err(message);
        };
        journal.fault(message);
        Ok(())
    }
    fn hide_secrets(&self, journal: &Log) {
        let secure = |i: &usize| self.flag(*i, PropKey::Secure);
        let bound = |i| Some(self.prop(i, PropKey::Binding)?.binding?.0 as usize);
        let shown = (0..self.runtime.instances().len()).filter(secure);
        let fixed = super::profile::secret_slots(self.doc);
        journal.hide(shown.filter_map(bound).chain(fixed))
    }
    fn collect(&mut self) -> Result<(), String> {
        self.collect_from(0)
    }
    fn collect_from(&mut self, mut known: usize) -> Result<(), String> {
        let mut immediate = Vec::new();
        for _ in 0..10000 {
            if let Some(journal) = &self.journal {
                self.hide_secrets(journal)
            }
            self.collect_effects(known, &mut immediate)?;
            known = 0;
            if immediate.is_empty() {
                return Ok(());
            }
            let args = immediate
                .iter()
                .map(|(_, _, value)| value)
                .collect::<Vec<_>>();
            with_inputs(&args, |inputs| {
                let events = immediate
                    .iter()
                    .zip(inputs)
                    .map(|(&(slot, generation, _), &value)| Event::Source {
                        slot,
                        generation,
                        value,
                    })
                    .collect::<Vec<_>>();
                self.runtime.step(&events).map_err(|e| error(self.doc, e))
            })?;
            immediate.clear();
        }
        Err("too many mock responses".into())
    }
    fn collect_effects(
        &mut self,
        known: usize,
        immediate: &mut Vec<(SlotId, u64, Value)>,
    ) -> Result<(), String> {
        if let Err(message) = self.mocks.take(&mut self.calls) {
            self.fault(message)?
        }
        let values = self.runtime.values();
        for effect in self.runtime.effects().iter().skip(known) {
            let order = effect.clock_order();
            let (function, args, target) = match effect {
                Effect::Emit { name, args, .. } => {
                    let name = values.string(*name).map_err(reason)?;
                    let args = args
                        .iter()
                        .map(|v| export(values, *v))
                        .collect::<Result<_, _>>()?;
                    self.events.push((name.to_owned(), args));
                    continue;
                }
                Effect::Action { function, args, .. } => {
                    let name = &self.doc.functions[*function as usize];
                    if name.starts_with("scroll.")
                        && !self.scenario.libraries.contains_key(&**name)
                        && let Some(request) =
                            loom_runtime::layout::request::ScrollRequest::read(values, name, args)
                                .map_err(reason)?
                    {
                        self.viewport.page.scroll_to(request);
                    }
                    (*function, args, None)
                }
                Effect::Await {
                    function,
                    branch,
                    request,
                    args,
                    ..
                } => (
                    *function,
                    args,
                    Some(Target::Reply(*request, *branch, false)),
                ),
                Effect::Subscribe {
                    slot,
                    function,
                    generation,
                    args,
                    ..
                } => (*function, args, Some(Target::Source(*slot, *generation))),
                Effect::ActionStopped(_) | Effect::Handled { .. } | Effect::Timer { .. } => continue,
                Effect::CancelAwait { request, branch } => {
                    self.pending.retain(
                        |p| !matches!(p.target,Target::Reply(r,b,_) if r==*request&&b==*branch),
                    );
                    continue;
                }
            };
            let name = self.doc.functions[function as usize].as_ref();
            let args = args
                .iter()
                .map(|v| export(values, *v))
                .collect::<Result<Vec<_>, _>>()?;
            let mut script = self.scenario.libraries.get(name);
            if let Some(sequence) = script.and_then(|v| v.field("sequence").as_list()) {
                let index = self.cursors.entry(name.to_owned()).or_default();
                script = sequence.get(*index);
                if script.is_none() {
                    let message =
                        format!("{name}: mock responses exhausted at call {}", *index + 1);
                    self.fault(message)?
                } else {
                    *index += 1
                }
            } else if let Some(table) = script.and_then(|v| v.field("byArgument").as_record()) {
                script = table.get(&args.first().map(Value::text).unwrap_or_default());
            }
            match target {
                Some(Target::Source(slot, generation)) => {
                    self.pending
                        .retain(|p| !matches!(p.target,Target::Source(s,_) if s == slot));
                    if let Some(script) = script {
                        if self.journal.is_none()
                            && (script.contains("value")
                                || !["publish", "reply", "replies"]
                                    .iter()
                                    .any(|k| script.contains(k)))
                        {
                            immediate.push((slot, generation, answer(script).clone()));
                        }
                        for publication in records(script.field("publish")) {
                            let delay = delay(publication, name)?;
                            if !publication.contains("value") {
                                return Err(format!(
                                    "{name}: publication requires a value and a valid delay"
                                ));
                            }
                            self.pending.push(Pending {
                                time: self.time + delay,
                                order,
                                target: Target::Source(slot, generation),
                                value: publication.field("value").clone(),
                                call: None,
                            });
                        }
                    } else if name == "theme.components"
                        && !self.scenario.libraries.contains_key(name)
                    {
                        let color = args.first().unwrap_or(&Value::Null);
                        let colors = components(&self.viewport.page.theme, color);
                        immediate.push((slot, generation, colors));
                    }
                }
                Some(Target::Reply(request, branch, _)) => {
                    let (delay, value, failed) = match script {
                        None if name == "time.sleep" => (
                            args.first()
                                .and_then(Value::as_finite_double)
                                .filter(|&ms| ms > 0.)
                                .map_or(0., |ms| ms.min(3_600_000.)),
                            Value::Bool(true),
                            false,
                        ),
                        None => (0., Value::Null, false),
                        Some(s) if s.contains("error") => {
                            (delay(s, name)?, s.field("error").clone(), true)
                        }
                        Some(s) => (
                            if ["value", "reply", "replies", "publish"]
                                .iter()
                                .any(|k| s.contains(k))
                            {
                                delay(s, name)?
                            } else {
                                0.
                            },
                            answer(s).clone(),
                            false,
                        ),
                    };
                    self.pending.push(Pending {
                        time: self.time + delay,
                        order,
                        target: Target::Reply(request, branch, failed),
                        value,
                        call: None,
                    });
                }
                None => {
                    if let Some(s) = script {
                        let call = self.journal.as_ref();
                        let call = call.map(|_| (name.to_owned(), Instant::now()));
                        let single = Some(s.field("reply")).filter(|v| v.as_record().is_some());
                        for reply in single.into_iter().chain(records(s.field("replies"))) {
                            let handler = reply
                                .string("handler")
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| {
                                    format!("{name}: reply requires a handler and a valid delay")
                                })?;
                            let handler = if handler == "$event" {
                                args.first().map(Value::text).unwrap_or_default()
                            } else {
                                handler.to_owned()
                            };
                            self.pending.push(Pending {
                                time: self.time + delay(reply, name)?,
                                order,
                                target: Target::Handler(handler),
                                value: reply.field("args").clone(),
                                call: call.clone(),
                            });
                        }
                    } else if !self.scenario.libraries.contains_key(name)
                        && let Some(then) = finished_handler(name, &args)
                    {
                        self.landings.push(then.to_owned())
                    }
                }
                Some(Target::Handler(_)) => unreachable!(),
            }
            if self.journal.is_none() {
                self.calls.push((name.to_owned(), args))
            }
            if self.pending.len() > 10000 {
                return Err("too many mock responses".into());
            }
        }
        Ok(())
    }
    fn next_runtime_delivery(&self) -> Option<ClockDeadline> {
        let (seconds, order) = self.runtime.test_clock_deadline()?;
        let mut time = seconds * 1000.;
        let whole = time.round();
        if whole / 1000. == seconds {
            time = whole;
        }
        while time / 1000. < seconds {
            time = time.next_up()
        }
        Some(ClockDeadline {
            millis: time.max(self.time),
            seconds,
            order,
        })
    }
    pub(super) fn advance(&mut self, millis: f64) -> Result<(), String> {
        if !(0.0..=3_600_000.).contains(&millis) {
            return Err("advance requires milliseconds between 0 and 3600000".into());
        }
        let end = self.time + millis;
        let delivery_limit = "mock delivery limit exceeded: more than 10000 replies and timer firings in one advance; advance in smaller steps or slow the every(…) timer";
        let mut remaining = 10_000_usize;
        loop {
            let due = self
                .pending
                .iter()
                .enumerate()
                .filter(|(_, p)| p.time <= end)
                .min_by(|a, b| a.1.time.total_cmp(&b.1.time).then(a.1.order.cmp(&b.1.order)))
                .map(|(i, p)| (i, p.time, p.order));
            let next = due.map_or(end, |(_, time, _)| time);
            let runtime = self.next_runtime_delivery();
            let next = runtime.as_ref().map_or(next, |deadline| deadline.millis.min(next));
            let before_order = due.filter(|&(_, time, _)| time == next).map(|(_, _, order)| order);
            let runtime_at_next = runtime.filter(|deadline| deadline.millis == next);
            let runtime_due = runtime_at_next
                .as_ref()
                .is_some_and(|deadline| before_order.is_none_or(|order| deadline.order < order));
            if runtime_due || next > self.time {
                self.time = next;
                let budget = AtomicUsize::new(remaining);
                let event = if let Some(deadline) = runtime_at_next {
                    Event::ClockLimited {
                        time: deadline.seconds,
                        limit: remaining,
                        before_order,
                        remaining: &budget,
                    }
                } else {
                    Event::Clock(next / 1000.)
                };
                self.runtime.step(&[event]).map_err(|error| match error {
                    loom_runtime::values::Error::Limit("clock deliveries") => delivery_limit.into(),
                    error => reason(error),
                })?;
                remaining = budget.load(Ordering::Relaxed);
                self.record()?;
                continue;
            }
            let Some((i, _, _)) = due else { return Ok(()) };
            remaining = remaining.checked_sub(1).ok_or(delivery_limit)?;
            let pending = self.pending.remove(i);
            if let (Some(journal), Some(call), Target::Handler(name)) =
                (&self.journal, &pending.call, &pending.target)
            {
                let args = pending.value.as_list().unwrap_or_default();
                let slots = self.runtime.state();
                journal.replied(self.runtime.values(), slots, call, name, args)
            }
            let args = if matches!(pending.target, Target::Handler(_)) {
                pending
                    .value
                    .as_list()
                    .unwrap_or_default()
                    .iter()
                    .collect::<Vec<_>>()
            } else {
                vec![&pending.value]
            };
            with_inputs(&args, |values| {
                let value = values
                    .first()
                    .copied()
                    .unwrap_or(loom_runtime::session::Input::Null);
                let event = match pending.target {
                    Target::Handler(ref name) => Event::Handler(name, values),
                    Target::Reply(request, branch, fail) => Event::Reply {
                        request,
                        branch,
                        answer: if fail { Err(value) } else { Ok(value) },
                    },
                    Target::Source(slot, generation) => Event::Source {
                        slot,
                        generation,
                        value,
                    },
                };
                self.runtime.step(&[event]).map_err(|e| error(self.doc, e))
            })?;
            self.record()?;
            self.updated()?;
        }
    }
    pub(super) fn focused(&self) -> Option<usize> {
        self.keyboard.as_ref()?.controls.focus.map(|i| i as usize)
    }
    pub(super) fn is_active(&self, index: usize) -> bool {
        self.active == Some(self.runtime.instances()[index].identity)
    }
    fn held_focus(&self) -> Option<(usize, InstanceId)> {
        let index = self.focused()?;
        Some((index, self.runtime.instances().get(index)?.identity))
    }
    fn controls(&mut self, event: ControlInput<'_>) -> Result<bool, String> {
        let previous = self.held_focus();
        let aimed = match event {
            ControlInput::Pick { instance, .. } => {
                let index = instance as usize;
                let node = self.runtime.instances().get(index);
                node.map(|node| (index, node.identity))
            }
            _ => previous,
        };
        let keyboard = self.keyboard.get_or_insert_with(Default::default);
        let page = &mut self.viewport.page;
        keyboard.page.sync(&self.runtime, page).map_err(reason)?;
        let before = self.runtime.revision();
        let changes = keyboard
            .page
            .step(
                &mut keyboard.controls,
                &mut keyboard.actions,
                &mut self.runtime,
                page,
                &[TimedInput {
                    time: self.time,
                    event,
                }],
                |_, local, _| {
                    let point = local.unwrap_or_default();
                    Tap {
                        local: point,
                        window: point,
                        modifiers: 0,
                    }
                },
                |_, _| None,
            )
            .map_err(reason)?;
        let handled = !changes.is_empty();
        let activates = |index| {
            changes.iter().any(|change| {
                matches!(change, Change::Activate { instance, .. } | Change::Pick { instance, .. }
                    if *instance as usize == index)
            })
        };
        let activated = if let Some((index, identity)) = aimed
            && activates(index)
        {
            self.active = Some(identity);
            Some(identity)
        } else {
            None
        };
        let instances = self.runtime.instances();
        keyboard.held = keyboard.controls.capture_instances(instances);
        if self.runtime.revision() != before {
            self.record()?;
            self.advance(0.)?
        }
        let current = self.held_focus();
        if current.map(|focus| focus.1) != previous.map(|focus| focus.1) {
            if let Some(keyboard) = &mut self.keyboard {
                keyboard.typing = None;
            }
            if activated.is_none() {
                self.active = current.map(|(_, id)| id);
            }
            for (focus, focused) in [(previous, false), (current, true)] {
                if let Some((at, identity)) = focus
                    && let Some(i) = self.follow(at, identity)
                    && self.runtime.instances().get(i).is_some_and(|instance| {
                        matches!(
                            LayoutKind::from_code(instance.kind),
                            Some(
                                LayoutKind::TextField
                                    | LayoutKind::SearchField
                                    | LayoutKind::TokenField
                                    | LayoutKind::CodeField
                                    | LayoutKind::KeyEntry
                            )
                        )
                    })
                    && self
                        .prop(i, PropKey::OnFocus)
                        .is_some_and(|p| p.action.is_some())
                {
                    self.activate(i, PropKey::OnFocus, &[Value::Bool(focused)])?
                }
            }
        }
        Ok(handled)
    }
    pub(super) fn pointer(
        &mut self,
        index: usize,
        id: &str,
        local: Option<loom_runtime::controls::Point>,
        menu: bool,
    ) -> Result<(), String> {
        self.sync_control_page()?;
        self.prepared_pointer(index, id, local, menu)
    }
    pub(super) fn prepared_pointer(
        &mut self,
        index: usize,
        id: &str,
        local: Option<loom_runtime::controls::Point>,
        menu: bool,
    ) -> Result<(), String> {
        use loom_runtime::controls::hit::HitWalk;
        let menu_action = if menu {
            let owner = self.ancestors(index).find_map(|i| {
                if self.flag(i, PropKey::Disabled) {
                    return None;
                }
                Some((i, self.prop(i, PropKey::OnMenu)?.action?))
            });
            // An explicit test menu remains available while its owner is busy, unlike a tap.
            let Some((owner, action)) = owner else {
                return Err(format!(
                    "cannot open the menu of #{id}: neither it nor a view around it has .onMenu {{ … }}"
                ));
            };
            Some((owner as u32, action))
        } else {
            None
        };
        let controls = self.keyboard.as_mut().ok_or("control page unavailable")?;
        let tap = controls
            .page
            .tap_at(index as u32, local)
            .ok_or("control page unavailable")?;
        let scene = controls.page.scene().ok_or("control page unavailable")?;
        let change = if let Some((instance, action)) = menu_action {
            let local = HitWalk::default()
                .local_point(&scene.tree, scene.root, instance, tap.window)
                .unwrap_or_default();
            Change::ContextMenu {
                instance,
                action,
                window: tap.window,
                local,
                segment: ChoiceInput::find(scene.choices, instance)
                    .and_then(|choice| self.viewport.menu_segment(choice, &scene.tree, local.x)),
            }
        } else {
            Change::Activate {
                instance: index as u32,
                local: Some(tap.local),
            }
        };
        let control = scene.targets[index].control;
        if !menu && !control.interactive() {
            return if control.disabled {
                Ok(())
            } else {
                Err(format!(
                    "cannot tap #{id}: it does not respond to taps; give it .onTap {{ … }}, or tap the Button, Toggle or other control itself{}",
                    self.duplicates(id)
                ))
            };
        }
        if !menu && control.can_activate() {
            self.active = Some(scene.targets[index].identity)
        }
        let changed = controls
            .actions
            .dispatch(&mut self.runtime, scene.targets, &[change], |_, _, _| tap)
            .map_err(|e| error(self.doc, e))?;
        if changed {
            self.record()?;
            self.advance(0.)?;
        }
        Ok(())
    }

    pub(super) fn settle_rows(&mut self) -> Result<(), String> {
        self.viewport.page.build_settled_rows();
        self.record()
    }
    fn sync_control_page(&mut self) -> Result<(), String> {
        let page = &mut self.keyboard.get_or_insert_with(Default::default).page;
        page.sync(&self.runtime, &mut self.viewport.page)
            .map_err(reason)
    }
    pub(super) fn drawn(&mut self) -> Result<Vec<Drawn>, String> {
        let page = &mut self.keyboard.get_or_insert_with(Default::default).page;
        page.sync(&self.runtime, &mut self.viewport.page)
            .map_err(reason)?;
        let drawn = |i| Drawn {
            frame: page.inspected_frame(i).unwrap_or_default(),
            interactive: page.answers(i),
        };
        let count = self.runtime.instances().len() as u32;
        Ok((0..count).map(drawn).collect())
    }
    pub(super) fn select(&mut self, i: usize, index: usize) -> Result<bool, String> {
        self.controls(ControlInput::Pick {
            instance: i as u32,
            index,
        })
    }

    pub(super) fn focus(&mut self, i: usize) -> Result<(), String> {
        self.controls(ControlInput::Focus(Some(i as u32)))
            .map(|_| ())
    }
    fn focused_field(&self) -> Option<(usize, LayoutKind)> {
        let index = self.focused()?;
        let kind = LayoutKind::from_code(self.runtime.instances().get(index)?.kind)?;
        kind.is_input().then_some((index, kind))
    }

    fn field_id(&self, index: usize) -> Option<String> {
        self.ancestors(index).find_map(|i| {
            let value = self.property(i, PropKey::Id)?;
            let id = value.as_str()?;
            (!id.is_empty()).then(|| id.to_owned())
        })
    }

    fn offers_handler(&mut self, name: &str, args: &[Input<'_>]) -> Result<bool, String> {
        let Some(h) = self.doc.handlers.iter().find(|h| &*h.name == name) else {
            return Ok(false);
        };
        let taken = if self.journal.is_some() {
            args.len()
        } else {
            h.parameters
        };
        self.runtime
            .step(&[Event::Handler(name, &args[..taken.min(args.len())])])
            .map_err(|e| error(self.doc, e))?;
        let passed = self.runtime.effects().iter().any(|effect| {
            matches!(
                effect,
                Effect::Action { function, .. }
                    if self
                        .doc
                        .functions
                        .get(*function as usize)
                        .is_some_and(|name| &**name == "ui.pass")
            )
        });
        self.record()?;
        self.advance(0.)?;
        Ok(!passed)
    }

    fn offers_key(
        &mut self,
        name: &str,
        field: Option<(usize, LayoutKind)>,
        send: bool,
        modifiers: &[Input<'_>],
    ) -> Result<bool, String> {
        if let Some((index, kind)) = field
            && matches!(
                kind,
                LayoutKind::TextField | LayoutKind::SearchField | LayoutKind::KeyEntry
            )
            && let Some(id) = self.field_id(index)
            && self.offers_handler(
                "fieldKey",
                &[
                    Input::Text(name),
                    Input::Text(&id),
                    Input::Bool(send),
                    Input::List(modifiers),
                ],
            )?
        {
            return Ok(true);
        }
        self.offers_handler(
            "key",
            &[
                Input::Text(name),
                Input::List(modifiers),
                Input::Bool(false),
            ],
        )
    }

    fn takes_shortcut(
        &mut self,
        chord: &KeyChord,
        field: Option<(usize, LayoutKind)>,
        modifiers: &[Input<'_>],
    ) -> Result<bool, String> {
        if chord.modifiers & CONTROL == 0 || chord.modifiers & (OPTION | COMMAND) != 0 {
            return Ok(false);
        }
        let name = chord.key.as_str();
        if name.len() != 1 || !name.as_bytes()[0].is_ascii_alphanumeric() {
            return Ok(false);
        }
        if field.is_some() && matches!(name, "a" | "c" | "x" | "z") {
            return Ok(false);
        }
        let alias = (chord.modifiers & SHIFT == 0).then(|| match name {
            "f" => Some("search".to_owned()),
            s if "rt0123456789".contains(s) => Some(format!("cmd{}", s.to_ascii_uppercase())),
            _ => None,
        });
        for candidate in alias.flatten().as_deref().into_iter().chain([name]) {
            if self.offers_key(candidate, field, false, modifiers)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn field_rows(text: &str, width: f64) -> Rows {
        let mut rows = Rows::default();
        let mut byte = 0;
        let mut unit = 0;
        for (end, _) in super::viewport::rows(text, width) {
            let line = &text[byte..end];
            let start = unit;
            let mut letters = Vec::new();
            for (i, ch) in loom_strings::characters(line.trim_end_matches('\n')).enumerate() {
                let from = unit;
                unit += ch.encode_utf16().count();
                letters.push(Letter {
                    start: from,
                    end: unit,
                    leading: i as f64,
                    trailing: (i + 1) as f64,
                    rtl: false,
                });
            }
            rows.rows.push(Row {
                units: start..unit,
                y: rows.rows.len() as f64,
                height: 1.,
                places: CaretPlaces::new(&letters, false, false),
                ..Default::default()
            });
            unit += usize::from(line.ends_with('\n'));
            byte = end;
        }
        rows
    }

    fn traverse(&mut self, forward: bool) -> Result<(), String> {
        self.controls(ControlInput::Traverse { forward })?;
        if let Some((index, LayoutKind::TextField | LayoutKind::SearchField)) = self.focused_field()
        {
            let text = self.text(index);
            let identity = self.runtime.instances()[index].identity;
            let keyboard = self.keyboard.get_or_insert_with(Default::default);
            let edit = &mut keyboard.field_editor(identity, &text).editor.edit;
            edit.select(0, edit.length());
        }
        Ok(())
    }

    fn edit_field_key(
        &mut self,
        index: usize,
        kind: LayoutKind,
        chord: &KeyChord,
    ) -> Result<bool, String> {
        let key = input_keys::navigation(chord.code).unwrap_or(&chord.key);
        if self.flag(index, PropKey::Disabled) {
            self.controls(ControlInput::Focus(None))?;
            return Ok(true);
        }
        if key == "space" {
            return Ok(true);
        }
        if key == "escape" {
            if kind == LayoutKind::SearchField && !self.text(index).is_empty() {
                self.enter(index, PropKey::Text, Value::string(""))?;
            }
            self.controls(ControlInput::Focus(None))?;
            return Ok(true);
        }
        let horizontal = matches!(key, "left" | "right" | "delete" | "forwardDelete");
        let ctrl = chord.modifiers & CONTROL != 0;
        let edge = horizontal && ctrl && chord.modifiers & COMMAND != 0;
        let system = if edge { System::Mac } else { Keyboard::SYSTEM };
        let mut flags = chord.modifiers & SHIFT;
        if matches!(key, "a" | "c" | "x" | "z") || edge || ctrl && !horizontal {
            flags |= COMMAND;
        } else if horizontal && ctrl || chord.modifiers & OPTION != 0 {
            flags |= OPTION;
        }
        let letter = Some(key);
        let Some(command) = input_keys::editor_command(system, chord.code, letter, flags) else {
            return Ok(false);
        };
        let number = |key| {
            self.property(index, key)
                .and_then(|v| v.as_finite_double())
                .unwrap_or(0.)
        };
        let field = FieldActions {
            plain: kind == LayoutKind::TextField,
            line_limit: number(PropKey::LineLimit) as i64,
            secure: self.flag(index, PropKey::Secure),
            secret: self
                .property(index, PropKey::SecretField)
                .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty())),
            ..Default::default()
        };
        if command == "insertNewline:" && (flags & (SHIFT | OPTION) == 0 || !field.takes_lines()) {
            return Ok(false);
        }
        if (field.secure || field.secret) && matches!(key, "c" | "x") {
            return Ok(true);
        }
        let limit = number(PropKey::Limit) as usize;
        let text = self.text(index);
        let identity = self.runtime.instances()[index].identity;
        let keyboard = self.keyboard.get_or_insert_with(Default::default);
        let rows = if edge || matches!(key, "home" | "end" | "up" | "down") {
            let width = keyboard
                .page
                .inspected_frame(index as u32)
                .filter(|_| field.takes_lines())
                .map_or(f64::INFINITY, |frame| frame.width);
            Self::field_rows(&text, width)
        } else {
            Rows::default()
        };
        let typing = keyboard.field_editor(identity, &text);
        typing.editor.edit.multiline = field.takes_lines();
        typing.editor.edit.limit = limit;
        let rules = Segmented {
            clusters: |text| {
                loom_strings::characters(text)
                    .scan(0, |end, c| {
                        *end += c.len();
                        Some(*end)
                    })
                    .collect()
            },
            words: |_| vec![],
        };
        let key = Typed::Key {
            code: chord.code,
            letter,
            flags,
        };
        let result = typing
            .apply(&rules, &rows, system, key)
            .map_err(|e| format!("{e:?}"))?;
        let updated = typing.editor.edit.text();
        if updated != text {
            let value = Value::string(updated);
            self.enter(index, PropKey::Text, value)?;
        }
        Ok(result.handled)
    }

    pub(super) fn key(&mut self, key: &str) -> Result<(), String> {
        let chord = KeyChord::parse(key).ok_or_else(|| format!("unsupported key {key}"))?;
        let modifiers = input_keys::modifier_names(chord.modifiers)
            .map(Input::Text)
            .collect::<Vec<_>>();
        let field = self.focused_field();
        let owner = self.held_focus().map(|(_, id)| id);
        if self.takes_shortcut(&chord, field, &modifiers)? {
            return Ok(());
        }
        let nav = input_keys::navigation(chord.code);
        if let Some((index, kind)) = field {
            if matches!(
                kind,
                LayoutKind::TextField | LayoutKind::SearchField | LayoutKind::KeyEntry
            ) && self.doc.handlers.iter().any(|h| &*h.name == "fieldKey")
                && let Some(field_key) = if chord.code == 48 {
                    Some("tab")
                } else {
                    nav.filter(|&name| name != "space")
                }
                && self.field_id(index).is_some()
            {
                let send = matches!(chord.code, 36 | 76)
                    && (chord.modifiers & (SHIFT | OPTION) == 0 || chord.modifiers & CONTROL != 0);
                if self.offers_key(field_key, field, send, &modifiers)? {
                    return Ok(());
                }
            }
            if chord.code == 48 {
                if kind == LayoutKind::CodeField {
                    return Ok(());
                }
                return self.traverse(chord.modifiers & SHIFT == 0);
            }
            if matches!(kind, LayoutKind::TextField | LayoutKind::SearchField) {
                let Some((index, identity)) = self.held_focus() else {
                    return Ok(());
                };
                if Some(identity) != owner || self.edit_field_key(index, kind, &chord)? {
                    return Ok(());
                }
            }
            let Some(name) = nav else {
                return Ok(());
            };
            return self.controls(ControlInput::Key(name)).map(|_| ());
        }
        if chord.code == 48 {
            if self.doc.functions.iter().any(|f| &**f == "ui.pass")
                && self.offers_handler(
                    "key",
                    &[Input::Text("tab"), Input::List(&modifiers), Input::Bool(false)],
                )?
            {
                return Ok(());
            }
            return self.traverse(chord.modifiers & SHIFT == 0);
        }
        let Some(name) = nav else {
            return Ok(());
        };
        if self.focused().is_some() && self.controls(ControlInput::Key(name))? {
            return Ok(());
        }
        let _ = self.offers_handler(
            "key",
            &[Input::Text(name), Input::List(&modifiers), Input::Bool(false)],
        )?;
        Ok(())
    }

    pub(super) fn updated(&mut self) -> Result<(), String> {
        match self.observer.clone() {
            Some(observer) => observer(self),
            None => Ok(()),
        }
    }

    pub fn step(&mut self, events: &[Event<'_>]) -> Result<(), String> {
        self.runtime.step(events).map_err(|e| error(self.doc, e))?;
        self.record()?;
        self.advance(0.)
    }
    pub fn set(&mut self, fields: &BTreeMap<String, Value>) -> Result<(), String> {
        if fields.is_empty() {
            return Err("set needs at least one state slot".into());
        }
        let slots = fields
            .keys()
            .map(|k| slot(self.doc, k))
            .collect::<Result<Vec<_>, _>>()?;
        with_inputs(&fields.values().collect::<Vec<_>>(), |values| {
            let updates = slots
                .into_iter()
                .zip(values)
                .map(|(s, v)| Event::Set(s, *v))
                .collect::<Vec<_>>();
            if updates.len() == 1 {
                self.runtime
                    .step(&updates)
                    .map_err(|e| error(self.doc, e))?;
            } else {
                let result: Result<(), String> = (|| {
                    self.runtime
                        .project_changes(&[])
                        .map_err(|e| error(self.doc, e))?;
                    for update in updates {
                        self.runtime
                            .step(&[update])
                            .map_err(|e| error(self.doc, e))?;
                        self.collect()?;
                    }
                    self.runtime
                        .finish_project_changes()
                        .map_err(|e| error(self.doc, e))
                })();
                if let Err(error) = result {
                    self.runtime.cancel_project_changes();
                    return Err(error);
                }
            }
            self.collect()?;
            self.layout()?;
            self.settled = true;
            self.settle()?;
            self.advance(0.)
        })
    }

    pub fn prop(&self, index: usize, key: PropKey) -> Option<&EvaluatedProperty> {
        self.runtime
            .instances()
            .get(index)?
            .properties
            .slice(self.runtime.properties())?
            .iter()
            .rev()
            .find(|p| p.key == key as u16)
    }
    pub fn fonts(&self, index: usize) -> impl Iterator<Item = (PropKey, Value)> + '_ {
        const KEYS: [PropKey; 8] = [
            PropKey::Font,
            PropKey::FontSize,
            PropKey::FontWeight,
            PropKey::FontDesign,
            PropKey::Monospaced,
            PropKey::FontFeatures,
            PropKey::LineHeight,
            PropKey::LineHeightPoints,
        ];
        self.runtime.instances()[index]
            .properties
            .slice(self.runtime.properties())
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let key = KEYS.into_iter().find(|k| *k as u16 == p.key)?;
                Some((key, export(self.runtime.values(), p.value).ok()?))
            })
    }
    pub fn property(&self, index: usize, key: PropKey) -> Option<Value> {
        export(self.runtime.values(), self.prop(index, key)?.value).ok()
    }
    pub fn index(&self, id: &str) -> Option<usize> {
        let mut lookup = self.lookup.borrow_mut();
        lookup.update(self);
        lookup.named(self, id)
    }
    pub(super) fn duplicates(&self, id: &str) -> String {
        let mut lookup = self.lookup.borrow_mut();
        lookup.update(self);
        lookup.duplicates(self, id)
    }
    pub fn text(&self, index: usize) -> String {
        self.viewport
            .page
            .content(&self.runtime, index as u32)
            .map(|(text, _)| text)
            .unwrap_or_default()
    }
    pub fn parent(&self, index: usize) -> Option<usize> {
        self.runtime.instances()[index].parent.map(|i| i as usize)
    }
    pub(super) fn reorder(&self, i: usize) -> Option<(usize, u32)> {
        let (owner, row) = self.reorderable_row(i)?;
        Some((owner, self.runtime.instances()[row].row_index?))
    }
    fn reorderable_row(&self, i: usize) -> Option<(usize, usize)> {
        let instances = self.runtime.instances();
        let mut row = i;
        while let Some(parent) = instances[row].parent {
            let parent = parent as usize;
            if reorder::row_group(instances[row].kind, instances[parent].kind)
                && self
                    .prop(parent, PropKey::OnMove)
                    .is_some_and(|p| p.action.is_some())
            {
                return Some((parent, row));
            }
            row = parent;
        }
        None
    }
    fn is_movable_element(&self, e: u32) -> bool {
        let page = &self.viewport.page;
        let tree = &page.layout.tree;
        if page
            .instance(e)
            .is_some_and(|inst| self.flag(inst as usize, PropKey::MoveDisabled))
        {
            return false;
        }
        tree.children(e).iter().all(|&child| {
            if reorder::descends(tree.n(child).kind) {
                self.is_movable_element(child)
            } else {
                !page
                    .instance(child)
                    .is_some_and(|inst| self.flag(inst as usize, PropKey::MoveDisabled))
            }
        })
    }
    fn movable_range(&self, owner: usize, from: usize) -> Option<std::ops::RangeInclusive<usize>> {
        let e = self.viewport.page.element(owner)?;
        let tree = &self.viewport.page.layout.tree;
        let lazy = tree.is_lazy(e).then(|| tree.rows(e));
        let rows = lazy.map_or(tree.children(e), |rows| &rows.elements);
        let headers = lazy.map(|rows| rows.headers.as_slice());
        reorder::movable_range(from, rows.len(), usize::MAX, headers, |index| {
            let row = rows.get(index).copied().filter(|&row| row != NIL)?;
            Some(self.is_movable_element(row))
        })
    }
    pub(super) fn move_row(&mut self, i: usize, id: &str, index: i64) -> Result<(), String> {
        if self.ancestors(i).any(|p| self.flag(p, PropKey::Busy)) {
            return Err(format!("cannot move #{id}: it is busy"));
        }
        let Some((owner, row)) = self.reorderable_row(i) else {
            return Err(format!(
                "cannot move #{id}: neither it nor a row around it is in a loop with .onMove {{ … }}"
            ));
        };
        let Some(from) = self.runtime.instances()[row].row_index else {
            return Err(format!(
                "cannot move #{id}: its row is not realised; scroll(…) to it first"
            ));
        };
        let Some(range) = self.movable_range(owner, from as usize) else {
            return Err(format!(
                "cannot move #{id}: its row cannot move (.moveDisabled)"
            ));
        };
        if !usize::try_from(index).is_ok_and(|target| range.contains(&target)) {
            return Err(format!(
                "cannot move #{id}: index {index} is outside {}…{}, where its row can move",
                range.start(),
                range.end()
            ));
        }
        if index == from as i64 {
            return Ok(());
        }
        self.step(&[Event::Move {
            instance: owner as u32,
            from,
            to: index as u32,
        }])
    }
    pub(super) fn control_value(&self, i: usize) -> Value {
        self.property(i, PropKey::Binding)
            .or_else(|| self.property(i, PropKey::Value))
            .unwrap_or_default()
    }
    pub fn flag(&self, index: usize, key: PropKey) -> bool {
        self.prop(index, key)
            .is_some_and(|p| self.runtime.values().truth(p.value).unwrap_or(false))
    }
    pub fn hidden(&self, index: usize) -> bool {
        self.flag(index, PropKey::Hidden)
            || self
                .prop(index, PropKey::Opacity)
                .and_then(|prop| self.runtime.values().double(prop.value))
                .is_some_and(|v| v <= 0.)
    }
    pub fn ancestors(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(index), |i| self.parent(*i))
    }
    pub(super) fn transformed_reach(
        &mut self,
        index: usize,
    ) -> Result<Option<super::drive::Reach>, String> {
        let page = &self.viewport.page;
        if !self.ancestors(index).any(|i| {
            page.element(i)
                .is_some_and(|e| page.pose(e) != Default::default())
                || self.prop(i, PropKey::Transform).is_some()
        }) {
            return Ok(None);
        }
        self.sync_control_page()?;
        Ok(self.inspected_reach(index))
    }
    fn inspected_reach(&self, index: usize) -> Option<super::drive::Reach> {
        self.keyboard.as_ref().map(|controls| {
            super::drive::drawn_reach(
                self,
                index,
                |i| controls.page.inspected_frame(i as u32).unwrap_or_default(),
                |_| {},
            )
        })
    }
    pub(super) fn drive_hit(&mut self, index: usize) -> Option<usize> {
        let visible = self.inspected_reach(index)?.visible?;
        let point = Point {
            x: visible.x + visible.width / 2.,
            y: visible.y + visible.height / 2.,
        };
        let scene = self.keyboard.as_mut()?.page.scene()?;
        let hit = HitWalk::default().first(&scene.tree, scene.root, point, |hit| {
            let target = &scene.targets[hit.instance as usize];
            hit.instance as usize == index
                || match target.control.kind {
                    ControlKind::Field => !target.is_shut_field,
                    _ => target.is_picker || target.control.interactive(),
                }
        })?;
        Some(hit.instance as usize)
    }
    fn element(&mut self, id: &str) -> Result<Value, String> {
        let Some(i) = self.index(id) else {
            return Ok(object([
                ("exists", Value::Bool(false)),
                ("visible", Value::Bool(false)),
            ]));
        };
        let (frame, intersects) = self.viewport.bounds(i);
        let visible = self
            .transformed_reach(i)?
            .map_or(intersects, |reach| reach.visible.is_some())
            && !self.ancestors(i).any(|n| self.hidden(n));
        let shown_text = |index| {
            if self.flag(index, PropKey::Hidden) {
                String::new()
            } else {
                self.text(index)
            }
        };
        let mut text = shown_text(i);
        if text.is_empty() {
            self.lookup.borrow().visit(self, i, |n| {
                let child = shown_text(n);
                if !child.is_empty() {
                    if !text.is_empty() {
                        text.push(' ')
                    }
                    text.push_str(&child);
                }
            });
        }
        Ok(object([
            ("exists", Value::Bool(true)),
            ("visible", Value::Bool(visible)),
            ("disabled", Value::Bool(self.flag(i, PropKey::Disabled))),
            ("text", Value::string(&text)),
            ("frame", super::viewport::record(frame)),
            ("scrollOffset", Value::Double(self.viewport.position(i))),
        ]))
    }
}

pub(super) struct ScreenResolver<'a, 'b>(pub(super) std::cell::RefCell<&'a mut Screen<'b>>);

impl Resolver for ScreenResolver<'_, '_> {
    fn localize(
        &self,
        code: Vec<Instr>,
        _: fn(Vec<Instr>) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let screen = self.0.borrow();
        let environment = Environment::new(&screen.strings, &[])
            .map_err(reason)?
            .with_translations(screen.translations.clone());
        super::values::compute_in(code, environment)
    }
    fn document_function(&self, name: &str) -> bool {
        self.0.borrow().function(name).is_some()
    }
    fn resolve(&self, name: &str, args: &[Value]) -> Result<Value, String> {
        self.0.borrow_mut().resolve(name, args)
    }
}

impl Screen<'_> {
    fn function(&self, name: &str) -> Option<loom_compiler::DocumentFunction> {
        self.functions.get(name).copied().or_else(|| {
            if name.chars().all(letter_has_one_spelling) {
                return None;
            }
            self.functions
                .iter()
                .find_map(|(key, function)| loom_strings::equal(key, name).then_some(*function))
        })
    }

    fn invoke(&mut self, name: &str, args: &[Value]) -> Result<Value, String> {
        use loom_compiler::DocumentFunction as Function;
        match self.function(name) {
            Some(Function::Pure { index, arity }) => {
                if args.len() != arity {
                    let plural = if arity == 1 { "" } else { "s" };
                    return Err(format!(
                        "{name} takes {arity} argument{plural}, the test passes {}",
                        args.len()
                    ));
                }
                let value = with_inputs(&args.iter().collect::<Vec<_>>(), |a| {
                    self.runtime
                        .evaluate(loom_runtime::model::ExprId(index as u32), a, |values, v| {
                            Ok(export(values, v))
                        })
                        .map_err(|e| {
                            format!("{name} could not run in this test: {}", error(self.doc, e))
                        })?
                })?;
                self.mocks.take(&mut self.calls)?;
                Ok(value)
            }
            Some(Function::Action { asynchronous: true }) => Err(format!(
                "{name} is an async func, and a test expression calls only pure functions; mock its library calls in the mock file, run the on handler that awaits it with handle(…), advance(ms), then expect the state it sets"
            )),
            Some(Function::Action {
                asynchronous: false,
            }) => Err(format!(
                "{name} is an action function (it assigns state, emits or calls actions), and a test expression calls only pure functions; run it through its on handler with handle(…) and expect the state it sets, or move the value it computes into a pure func"
            )),
            Some(Function::HigherOrder) => Err(format!(
                "{name} takes a function argument, which a test expression cannot hold; test the pure function that calls it"
            )),
            None => match name {
                _ if self.doc.handlers.iter().any(|h| &*h.name == name) => Err(format!(
                    "{name} is an on handler, and a test expression calls only pure functions; run it with handle(\"{name}\", args: […]) and expect the state it sets"
                )),
                _ if name.contains('.') => Err(format!(
                    "{name} is a library function, and a test expression calls only the document's pure functions; mock it under \"libraries\" in the mock file and call the document function that uses it"
                )),
                _ => Err(format!(
                    "unknown function {name} in a test: the document has no func {name}. {ALLOWED}"
                )),
            },
        }
    }

    fn resolve(&mut self, name: &str, args: &[Value]) -> Result<Value, String> {
        match name {
            "element" | "state" => {
                if args.len() != 1 {
                    return Err(format!("{name} expects 1 positional arguments"));
                }
                let id = args[0]
                    .as_str()
                    .ok_or_else(|| format!("{name} argument 1 must be a string"))?;
                if name == "element" {
                    return self.element(id);
                }
                export(
                    self.runtime.values(),
                    self.runtime.state()[slot(self.doc, id)?.0 as usize],
                )
            }
            "call" => {
                let Some(function) = args
                    .first()
                    .and_then(Value::as_str)
                    .filter(|_| args.len() <= 2)
                else {
                    return Err("call takes a function name and a list of arguments: call(\"statusText\", [[\"count\": 3]])".into());
                };
                let values = if args.len() == 1 {
                    &[][..]
                } else {
                    args[1].as_list().ok_or_else(||format!("the arguments of call(\"{function}\", …) must be a list: call(\"{function}\", [first, second])"))?
                };
                self.invoke(function, values)
            }
            "imageSize" if self.function(name).is_none() => Builtin::ImageSize
                .check_count(name, args.len())
                .map(|()| Value::Null),
            _ => self.invoke(name, args),
        }
    }
}
