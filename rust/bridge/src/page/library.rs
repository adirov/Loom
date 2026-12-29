use super::{
    frame::Writer,
    host::{Asker, BUILTIN, FUNCTION},
    input::{integer, list, packet, text},
};
use loom_runtime::{
    environment::{Answer, FactHost, FormatBatch, Query},
    host::{LibraryCall, LibraryHost},
    model::Value,
    session::Input,
    values::{Error, Result, Values},
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Mutex,
};

pub(super) const FORMAT_OPS: &[u8] = &[
    55, 56, 57, 58, 59, 60, 66, 67, 75, 81, 82, 83, 84, 85, 86, 87, 102, 103, 106,
];

const HOSTED_OPS: &[u8] = &[
    13, 55, 56, 57, 58, 59, 60, 61, 63, 65, 66, 67, 75, 81, 82, 83, 84, 85, 86, 87, 102, 103, 106, 107,
    112,
];

pub(super) struct Replies<'a> {
    named: &'a [Input<'a>],
    formats: Option<&'a [Input<'a>]>,
}

impl<'a> Replies<'a> {
    pub(super) fn read(fields: &[Input<'a>]) -> Option<Self> {
        match fields {
            [] => Some(Self {
                named: &[],
                formats: None,
            }),
            &[named] => Some(Self {
                named: list(named)?,
                formats: None,
            }),
            &[named, formats] => Some(Self {
                named: list(named)?,
                formats: Some(list(formats)?),
            }),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Pending {
    bytes: usize,
    keys: BTreeSet<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct Library {
    leased: Mutex<std::collections::HashSet<u64>>,
    formatter: bool,
    answers: std::sync::RwLock<HashMap<Vec<u8>, Vec<u8>>>,
    pending: Option<Mutex<Pending>>,
    asker: Option<Asker>,
    lookup: bool,
}

pub(super) fn input(w: &mut Writer, v: Input<'_>) -> Option<()> {
    match v {
        Input::Null => w.byte(0),
        Input::Bool(b) => w.byte(if b { 2 } else { 1 }),
        Input::Int(i) => {
            w.byte(3)?;
            w.put(&i.to_le_bytes())
        }
        Input::Double(d) => {
            w.byte(4)?;
            w.floats(&[d])
        }
        Input::Text(t) => {
            w.byte(5)?;
            w.string(t)
        }
        Input::List(items) => {
            w.byte(6)?;
            w.count(items.len())?;
            for &item in items {
                input(w, item)?;
            }
            Some(())
        }
        Input::Rows(rows) => {
            w.byte(6)?;
            w.count(rows.count())?;
            w.put(rows.bytes())
        }
        Input::Record(fields) => {
            w.byte(7)?;
            w.count(fields.len())?;
            for &(name, value) in fields {
                w.string(name)?;
                input(w, value)?;
            }
            Some(())
        }
    }
}

impl Library {
    pub(super) fn environment(
        self: &std::sync::Arc<Self>,
    ) -> loom_runtime::environment::Environment<'static> {
        let environment = loom_runtime::environment::Environment::default()
            .with_table()
            .with_library_host(self.clone());
        if let Some(asker) = self.asker {
            let environment = environment.with_owned_fact_host(HOSTED_OPS, self.clone());
            if self.lookup {
                environment
                    .with_translation_lookup(move |key| {
                        asker.ask_with(super::host::TRANSLATION, &mut key.as_bytes().to_vec(), |reply| {
                            String::from_utf8(reply.to_vec()).ok()
                        })
                    })
                    .with_translation_formatting(move |values, key, args| {
                        let mut request = Writer(Vec::new());
                        request.string(key)?;
                        request.count(args.len())?;
                        for &arg in args {
                            request.value(values, arg, 0)?;
                        }
                        asker.ask_with(super::host::FORMATTED, &mut request.0, |reply| {
                            String::from_utf8(reply.to_vec()).ok()
                        })
                    })
            } else {
                environment
            }
        } else if self.formatter {
            environment.with_owned_fact_host(FORMAT_OPS, self.clone())
        } else {
            environment
        }
    }

    pub(super) fn hosted(asker: Asker, lookup: bool) -> Self {
        Self {
            asker: Some(asker),
            lookup,
            ..Default::default()
        }
    }

    fn ask(
        &self,
        kind: u32,
        head: impl FnOnce(&mut Writer) -> Option<()>,
        args: &[Value],
        call: &mut LibraryCall<'_, '_>,
    ) -> Result<()> {
        let Some(asker) = self.asker else {
            return Ok(());
        };
        let mut request = Writer(Vec::new());
        head(&mut request)
            .and_then(|()| request.count(args.len()))
            .and_then(|()| {
                args.iter()
                    .try_for_each(|&arg| request.value(call.values(), arg, 0))
            })
            .ok_or(Error::Limit("host request"))?;
        match asker.ask_with(kind, &mut request.0, |answer| {
            Some(packet(answer, |input| Some(call.answer(input))))
        }) {
            Some(Some(res)) => res,
            Some(None) => Err(Error::InvalidReference),
            None => Ok(()),
        }
    }

    pub(super) fn new(rows: Replies<'_>, discover: bool) -> Option<Self> {
        let mut host = Self {
            pending: discover.then(Default::default),
            formatter: rows.formats.is_some(),
            ..Default::default()
        };
        let mut budget: usize = 16 << 20;
        for (is_format, &row) in rows
            .named
            .iter()
            .map(|r| (false, r))
            .chain(rows.formats.unwrap_or_default().iter().map(|r| (true, r)))
        {
            let &[name, args, answer] = list(row)? else {
                return None;
            };
            let mut key = Writer(vec![u8::from(is_format)]);
            if is_format {
                let opcode = integer(name)?;
                if !FORMAT_OPS.contains(&opcode) {
                    return None;
                }
                let fields = list(answer)?;
                let mut batch = FormatBatch::default();
                batch.push(fields).ok()?;
                key.byte(opcode)?;
            } else {
                key.string(text(name)?)?;
            }
            let args = list(args)?;
            key.count(args.len())?;
            for &arg in args {
                input(&mut key, arg)?;
            }
            let mut value = Writer(b"LPI1".to_vec());
            input(&mut value, answer)?;
            budget = budget.checked_sub(key.0.len() + value.0.len() + 64)?;
            if host
                .answers
                .get_mut()
                .ok()?
                .insert(key.0, value.0)
                .is_some()
            {
                return None;
            }
        }
        Some(host)
    }

    pub(super) fn replace(&self, rows: Replies<'_>) -> Option<bool> {
        if rows.formats.is_some() && !self.formatter {
            return None;
        }
        if rows.named.is_empty() && rows.formats.unwrap_or_default().is_empty() {
            return Some(false);
        }
        let updates = Self::new(rows, false)?.answers.into_inner().ok()?;
        let mut answers = self.answers.write().ok()?;
        let bytes = answers
            .iter()
            .filter(|(k, _)| !updates.contains_key(*k))
            .chain(updates.iter())
            .try_fold(0usize, |used, (k, v)| {
                used.checked_add(k.len() + v.len() + 64)
            })?;
        if bytes > 16 << 20 {
            return None;
        }
        let corrects = updates
            .iter()
            .any(|(k, v)| k.first() == Some(&0) && answers.get(k).is_some_and(|old| old != v));
        answers.extend(updates);
        Some(corrects)
    }

    fn record(pending: &Mutex<Pending>, key: Vec<u8>) -> Result<()> {
        let limit = || Error::Limit("host library batch");
        let mut pending = pending.lock().map_err(|_| Error::PageFault)?;
        if !pending.keys.contains(&key) {
            let bytes = pending
                .bytes
                .checked_add(key.len() + 64)
                .ok_or_else(limit)?;
            if bytes > 16 << 20 {
                return Err(limit());
            }
            pending.bytes = bytes;
            pending.keys.insert(key);
        }
        Ok(())
    }

    pub(super) fn requests(&self) -> Option<Option<Vec<u8>>> {
        let Some(pending) = &self.pending else {
            return Some(None);
        };
        let pending = pending.lock().ok()?;
        if pending.keys.is_empty() {
            return Some(None);
        }
        let tag = pending.keys.first()?.first()?;
        let group = pending.keys.iter().take_while(|k| k.first() == Some(tag));
        let mut w = Writer(if *tag == 0 { b"LPQ1" } else { b"LPB1" }.to_vec());
        w.count(group.clone().count())?;
        for key in group {
            w.put(&key[1..])?;
        }
        Some(Some(w.0))
    }
}

impl Library {
    pub(super) fn released_rows(&self, session: &loom_runtime::session::Session<'_>, nodes: &[u32]) -> Option<Vec<u64>> {
        let mut held = self.leased.lock().ok()?;
        let live: std::collections::HashSet<_> = session.instances().iter().filter(|i| i.kind == 19 && nodes.contains(&i.node.0)).map(|i| i.identity.0).collect();
        let gone = held.difference(&live).copied().collect();
        held.retain(|id| live.contains(id));
        Some(gone)
    }
}

impl LibraryHost for Library {
    fn allows_missing_actions(&self) -> bool { self.asker.is_some() }

    fn prepare_row(&self, node: u32, row: u64, key: Value, item: Value, values: Values<'_>) -> Result<()> {
        let Some(asker) = self.asker else { return Err(Error::InvalidReference) };
        if self.leased.lock().map_err(|_| Error::PageFault)?.contains(&row) { return Ok(()) }
        let mut w = Writer(Vec::new());
        w.u32(node).and_then(|_| w.put(&row.to_le_bytes())).and_then(|_| w.value(values, key, 0)).and_then(|_| w.value(values, item, 0)).ok_or(Error::Limit("host row"))?;
        if asker.ask_with(super::host::ROW_PREPARE, &mut w.0, |reply| (reply == [1]).then_some(())).is_none() { return Err(Error::InvalidReference) }
        self.leased.lock().map_err(|_| Error::PageFault)?.insert(row);
        Ok(())
    }

    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        if self.asker.is_some() {
            return self.ask(FUNCTION, |w| w.string(name), args, call);
        }
        let limit = || Error::Limit("host library batch");
        let mut key = Writer(vec![0]);
        key.string(name).ok_or_else(limit)?;
        key.count(args.len()).ok_or_else(limit)?;
        for &arg in args {
            key.value(call.values(), arg, 0).ok_or_else(limit)?;
        }
        if let Some(answer) = self
            .answers
            .read()
            .map_err(|_| Error::PageFault)?
            .get(&key.0)
        {
            return packet(answer, |input| Some(call.answer(input)))
                .ok_or(Error::InvalidReference)?;
        }
        if let Some(pending) = &self.pending {
            Self::record(pending, key.0)?;
            call.answer(Input::Null)?;
        }
        Ok(())
    }

    fn builtin(&self, opcode: u8, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        if self.lookup && uses_locale_fields(opcode) {
            return Ok(());
        }
        if self.lookup && opcode == super::host::SYMBOL_AVAILABLE {
            let available = match (self.asker, args) {
                (Some(asker), [Value::String(name)]) => asker.draws_symbol(call.values().string(*name)?),
                _ => false,
            };
            return call.answer(Input::Bool(available));
        }
        if self.lookup && opcode == super::host::IMAGE_SIZE {
            if let (Some(asker), [Value::String(name)]) = (self.asker, args)
                && let Some(size) = asker.image_dimensions(call.values().string(*name)?)
            {
                let sides = size.map(|n| {
                    if n.fract() == 0.0 { Input::Int(n as i64) } else { Input::Double(n) }
                });
                return call.answer(Input::List(&sides));
            }
            return call.answer(Input::Null);
        }
        self.ask(BUILTIN, |w| w.byte(opcode), args, call)
    }
}

fn uses_locale_fields(opcode: u8) -> bool {
    matches!(opcode, 55..=60 | 66 | 67 | 75 | 81..=87 | 102 | 103)
}

fn locale_fields(
    asker: Asker,
    values: Values<'_>,
    queries: &[Query<'_>],
) -> Result<FormatBatch> {
    let mut batch = FormatBatch::default();
    let limit = || Error::Limit("formatter query");
    for query in queries {
        if !uses_locale_fields(query.opcode) {
            return Err(Error::Unsupported("missing native formatter"));
        }
        let mut request = Writer(vec![query.opcode]);
        let language = [Value::Null, query.arguments.get(1).copied().unwrap_or(Value::Null)];
        let args = match query.opcode {
            87 => &[][..],
            102 => &language[..],
            _ => query.arguments,
        };
        request.count(args.len()).ok_or_else(limit)?;
        for &arg in args {
            request.value(values, arg, 0).ok_or_else(limit)?;
        }
        asker.ask_with(super::host::LOCALE_FIELDS, &mut request.0, |reply| {
            packet(reply, |value| Some(batch.push(list(value)?)))
        }).ok_or(Error::InvalidReference)??;
    }
    Ok(batch)
}

impl FactHost for Library {
    fn formats(&self, values: Values<'_>, queries: &[Query<'_>]) -> Result<Option<FormatBatch>> {
        if self.lookup && let Some(asker) = self.asker {
            return locale_fields(asker, values, queries).map(Some);
        }
        let answers = self.answers.read().map_err(|_| Error::PageFault)?;
        let limit = || Error::Limit("formatter query");
        let mut batch = FormatBatch::default();
        let mut missing = false;
        for query in queries {
            let mut key = Writer(vec![1, query.opcode]);
            key.count(query.arguments.len()).ok_or_else(limit)?;
            for &arg in query.arguments {
                key.value(values, arg, 0).ok_or_else(limit)?;
            }
            if let Some(reply) = answers.get(&key.0) {
                packet(reply, |value| Some(batch.push(list(value)?)))
                    .ok_or(Error::InvalidReference)??;
            } else {
                if let Some(pending) = &self.pending {
                    Self::record(pending, key.0)?;
                }
                missing = true;
            }
        }
        if missing {
            return Err(Error::Unsupported("missing native formatter"));
        }
        Ok(Some(batch))
    }

    fn resolve(&self, _: Values<'_>, _: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
        Err(Error::InvalidReference)
    }
}

#[test]
fn accepts_native_cube_roots_for_oklch() {
    let rgb = Input::List(&[Input::Int(0); 3]);
    let row = [
        Input::Int(75),
        Input::List(&[rgb]),
        Input::List(&[Input::Double(0.0); 6]),
    ];
    let replies = Replies {
        named: &[],
        formats: Some(&[Input::List(&row)]),
    };
    assert!(Library::new(replies, false).is_some());
}

pub(crate) fn blur_limit(code: u8) -> f64 {
    use loom_runtime::{display::MotionLimits, model::Trust};
    MotionLimits::of(super::trust(code.into()).unwrap_or(Trust::Untrusted)).blur
}

pub(crate) fn sensitive_reason(code: u8) -> crate::LoomBridgeAnswer {
    crate::bytes(|| Some(match code {
        0 => "signs in or out",
        1 => "changes the passcode, two-step verification or other sign-in protection",
        2 => "ends sessions or signs other devices out",
        3 => "deletes or resets the account",
        4 => "reveals secret keys or sign-in data",
        5 => "moves money (payments, Stars, TON or gifts)",
        6 => "changes developer settings, opens developer tools, crashes the app or resets its data",
        7 => "changes how the app connects (proxy servers)",
        _ => return None,
    }.into()))
}

pub(crate) fn allows(trust: u8, access: u8) -> bool {
    matches!((super::trust(trust.into()), super::trust(access.into())), (Some(t), Some(a)) if t >= a)
}

pub(crate) fn restricted(access: u8) -> bool {
    use loom_runtime::model::Trust;
    super::trust(access.into()).is_none_or(|a| a > Trust::User)
}

pub(crate) fn grants(kind: u8, access: u8, sensitive: bool) -> u64 {
    let mut rights = [u8::MAX; 8];
    for trust in 0..=2 {
        if allows(trust, access) {
            rights[trust as usize] = kind;
            rights[4 + trust as usize] = if sensitive { 254 } else { kind };
        }
    }
    u64::from_le_bytes(rights)
}

#[test]
fn host_grants_follow_trust_and_block_sensitive_overloads_independently() {
    for kind in 0..=3 {
        for access in 0..=2 {
            assert_eq!(restricted(access), access > 1);
            for trust in 0..=2 {
                let allow = if access <= trust { kind } else { u8::MAX };
                let deny = if access <= trust { 254 } else { u8::MAX };
                let a = grants(kind, access, true).to_le_bytes();
                let b = grants(kind, access, false).to_le_bytes();
                let index = trust as usize;
                assert_eq!(a[index], allow);
                assert_eq!(a[4 + index], deny);
                assert_eq!(b[index], allow);
                assert_eq!(b[4 + index], allow);
            }
        }
    }
    assert!(!allows(3, 0));
    assert!(!allows(2, 3));
    assert!(restricted(3));
    assert_eq!(blur_limit(0), 30.0);
    assert_eq!(blur_limit(1), 200.0);
    assert_eq!(blur_limit(2), 200.0);
}
