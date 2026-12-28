//! The checks a compiled override must pass: the libraries it may call (`LoomLibraries.violation`,
//! `refusingSensitive`) and the contract it keeps with the bundled screen (`LoomScreenContract`).

use loom_compiler::{
    ActionOp, Document, Instr, Overlap, PropKey, PropValue, Trust, Value,
    libraries::{FunctionKind, Libraries},
};
use std::collections::{BTreeMap, BTreeSet};

/// `LoomSensitivity`: what a function does that a screen change may not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensitivity {
    SignIn,
    Security,
    Sessions,
    Account,
    Secrets,
    Money,
    Developer,
    Connection,
}

impl Sensitivity {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "signIn" => Self::SignIn,
            "security" => Self::Security,
            "sessions" => Self::Sessions,
            "account" => Self::Account,
            "secrets" => Self::Secrets,
            "money" => Self::Money,
            "developer" => Self::Developer,
            "connection" => Self::Connection,
            _ => return None,
        })
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::SignIn => "signs in or out",
            Self::Security => {
                "changes the passcode, two-step verification or other sign-in protection"
            }
            Self::Sessions => "ends sessions or signs other devices out",
            Self::Account => "deletes or resets the account",
            Self::Secrets => "reveals secret keys or sign-in data",
            Self::Money => "moves money (payments, Stars, TON or gifts)",
            Self::Developer => {
                "changes developer settings, opens developer tools, crashes the app or resets its data"
            }
            Self::Connection => "changes how the app connects (proxy servers)",
        }
    }

    pub fn refusal(self, name: &str) -> String {
        format!("{name} {}, so a screen change can't use it", self.reason())
    }
}

fn trust_name(trust: Trust) -> &'static str {
    match trust {
        Trust::Untrusted => "untrusted",
        Trust::User => "user",
        Trust::App => "app",
    }
}

fn access_name(access: Trust) -> &'static str {
    match access {
        Trust::Untrusted => "public",
        Trust::User => "user",
        Trust::App => "app",
    }
}

/// The libraries an override is checked against, with the sensitive functions the host marked
/// (the compiler keeps no such mark) and whether a screen change refuses them.
#[derive(Clone, Copy)]
pub struct LibraryCheck<'a> {
    pub libraries: &'a Libraries,
    pub sensitive: &'a BTreeMap<String, Sensitivity>,
    pub refuses_sensitive: bool,
}

impl LibraryCheck<'_> {
    fn refusal(&self, name: &str) -> Option<String> {
        if !self.refuses_sensitive {
            return None;
        }
        self.sensitive.get(name).map(|s| s.refusal(name))
    }

    fn judge(&self, name: &str, access: Trust, trust: Trust) -> Option<String> {
        if access > trust {
            return Some(format!(
                "{name} needs {} access; this screen is {}",
                access_name(access),
                trust_name(trust)
            ));
        }
        self.refusal(name)
    }

    fn named(&self, name: &str) -> Option<Trust> {
        self.libraries
            .function(name)
            .or_else(|| self.libraries.function_of_kind(name, FunctionKind::Async))
            .map(|f| f.access)
    }

    /// `violation(_ document:, trust:)`: the first function the document calls that it may not.
    pub fn violation(&self, document: &Document, trust: Trust) -> Option<String> {
        let unknown = |name: &str| format!("unknown function {name}");
        if !document.actions.iter().any(is_async) {
            for name in &document.functions {
                let Some(access) = self.named_plain(name) else {
                    return Some(unknown(name));
                };
                if let Some(problem) = self.judge(name, access, trust) {
                    return Some(problem);
                }
            }
            return None;
        }
        let mut checked = vec![0u8; document.functions.len()];
        let mut check = |index: i32, kind: FunctionKind| -> Option<String> {
            let i = usize::try_from(index).ok().filter(|i| *i < checked.len())?;
            let bit = 1u8 << kind_bit(kind);
            if checked[i] & bit != 0 {
                return None;
            }
            checked[i] |= bit;
            let name = &document.functions[i];
            let function = self
                .libraries
                .function_of_kind(name, kind)
                .or_else(|| self.libraries.function(name));
            let Some(function) = function else {
                return Some(unknown(name));
            };
            self.judge(name, function.access, trust)
        };
        for expr in &document.exprs {
            for instr in &expr.code {
                if let Instr::Host(index, _) = instr
                    && let Some(problem) = check(*index, FunctionKind::Pure)
                {
                    return Some(problem);
                }
            }
        }
        for source in document.sources.iter() {
            if let Some(problem) = check(source.function, FunctionKind::Source) {
                return Some(problem);
            }
        }
        for action in &document.actions {
            if let Some(problem) = check_ops(&action.ops, &mut check) {
                return Some(problem);
            }
        }
        for (i, name) in document.functions.iter().enumerate() {
            if checked[i] != 0 {
                continue;
            }
            let Some(access) = self.named(name) else {
                return Some(unknown(name));
            };
            if let Some(problem) = self.judge(name, access, trust) {
                return Some(problem);
            }
        }
        None
    }

    fn named_plain(&self, name: &str) -> Option<Trust> {
        self.libraries.function(name).map(|f| f.access)
    }
}

