use crate::document::Document;
use crate::model::{SlotId, StringId, Trust, Value};
use crate::session::Input;
use crate::values::{Arena, Error, Result, Values};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pure,
    Action,
    Source,
    Async,
}

#[derive(Clone, Copy, Debug)]
pub struct Reply<'a> {
    pub arguments: &'a [Input<'a>],
    pub value: Input<'a>,
}

#[derive(Clone, Copy, Debug)]
pub struct NamedBinding<'name, 'a> {
    pub name: &'name str,
    pub kind: Kind,
    pub access: Trust,
    pub min_arguments: u8,
    pub max_arguments: u8,
    pub replies: &'a [Reply<'a>],
}

pub type Binding<'a> = NamedBinding<'a, 'a>;

#[derive(Clone, Copy)]
pub struct TextQuery<'a> {
    pub name: &'a str,
    pub text: Value,
    pub font: Value,
    pub max_width: f64,
    pub line_limit: i64,
    pub values: Values<'a>,
}

pub enum TextFacts {
    Size([f64; 2], i64),
    Rows(Vec<TextRow>),
    Clusters(Vec<TextCluster>),
    Frames(Vec<TextFrame>),
    Font(TextFont),
}

pub struct TextFrame {
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub is_right_to_left: bool,
}

pub struct TextFont {
    pub ascent: f64,
    pub descent: f64,
    pub cap_height: f64,
    pub x_height: f64,
}

pub struct TextRow {
    pub text: String,
    pub width: f64,
    pub baseline: f64,
    pub ink: Option<[f64; 4]>,
}

pub struct TextCluster {
    pub text: String,
    pub index: Option<usize>,
    pub line: usize,
    pub edges: [f64; 2],
    pub is_backwards: bool,
    pub top: f64,
    pub baseline: f64,
    pub ascent: f64,
    pub descent: f64,
    pub font: String,
    pub size: f64,
    pub glyphs: usize,
    pub glyph_index: usize,
}

pub type TextQueries = fn(&TextQuery<'_>) -> Option<TextFacts>;
pub type DrawsSymbol = fn(name: &str, is_dark: bool) -> bool;
pub type TextStyles = std::collections::BTreeMap<String, (f64, String)>;

pub trait PureHost: Sync {
    fn image_size(&self, _name: &str) -> Option<[f64; 2]> {
        None
    }

    fn text_size(&self, _text: &str, _max_width: f64, _line_limit: i64) -> Option<([f64; 2], i64)> {
        None
    }

    fn text_rows(&self, _text: &str, _max_width: f64) -> Option<Vec<usize>> {
        None
    }

    fn text_facts(&self, _: &TextQuery<'_>) -> Option<TextFacts> {
        None
    }

    #[cfg(feature = "probe")]
    fn observe_call(&self, _name: &str, _values: Values<'_>, _args: &[Value]) -> Result<()> {
        Ok(())
    }

    fn reply(&self, name: &str, values: Values<'_>, args: &[Value]) -> Result<Option<Input<'_>>>;
}

pub trait SourceHost: Sync {
    fn initial(&self, name: &str, values: Values<'_>, args: &[Value]) -> Result<Option<Input<'_>>>;
}

pub struct LibraryCall<'a, 'doc> {
    constants: &'a crate::binary::Constants<'doc>,
    arena: &'a mut Arena,
    answer: Option<Value>,
}

impl<'a, 'doc> LibraryCall<'a, 'doc> {
    pub(crate) fn new(
        constants: &'a crate::binary::Constants<'doc>,
        arena: &'a mut Arena,
    ) -> Self {
        Self {
            constants,
            arena,
            answer: None,
        }
    }

    pub(crate) fn taken(self) -> Option<Value> {
        self.answer
    }

    pub fn values(&self) -> Values<'_> {
        Values {
            constants: self.constants,
            arena: self.arena,
        }
    }

    pub fn answer(&mut self, input: Input<'_>) -> Result<()> {
        if self.answer.is_some() {
            return Err(Error::InvalidReference);
        }
        self.answer = Some(input.value(self.constants, self.arena)?);
        Ok(())
    }
}

pub(crate) fn library_answer(
    host: &dyn LibraryHost,
    name: &str,
    args: &[Value],
    constants: &crate::binary::Constants<'_>,
    arena: &mut Arena,
) -> Result<Option<Value>> {
    let mut call = LibraryCall {
        constants,
        arena,
        answer: None,
    };
    host.resolve(name, args, &mut call)?;
    Ok(call.answer)
}

pub enum SceneEvent {
    Collision(String, String, f64),
    Sensor(String, String),
    Arrive(String),
    Settled,
}

pub trait SceneHost: LibraryHost + std::any::Any {
    fn take_events(&self) -> Vec<SceneEvent> { Vec::new() }
    fn wants_frame(&self, _ticks: bool, _fixed: bool) -> bool { true }
    fn time(&self) -> f64 { 0. }
    fn listener(&self) -> Option<([[f32; 3]; 3], bool)> { None }
    fn sound_position(&self, _identity: u64) -> Option<[f32; 3]> { None }
    fn take_host_tick(&self) -> Option<f64> { None }
    fn host_fixed(&self, _now: f64) -> Option<f64> { None }
    fn pointer(&self, _point: [f64; 2], _phase: u32) -> Option<(String, [f64; 3])> { None }
    fn action(&self, _name: &str, _args: &[Value], _values: Values<'_>) {}
    fn advance(
        &self,
        now: f64,
        fixed_tick: Option<&mut dyn FnMut(f64) -> Result<()>>,
    ) -> Result<Option<f64>>;
}

pub trait LibraryHost: Send + Sync {
    fn allows_missing_actions(&self) -> bool { false }
    fn prepare_row(&self, _node: u32, _row: u64, _key: Value, _item: Value, _values: Values<'_>) -> Result<()> { Ok(()) }
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()>;
    fn builtin(&self, _: u8, _: &[Value], _: &mut LibraryCall<'_, '_>) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Resolved<'a> {
    kind: Kind,
    access: Trust,
    min_arguments: u8,
    max_arguments: u8,
    pub(crate) replies: &'a [Reply<'a>],
    standard: bool,
}

fn physics_query(name: &str) -> bool {
    matches!(
        name,
        "p2d.camera" | "p2d.objects" | "p2d.path" | "p2d.time" | "p2d.tile" | "p2d.controller" | "p2d.body" | "p2d.raycast" | "p2d.pointQuery" | "p2d.regionQuery" | "p2d.shapeCast" | "p2d.boxCast"
    )
}

fn standard(name: &str) -> Option<Resolved<'static>> {
    const SIGNATURES: &[(&str, Kind, u8, u8)] = &[
        ("scroll.to", Kind::Action, 1, 4),
        ("scroll.by", Kind::Action, 2, 3),
        ("scroll.toOffset", Kind::Action, 2, 3),
        ("scroll.reveal", Kind::Action, 1, 3),
        ("p2d.setTile", Kind::Action, 3, 4),
        ("p2d.play", Kind::Action, 2, 3),
        ("p2d.cameraShake", Kind::Action, 0, 1),
        ("p2d.push", Kind::Action, 3, 3),
        ("p2d.velocity", Kind::Action, 3, 3),
        ("p2d.spin", Kind::Action, 2, 2),
        ("p2d.place", Kind::Action, 3, 4),
        ("p2d.gravity", Kind::Action, 2, 2),
        ("p2d.wake", Kind::Action, 0, 0),
        ("p2d.glide", Kind::Action, 4, 4),
        ("p2d.steer", Kind::Action, 4, 5),
        ("p2d.jump", Kind::Action, 1, 3),
        ("p2d.toss", Kind::Action, 1, 1),
        ("p2d.shake", Kind::Action, 0, 1),
        ("p2d.burst", Kind::Action, 2, 6),
        ("p2d.confetti", Kind::Action, 0, 2),
        ("p2d.reset", Kind::Action, 0, 0),
        ("p2d.motor", Kind::Action, 2, 2),
        ("p2d.force", Kind::Action, 3, 5),
        ("p2d.torque", Kind::Action, 2, 2),
        ("p2d.input", Kind::Action, 2, 4),
        ("time.cancelAwaits", Kind::Action, 0, 0),
        ("format.bytes", Kind::Pure, 1, 1),
        ("format.duration", Kind::Pure, 1, 1),
        ("format.number", Kind::Pure, 1, 1),
        ("format.dateTime", Kind::Pure, 1, 1),
        ("format.time", Kind::Pure, 1, 1),
        ("format.double", Kind::Pure, 1, 1),
        ("text.withoutEmoji", Kind::Pure, 1, 1),
        ("text.glyphCount", Kind::Pure, 1, 1),
        ("text.rightToLeft", Kind::Pure, 1, 1),
        ("text.trimCharacters", Kind::Pure, 1, 1),
        ("text.double", Kind::Pure, 1, 1),
        ("text.digits", Kind::Pure, 1, 1),
        ("text.number", Kind::Pure, 1, 1),
        ("format.percent", Kind::Pure, 1, 2),
        ("format.languageName", Kind::Pure, 1, 2),
        ("format.regionName", Kind::Pure, 1, 2),
        ("format.scriptName", Kind::Pure, 1, 2),
        ("time.dateParts", Kind::Pure, 1, 2),
        ("text.drawingSize", Kind::Pure, 1, 2),
        ("format.currency", Kind::Pure, 2, 3),
        ("text.find", Kind::Pure, 2, 2),
        ("text.measure", Kind::Pure, 1, 4),
        ("text.size", Kind::Pure, 1, 4),
        ("text.replacing", Kind::Pure, 3, 3),
        ("motion.ease", Kind::Pure, 2, 2),
        ("motion.springRemaining", Kind::Pure, 3, 3),
        ("motion.springImpulse", Kind::Pure, 3, 3),
        ("motion.springSettle", Kind::Pure, 4, 6),
        ("motion.springSamples", Kind::Pure, 6, 6),
        ("time.dayStart", Kind::Pure, 3, 3),
        ("time.tzOffset", Kind::Pure, 0, 1),
    ];
    let &(_, kind, min_arguments, max_arguments) =
        SIGNATURES.iter().find(|entry| entry.0 == name)?;
    Some(Resolved {
        kind,
        access: Trust::Untrusted,
        min_arguments,
        max_arguments,
        replies: &[],
        standard: true,
    })
}

pub(crate) fn scroll_arity(name: &str) -> Option<(u8, u8)> {
    if !name.starts_with("scroll.") {
        return None;
    }
    let binding = standard(name)?;
    (binding.kind == Kind::Action).then_some((binding.min_arguments, binding.max_arguments))
}

pub(crate) type GameLink = std::sync::Arc<std::sync::Mutex<crate::display::GameQueries>>;
#[derive(Clone)]
pub(crate) enum SceneLink {
    Opening(u64, std::sync::Arc<dyn SceneHost>),
    Mounted(Vec<(u64, std::sync::Weak<dyn SceneHost>)>),
}

pub(crate) struct Hosts<'a> {
    pub(super) element_limit: usize,
    pub(super) leased_lists: Vec<u32>,
    pub(crate) game_queries: Option<GameLink>,
    pub(crate) scene_keys: std::sync::OnceLock<std::sync::Mutex<[crate::controls::held_keys::HeldKeys; 2]>>,
    scene: std::sync::OnceLock<std::sync::Mutex<SceneLink>>,
    functions: Vec<std::ops::Range<usize>>,
    overloads: Vec<Resolved<'a>>,
    pub(crate) environment: Option<Box<crate::environment::Environment<'a>>>,
}

impl<'a> Hosts<'a> {
    pub(crate) fn has_physics_call(&self, name: &str) -> bool {
        self.game_queries.is_some() && name.starts_with("p2d.") && (physics_query(name) || standard(name).is_some())
    }

    pub(crate) fn deadline(&self, start: f64, seconds: f64) -> f64 {
        if self.environment.as_deref().is_some_and(|e| e.millisecond_clock) {
            let milliseconds = |seconds: f64| {
                let scaled = seconds * 1000.0;
                let whole = scaled.round();
                if whole / 1000.0 == seconds { whole } else { scaled }
            };
            (milliseconds(start) + milliseconds(seconds)) / 1000.0
        } else {
            start + seconds
        }
    }

    pub(crate) fn resolve(
        document: &Document<'a>,
        bindings: &[NamedBinding<'_, 'a>],
    ) -> Result<Self> {
        let mut names = std::collections::HashMap::<&str, Vec<NamedBinding<'_, 'a>>>::new();
        for &binding in bindings {
            let group = names.entry(binding.name).or_default();
            if binding.min_arguments > binding.max_arguments
                || binding.max_arguments > 16
                || group.iter().any(|other| other.kind == binding.kind)
            {
                return Err(Error::InvalidReference);
            }
            group.push(binding);
        }
        let mut functions = Vec::with_capacity(document.functions.len());
        let mut overloads = Vec::new();
        let mut game_queries = crate::display::GameQueries::needed(document).then(GameLink::default);
        for &id in &document.functions {
            let start = overloads.len();
            let name = document
                .constants
                .string(id)
                .ok_or(Error::InvalidReference)?;
            if name.starts_with("p2d.") {
                game_queries.get_or_insert_with(GameLink::default);
            }
            if let Some(group) = names.get(name) {
                overloads.extend(group.iter().map(|&binding| Resolved {
                    kind: binding.kind,
                    access: binding.access,
                    min_arguments: binding.min_arguments,
                    max_arguments: binding.max_arguments,
                    replies: binding.replies,
                    standard: false,
                }));
            } else if let Some(builtin) = standard(name) {
                overloads.push(builtin);
            }
            functions.push(start..overloads.len());
        }
        Ok(Self {
            element_limit: crate::environment::Environment::MAX_ELEMENTS,
            leased_lists: Vec::new(),
            functions,
            overloads,
            game_queries,
            scene_keys: Default::default(),
            scene: Default::default(),
            environment: None,
        })
    }

    pub(crate) fn is_standard_pure_math(&self, doc: &Document<'_>, fn_idx: u32) -> bool {
        let Some(range) = self.functions.get(fn_idx as usize) else {
            return false;
        };
        let entries = &self.overloads[range.clone()];
        let standard_pure = entries.iter().any(|f| f.kind == Kind::Pure && f.standard)
            && !entries.iter().any(|f| f.kind == Kind::Pure && !f.standard);
        if !standard_pure {
            return false;
        }
        doc.functions
            .get(fn_idx as usize)
            .and_then(|&id| doc.constants.string(id))
            .is_some_and(|name| {
                matches!(
                    name,
                    "motion.ease"
                        | "motion.springRemaining"
                        | "motion.springImpulse"
                        | "motion.springSettle"
                        | "motion.springSamples"
                )
            })
    }

    pub(crate) fn for_search(&self, doc: &Document<'a>, env: crate::environment::Environment<'a>) -> Result<Self> {
        let mut isolated = Self::resolve(doc, &[])?;
        for (at, entries) in self.functions.iter().enumerate() {
            if let Some(entry) = self.overloads[entries.clone()].iter().find(|f| f.kind == Kind::Pure && !f.standard) {
                let start = isolated.overloads.len();
                isolated.overloads.push(Resolved { access: Trust::User, replies: &[], ..*entry });
                isolated.functions[at] = start..start + 1;
            }
        }
        isolated.environment = Some(Box::new(env));
        Ok(isolated)
    }

    pub(crate) fn replace_bindings(&mut self, other: Self) {
        self.functions = other.functions;
        self.overloads = other.overloads;
    }

    fn resolve_call(
        &self,
        function: u32,
        kind: Kind,
        arity: usize,
        trust: Trust,
    ) -> Result<Resolved<'a>> {
        let range = self
            .functions
            .get(function as usize)
            .filter(|r| !r.is_empty())
            .ok_or(Error::UnboundFunction(function))?;
        let entry = self.overloads[range.clone()]
            .iter()
            .find(|f| f.kind == kind)
            .ok_or(Error::AccessDenied)?;
        let b = entry;
        if b.access > trust {
            return Err(Error::AccessDenied);
        }
        if !(b.min_arguments as usize..=b.max_arguments as usize).contains(&arity) {
            return Err(Error::InvalidReference);
        }
        Ok(*entry)
    }

    pub(crate) fn get(
        &self,
        function: u32,
        kind: Kind,
        arity: usize,
        trust: Trust,
    ) -> Result<Resolved<'a>> {
        self.resolve_call(function, kind, arity, trust)
    }

    pub(crate) fn bind_scene(&self, scene: SceneLink) -> Result<()> {
        let link = self.scene.get_or_init(|| std::sync::Mutex::new(scene.clone()));
        *link.lock().map_err(|_| Error::PageFault)? = scene;
        Ok(())
    }

    pub(crate) fn opening_scene(&self, identity: u64) -> Option<std::sync::Arc<dyn SceneHost>> {
        match &*self.scene.get()?.lock().ok()? {
            SceneLink::Opening(id, host) if *id == identity => Some(host.clone()),
            _ => None,
        }
    }

    pub(crate) fn scene(&self) -> Result<Option<std::sync::Arc<dyn SceneHost>>> {
        self.scene_for(None)
    }

    pub(crate) fn scene_for(&self, id: Option<u64>) -> Result<Option<std::sync::Arc<dyn SceneHost>>> {
        let Some(link) = self.scene.get() else { return Ok(None) };
        Ok(match &*link.lock().map_err(|_| Error::PageFault)? {
            SceneLink::Opening(key, host) => id.is_none_or(|i| i == *key).then(|| host.clone()),
            SceneLink::Mounted(hosts) => hosts.iter().find(|(key, _)| id.is_none_or(|i| i == *key))
                .and_then(|(_, host)| host.upgrade()),
        })
    }

    pub(crate) fn pure(
        &self,
        doc: &Document<'_>,
        arena: &mut Arena,
        function: u32,
        args: &[Value],
        trust: Trust,
    ) -> Result<Value> {
        let entries = self.functions.get(function as usize).ok_or(Error::UnboundFunction(function))?;
        let entry = if entries.is_empty() {
            None
        } else {
            Some(self.resolve_call(function, Kind::Pure, args.len(), trust)?)
        };
        let name = doc
            .functions
            .get(function as usize)
            .and_then(|id| doc.constants.string(*id))
            .ok_or(Error::InvalidReference)?;
        #[cfg(feature = "probe")]
        if let Some(host) = self.environment.as_deref().and_then(|env| env.pure) {
            host.observe_call(name, Values { constants: &doc.constants, arena }, args)?;
        }
        if matches!(name, "p2d.keys" | "g3d.keys") && args.is_empty() {
            let held = self.scene_keys.get_or_init(Default::default).lock().map_err(|_| Error::PageFault)?;
            let names = held[usize::from(name == "g3d.keys")].names();
            let keys: Vec<_> = names.iter().map(|name| Input::Text(name)).collect();
            return Input::List(&keys).value(&doc.constants, arena);
        }
        if physics_query(name) && let Some(link) = &self.game_queries {
            let mut call = LibraryCall::new(&doc.constants, arena);
            link.lock().map_err(|_| Error::PageFault)?.query(name, args, trust, &mut call)?;
            if let Some(answer) = call.taken() {
                return Ok(answer);
            }
        }
        if name.starts_with("g3d.") && let Some(scene) = self.scene()?
            && let Some(answer) = library_answer(scene.as_ref(), name, args, &doc.constants, arena)?
        {
            return Ok(answer);
        }
        let Some(entry) = entry else {
            let Some(host) = self.environment.as_deref().and_then(|env| env.pure) else {
                return Ok(Value::Null);
            };
            let rows = crate::builtins::text_rows::answer(&doc.constants, arena, host, name, args)?;
            return Ok(rows.unwrap_or(Value::Null));
        };
        let b = entry;
        let mut missing = Error::MissingReply(function);
        if entry.standard {
            let result = crate::builtins::standard::call(&doc.constants, arena, name, args);
            if matches!(result, Err(Error::Unsupported(_)))
                && let Some(env) = self.environment.as_deref()
                && let Some(value) = env.library(&doc.constants, arena, name, args)?
            {
                return Ok(value);
            }
            if !matches!(result, Err(Error::Unsupported(_)))
                || self
                    .environment
                    .as_ref()
                    .is_none_or(|env| env.library_host.is_none())
            {
                return result;
            }
            missing = result.err().unwrap_or(missing);
        }
        for reply in b.replies {
            if arguments_match(&doc.constants, arena, reply.arguments, args)? {
                return reply.value.value(&doc.constants, arena);
            }
        }
        if let Some(host) = self.environment.as_deref().and_then(|env| env.pure)
            && let Some(input) = host.reply(
                name,
                Values {
                    constants: &doc.constants,
                    arena,
                },
                args,
            )?
        {
            return input.value(&doc.constants, arena);
        }
        if let Some(host) = self
            .environment
            .as_ref()
            .and_then(|env| env.library_host.as_deref())
        {
            if let Some(value) = library_answer(host, name, args, &doc.constants, arena)? {
                return Ok(value);
            }
        }
        Err(missing)
    }
}