fn kind_bit(kind: FunctionKind) -> u8 {
    match kind {
        FunctionKind::Pure => 0,
        FunctionKind::Action => 1,
        FunctionKind::Source => 2,
        FunctionKind::Async => 3,
    }
}

fn check_ops(
    ops: &[ActionOp],
    check: &mut impl FnMut(i32, FunctionKind) -> Option<String>,
) -> Option<String> {
    for op in ops {
        let found = match op {
            ActionOp::Host { function, .. } => check(*function, FunctionKind::Action),
            ActionOp::AwaitHost { function, .. } => check(*function, FunctionKind::Async),
            ActionOp::AwaitGroup { branches, .. } => branches
                .iter()
                .find_map(|branch| check(branch.function, FunctionKind::Async)),
            ActionOp::Animate { ops, .. } => check_ops(ops, check),
            ActionOp::IfElse {
                then, otherwise, ..
            } => check_ops(then, check).or_else(|| check_ops(otherwise, check)),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

/// `Action.isAsync`: an exclusive action, or one that awaits or jumps to another.
fn is_async(action: &loom_compiler::Action) -> bool {
    action.overlap != Overlap::Together || contains_next(&action.ops)
}

fn contains_next(ops: &[ActionOp]) -> bool {
    ops.iter().any(|op| match op {
        ActionOp::AwaitHost { .. } | ActionOp::AwaitGroup { .. } | ActionOp::Jump { .. } => true,
        ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => contains_next(ops),
        ActionOp::IfElse {
            then, otherwise, ..
        } => contains_next(then) || contains_next(otherwise),
        _ => false,
    })
}

/// `LoomScreenContract`: what a page promises to the app around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenContract {
    pub version: i64,
    pub states: BTreeMap<String, &'static str>,
    pub handlers: BTreeMap<String, usize>,
    pub events: BTreeMap<String, Vec<usize>>,
    pub ids: Vec<String>,
}

fn emits(ops: &[ActionOp], out: &mut BTreeMap<String, BTreeSet<usize>>) {
    for op in ops {
        match op {
            ActionOp::Emit { name, args } => {
                out.entry(name.to_string()).or_default().insert(args.len());
            }
            ActionOp::Animate { ops, .. } | ActionOp::Timer { ops, .. } => emits(ops, out),
            ActionOp::IfElse {
                then, otherwise, ..
            } => {
                emits(then, out);
                emits(otherwise, out);
            }
            _ => {}
        }
    }
}

impl ScreenContract {
    pub fn new(document: &Document) -> Self {
        let version = document
            .meta
            .get("contractVersion")
            .and_then(Value::as_int)
            .unwrap_or(1);
        let states = document
            .state
            .iter()
            .map(|slot| {
                let kind = match slot.initial {
                    Value::Null => "any",
                    Value::Bool(_) => "bool",
                    Value::Int(_) | Value::Double(_) => "number",
                    Value::String(_) => "string",
                    Value::List(_) | Value::LongList(_) => "list",
                    Value::Record(_) => "record",
                };
                (slot.name.to_string(), kind)
            })
            .collect();
        let mut handlers = BTreeMap::new();
        for handler in &document.handlers {
            handlers
                .entry(handler.name.to_string())
                .or_insert(handler.parameters);
        }
        let mut signals = BTreeMap::new();
        for action in &document.actions {
            emits(&action.ops, &mut signals);
        }
        let ids = document
            .nodes
            .iter()
            .filter_map(|node| match node.prop(PropKey::Id) {
                Some(PropValue::Constant(Value::String(id))) if !id.is_empty() => {
                    Some(id.to_string())
                }
                _ => None,
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Self {
            version,
            states,
            handlers,
            events: signals
                .into_iter()
                .map(|(name, counts)| (name, counts.into_iter().collect()))
                .collect(),
            ids,
        }
    }

    pub fn host_events(&self) -> BTreeMap<&String, &Vec<usize>> {
        self.events
            .iter()
            .filter(|(name, _)| !self.handlers.contains_key(*name))
            .collect()
    }

    pub fn accepts(&self, candidate: &ScreenContract) -> bool {
        self.version == candidate.version
            && self.host_events() == candidate.host_events()
            && self.states.iter().all(|(key, kind)| {
                candidate
                    .states
                    .get(key)
                    .is_some_and(|actual| *kind == "any" || kind == actual)
            })
            && self
                .handlers
                .iter()
                .all(|(key, count)| candidate.handlers.get(key) == Some(count))
            && self.ids.iter().all(|id| candidate.ids.contains(id))
    }
}