#[derive(Clone, Debug)]
pub enum Effect {
    Timer { id: u64, schedule: Option<(u8, f64)> },
    Await {
        direct: bool,
        request: u64,
        branch: u8,
        function: u32,
        args: Vec<Value>,
        deadline: f64,
        #[cfg(feature = "probe")]
        clock_order: u64,
    },
    CancelAwait {
        request: u64,
        branch: u8,
    },
    Action {
        direct: bool,
        function: u32,
        args: Vec<Value>,
        #[cfg(feature = "probe")]
        clock_order: u64,
    },
    ActionStopped(&'static str),
    Handled { name: StringId, args: Vec<Value> },
    Emit {
        direct: bool,
        next_identity: u64,
        name: StringId,
        args: Vec<Value>,
    },
    Subscribe {
        slot: SlotId,
        function: u32,
        args: Vec<Value>,
        generation: u64,
        #[cfg(feature = "probe")]
        clock_order: u64,
    },
}

#[cfg(feature = "probe")]
impl Effect {
    pub fn clock_order(&self) -> u64 {
        match self {
            Self::Action { clock_order, .. }
            | Self::Await { clock_order, .. }
            | Self::Subscribe { clock_order, .. } => *clock_order,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Subscription {
    pub reads: Vec<SlotId>,
    pub args: Vec<Value>,
    pub generation: u64,
}

pub(crate) fn arguments_match(
    constants: &crate::binary::Constants<'_>,
    arena: &mut Arena,
    expected_args: &[Input<'_>],
    args: &[Value],
) -> Result<bool> {
    if expected_args.len() != args.len() {
        return Ok(false);
    }
    let mark = arena.mark();
    let matched = (|| {
        for (&expected, &actual) in expected_args.iter().zip(args) {
            let expected = expected.value(constants, arena)?;
            if !(Values {
                constants: constants,
                arena,
            })
            .equivalent(expected, actual)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    })();
    arena.rewind(mark);
    matched
}

impl Effect {
    pub(crate) fn transfer(&self, values: Values<'_>, arena: &mut Arena) -> Result<Self> {
        let mut copy = |args: &[Value]| {
            args.iter()
                .map(|&v| values.transfer(v, arena, 0))
                .collect::<Result<Vec<_>>>()
        };
        Ok(match *self {
            Self::Await {
                direct,
                request,
                branch,
                function,
                ref args,
                deadline,
                #[cfg(feature = "probe")]
                clock_order,
            } => Self::Await {
                direct,
                request,
                branch,
                function,
                args: copy(args)?,
                deadline,
                #[cfg(feature = "probe")]
                clock_order,
            },
            Self::Timer { id, schedule } => Self::Timer { id, schedule },
            Self::CancelAwait { request, branch } => Self::CancelAwait { request, branch },
            Self::Action {
                direct,
                function,
                ref args,
                #[cfg(feature = "probe")]
                clock_order,
            } => Self::Action {
                direct,
                function,
                args: copy(args)?,
                #[cfg(feature = "probe")]
                clock_order,
            },
            Self::ActionStopped(limit) => Self::ActionStopped(limit),
            Self::Handled { name, ref args } => Self::Handled { name, args: copy(args)? },
            Self::Emit { name, ref args, direct, next_identity } => Self::Emit {
                next_identity,
                direct,
                name,
                args: copy(args)?,
            },
            Self::Subscribe {
                slot,
                function,
                ref args,
                generation,
                #[cfg(feature = "probe")]
                clock_order,
            } => Self::Subscribe {
                slot,
                function,
                args: copy(args)?,
                generation,
                #[cfg(feature = "probe")]
                clock_order,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{binary::DecodeProfile, document::decode};
    fn host_document() -> Vec<u8> {
        let hex = "4c4f4f4d0400060005636f756e740c666f726d61742e62797465730f666f726d61742e6475726174696f6e0b746578742e646967697473046132623300010103801803020304030201000d00010201000d0101020005050d02010004030001000100000300010001010003000100010200000000030001020300000700";
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn missing_pure_body_is_null_only_for_a_declared_function() {
        let bytes = host_document();
        let mut doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
        doc.functions[0] = doc.slots[0].name;
        let hosts = Hosts::resolve(&doc, &[]).unwrap();
        let mut arena = Arena::default();
        assert_eq!(
            hosts.pure(&doc, &mut arena, 0, &[], Trust::App).unwrap(),
            Value::Null
        );
        assert!(matches!(
            hosts.pure(&doc, &mut arena, u32::MAX, &[], Trust::App),
            Err(Error::UnboundFunction(u32::MAX))
        ));
        assert!(matches!(
            hosts.get(0, Kind::Action, 0, Trust::App),
            Err(Error::UnboundFunction(0))
        ));
    }

    #[test]
    fn same_name_action_and_async_keep_independent_access_and_arity() {
        let bytes = host_document();
        let doc = decode(&bytes, DecodeProfile::Bundled).unwrap();
        let name = doc.constants.string(doc.functions[0]).unwrap();
        let action = Binding {
            name,
            kind: Kind::Action,
            access: Trust::Untrusted,
            min_arguments: 0,
            max_arguments: 0,
            replies: &[],
        };
        let asynchronous = Binding {
            kind: Kind::Async,
            access: Trust::App,
            min_arguments: 1,
            max_arguments: 1,
            ..action
        };
        let hosts = Hosts::resolve(&doc, &[asynchronous, action]).unwrap();
        assert_eq!(
            hosts
                .get(0, Kind::Action, 0, Trust::Untrusted)
                .unwrap()
                .kind,
            Kind::Action
        );
        assert_eq!(
            hosts.get(0, Kind::Async, 1, Trust::App).unwrap().kind,
            Kind::Async
        );
        assert!(matches!(
            hosts.get(0, Kind::Async, 1, Trust::User),
            Err(Error::AccessDenied)
        ));
        assert!(matches!(
            hosts.get(0, Kind::Async, 0, Trust::App),
            Err(Error::InvalidReference)
        ));
        assert!(matches!(
            Hosts::resolve(&doc, &[action, action]),
            Err(Error::InvalidReference)
        ));
    }

    #[test]
    fn scroll_arity_excludes_physics_actions() {
        assert_eq!(scroll_arity("scroll.to"), Some((1, 4)));
        assert_eq!(scroll_arity("p2d.velocity"), None);
        assert!(standard("p2d.velocity").is_some());
    }
}
