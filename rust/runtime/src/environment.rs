use crate::binary::Constants;
use crate::builtins::{
    batch::{Host, Reply, Request},
    canonical::Forms,
    graphemes::Cluster,
    text_rows,
};
use crate::model::Value;
use crate::session::Input;
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, STATE_BYTES, STRING_BYTES, Values};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub enum Answer<'a> {
    Value(Input<'a>),
    Format(&'a [Input<'a>]),
    Graphemes(&'a [(u32, u32, bool)], &'a [(u32, u32, bool)]),
    Emoji(&'a [u8]),
    Canonical(&'a [(&'a str, &'a str)]),
}

#[derive(Clone, Copy, Debug)]
pub struct Fact<'a> {
    pub opcode: u8,
    pub arguments: &'a [Input<'a>],
    pub answer: Answer<'a>,
}

#[derive(Clone, Copy, Debug)]
pub struct LibraryFact<'a> {
    pub name: &'a str,
    pub arguments: &'a [Input<'a>],
    pub facts: &'a [Input<'a>],
}

#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    pub opcode: u8,
    pub arguments: &'a [Value],
}

pub use crate::builtins::color::{Adjustment, Blend, Color, cube_root_inputs, hsl, lms, pack_components};
pub use crate::builtins::locale::{calendar, date_pattern, locale_name, template, valid_date, valid_duration, valid_time};
pub use crate::builtins::format_batch::FormatBatch;
pub use crate::builtins::locale_integer::LocaleInteger;

pub trait FactHost: Sync {
    fn formats(&self, _: Values<'_>, _: &[Query<'_>]) -> Result<Option<FormatBatch>> {
        Ok(None)
    }

    fn resolve(&self, values: Values<'_>, queries: &[Query<'_>]) -> Result<Vec<Answer<'_>>>;
}

enum FactProvider<'a> {
    Borrowed(&'a dyn FactHost),
    Owned(std::sync::Arc<dyn FactHost + Send>),
}

impl FactProvider<'_> {
    fn host(&self) -> &dyn FactHost {
        match self {
            Self::Borrowed(host) => *host,
            Self::Owned(host) => host.as_ref(),
        }
    }
}

pub struct Translations(HashMap<Box<str>, Box<str>>);

fn charge_string(key: &str, value: &str, budget: &mut usize) -> Result<()> {
    if key.len() > STRING_BYTES || value.len() > STRING_BYTES {
        return Err(Error::Limit("environment string"));
    }
    *budget = budget
        .checked_sub(key.len() + value.len() + 32)
        .ok_or(Error::Limit("environment bytes"))?;
    Ok(())
}

impl Translations {
    pub fn new<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Self> {
        let mut strings = HashMap::new();
        let mut remaining = STATE_BYTES;
        for (key, value) in pairs {
            if strings.len() == COLLECTION_LIMIT {
                return Err(Error::Limit("environment entries"));
            }
            charge_string(key, value, &mut remaining)?;
            if strings.insert(key.into(), value.into()).is_some() {
                return Err(Error::InvalidReference);
            }
        }
        Ok(Self(strings))
    }
}

#[derive(Default)]
pub struct Environment<'a> {
    pub eager_rows: bool,
    pub(crate) element_limit: Option<usize>,
    pub(crate) palette: HashMap<String, crate::display::Rgba>,
    pub(crate) compact: Option<crate::controls::segments::Compact>,
    integers: Option<&'a LocaleInteger>,
    symbols: Option<&'a (dyn Fn(&str) -> bool + Sync)>,
    pub(crate) source_host: Option<&'a dyn crate::host::SourceHost>,
    pub(crate) millisecond_clock: bool,
    #[cfg(feature = "probe")]
    pub(crate) ordered_test_clock: bool,
    pub(crate) synchronous_sources: bool,
    pub(crate) has_table: bool,
    pub(crate) snapshot: Option<std::sync::Arc<crate::session::SnapshotRead>>,
    pub(crate) opening_sources: Option<std::sync::Arc<dyn crate::host::LibraryHost>>,
    pub(crate) library_host: Option<std::sync::Arc<dyn crate::host::LibraryHost>>,
    pub(crate) forms: Option<std::sync::Arc<Forms>>,
    pub(crate) pure: Option<&'a dyn crate::host::PureHost>,
    provider: Option<FactProvider<'a>>,
    supplied: [u64; 4],
    answered: [u64; 4],
    libraries: HashMap<&'a str, Vec<LibraryFact<'a>>>,
    strings: HashMap<&'a str, &'a str>,
    translations: Option<std::sync::Arc<Translations>>,
    lookup: Option<std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>>,
    formatting: Option<std::sync::Arc<Formatting>>,
    facts: HashMap<u8, Vec<Fact<'a>>>,
}

type Formatting = dyn Fn(Values<'_>, &str, &[Value]) -> Option<String> + Send + Sync;

impl<'a> Environment<'a> {
    pub(crate) const MAX_ELEMENTS: usize = 100_000;

    pub fn with_element_limit(mut self, limit: usize) -> Option<Self> {
        if !(1..=Self::MAX_ELEMENTS).contains(&limit) { return None; }
        self.element_limit = Some(limit);
        Some(self)
    }

    pub fn with_snapshot(mut self, read: std::sync::Arc<crate::session::SnapshotRead>) -> Self {
        self.snapshot = Some(read);
        self
    }

    pub fn new(strings: &[(&'a str, &'a str)], facts: &[Fact<'a>]) -> Result<Self> {
        let mut env = Self::default();
        let mut budget = STATE_BYTES;
        if strings.len() > COLLECTION_LIMIT || facts.len() > COLLECTION_LIMIT {
            return Err(Error::Limit("environment entries"));
        }
        for &(key, value) in strings {
            charge_string(key, value, &mut budget)?;
            if env.strings.insert(key, value).is_some() {
                return Err(Error::InvalidReference);
            }
        }
        for fact in facts {
            if fact.opcode > 112 || fact.arguments.len() > 255 {
                return Err(Error::InvalidReference);
            }
            env.facts.entry(fact.opcode).or_default().push(*fact);
            env.note(fact.opcode);
        }
        env.note(13);
        env.note(61);
        Ok(env)
    }

    pub fn with_palette<'s>(
        mut self,
        colors: impl IntoIterator<Item = (&'s str, crate::display::Rgba)>,
    ) -> Result<Self> {
        let mut remaining = STATE_BYTES;
        let colors = colors.into_iter();
        let (lower, _) = colors.size_hint();
        let mut palette = HashMap::with_capacity(lower.min(COLLECTION_LIMIT));
        for (name, rgba) in colors {
            if palette.len() == COLLECTION_LIMIT {
                return Err(Error::Limit("theme entries"));
            }
            charge_string(name, "", &mut remaining)?;
            if name.is_empty()
                || !rgba.iter().all(|c| (0.0..=1.0).contains(c))
                || palette.insert(name.to_owned(), rgba).is_some()
            {
                return Err(Error::InvalidReference);
            }
        }
        self.palette = palette;
        Ok(self)
    }

    pub fn with_compact_segments(mut self, metrics: [f64; 7]) -> Self {
        self.compact = crate::controls::segments::Compact::read(metrics);
        self
    }

    pub fn with_translations(mut self, translations: std::sync::Arc<Translations>) -> Self {
        self.translations = Some(translations);
        self.note(13);
        self.note(61);
        self
    }

    pub fn with_translation_lookup(
        mut self,
        lookup: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.lookup = Some(std::sync::Arc::new(lookup));
        self.note(13);
        self.note(61);
        self
    }

    pub fn with_translation_formatting(
        mut self,
        formatting: impl Fn(Values<'_>, &str, &[Value]) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.formatting = Some(std::sync::Arc::new(formatting));
        self
    }

    pub(crate) fn translated_text(&self, key: &str) -> Option<String> {
        self.translation(key).map(str::to_owned).or_else(|| self.lookup.as_ref()?(key))
    }

    pub(crate) fn translation(&self, key: &str) -> Option<&str> {
        self.strings
            .get(key)
            .copied()
            .or_else(|| self.translations.as_ref()?.0.get(key).map(Box::as_ref))
    }

    pub fn with_canonical_forms(mut self, pairs: &[(&str, &str)]) -> Result<Self> {
        if pairs.len() > COLLECTION_LIMIT
            || pairs
                .iter()
                .any(|(k, v)| k.len() > STRING_BYTES || v.len() > STRING_BYTES)
        {
            return Err(Error::Limit("Unicode forms"));
        }
        let forms = Forms::new(pairs.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())))?;
        self.forms = Some(std::sync::Arc::new(forms));
        Ok(self)
    }

    pub fn with_fact_host(self, opcodes: &[u8], host: &'a dyn FactHost) -> Self {
        self.with_provider(opcodes, FactProvider::Borrowed(host))
    }

    pub fn with_owned_fact_host(
        self,
        opcodes: &[u8],
        host: std::sync::Arc<dyn FactHost + Send>,
    ) -> Self {
        self.with_provider(opcodes, FactProvider::Owned(host))
    }

    fn with_provider(mut self, opcodes: &[u8], host: FactProvider<'a>) -> Self {
        self.supplied = [0; 4];
        for &op in opcodes {
            self.supplied[usize::from(op / 64)] |= 1 << (op % 64);
        }
        self.provider = Some(host);
        self
    }

    pub fn with_integer_format(mut self, format: &'a LocaleInteger) -> Self {
        self.integers = Some(format);
        self.note(55);
        self
    }

    pub fn with_symbols(mut self, symbols: &'a (dyn Fn(&str) -> bool + Sync)) -> Self {
        self.symbols = Some(symbols);
        self.note(106);
        self
    }

    pub(crate) fn local_translation(&self, op: u8) -> bool {
        matches!(op, 13 | 61) && !self.supplied(op) && !self.facts.contains_key(&op)
    }

    fn supplied(&self, op: u8) -> bool {
        self.supplied[usize::from(op / 64)] >> (op % 64) & 1 != 0
    }

    pub fn with_source_host(mut self, host: &'a dyn crate::host::SourceHost) -> Self {
        self.source_host = Some(host);
        self
    }

    #[cfg(feature = "probe")]
    pub fn with_test_clock_order(mut self) -> Self {
        self.ordered_test_clock = true;
        self
    }

    pub fn with_millisecond_clock(mut self) -> Self {
        self.millisecond_clock = true;
        self
    }

    pub fn with_opening_sources(
        mut self,
        host: std::sync::Arc<dyn crate::host::LibraryHost>,
    ) -> Self {
        self.opening_sources = Some(host);
        self
    }

    pub fn with_synchronous_sources(mut self) -> Self {
        self.synchronous_sources = true;
        self
    }

    pub fn with_table(mut self) -> Self {
        self.has_table = true;
        self
    }

    pub fn with_library_host(mut self, host: std::sync::Arc<dyn crate::host::LibraryHost>) -> Self {
        self.library_host = Some(host);
        self
    }

    pub fn with_pure_host(mut self, host: &'a dyn crate::host::PureHost) -> Self {
        self.pure = Some(host);
        self
    }

    pub(crate) fn image_size(
        &self,
        c: &Constants<'_>,
        a: &mut Arena,
        args: &[Value],
    ) -> Result<Value> {
        let values = Values {
            constants: c,
            arena: a,
        };
        let (Some(host), Some(&Value::String(name))) = (self.pure, args.first()) else {
            return Ok(Value::Null);
        };
        if values.string(name)?.is_empty() {
            return Ok(Value::Null);
        }
        let (width, height) = match host.reply("image.size", values, &args[..1])? {
            Some(Input::List(&[width, height])) => (width, height),
            None => match host.image_size(values.string(name)?) {
                Some([w, h]) => (Input::Double(w), Input::Double(h)),
                None => return Ok(Value::Null),
            },
            _ => return Ok(Value::Null),
        };
        let side = |input| match input {
            Input::Int(side) if side >= 0 => Some(Value::Int(side)),
            Input::Double(side) if side.is_finite() && side >= 0.0 => Some(exact(side)),
            _ => None,
        };
        match (side(width), side(height)) {
            (Some(width), Some(height)) => a.list(&[width, height]),
            _ => Ok(Value::Null),
        }
    }

    pub fn with_library_facts(mut self, entries: &[LibraryFact<'a>]) -> Result<Self> {
        if entries.len() > COLLECTION_LIMIT {
            return Err(Error::Limit("library entries"));
        }
        self.libraries.clear();
        let mut remaining = STATE_BYTES;
        for entry in entries {
            if entry.arguments.len() > 16
                || entry.facts.len() > COLLECTION_LIMIT
                || entry.name.len() > STRING_BYTES
            {
                return Err(Error::InvalidReference);
            }
            remaining = remaining
                .checked_sub(
                    entry.name.len() + size_of_val(entry.arguments) + size_of_val(entry.facts),
                )
                .ok_or(Error::Limit("library facts"))?;
            self.libraries.entry(entry.name).or_default().push(*entry);
        }
        Ok(self)
    }

    pub(crate) fn library(
        &self,
        c: &Constants<'_>,
        a: &mut Arena,
        name: &str,
        args: &[Value],
    ) -> Result<Option<Value>> {
        for entry in self.libraries.get(name).into_iter().flatten() {
            if crate::host::arguments_match(c, a, entry.arguments, args)? {
                let facts = entry
                    .facts
                    .iter()
                    .map(|v| v.value(c, a))
                    .collect::<Result<Vec<_>>>()?;
                if measures(name) {
                    return measurement(c, a, name, &facts).map(Some);
                }
                return crate::builtins::standard::resolve(c, a, name, args, &facts).map(Some);
            }
        }
        match self.pure {
            Some(host) if measures(name) => measured(c, a, host, name, args),
            _ => Ok(None),
        }
    }

    #[inline]
    pub(crate) fn handles(&self, op: u8) -> bool {
        let word = usize::from(op / 64);
        (self.answered[word] | self.supplied[word]) >> (op % 64) & 1 != 0
    }

    fn note(&mut self, op: u8) {
        if self.answers(op) {
            self.answered[usize::from(op / 64)] |= 1 << (op % 64);
        } else {
            self.answered[usize::from(op / 64)] &= !(1 << (op % 64));
        }
    }

    fn answers(&self, op: u8) -> bool {
        op == 55 && self.integers.is_some()
            || op == 106 && self.symbols.is_some()
            || matches!(op, 13 | 61)
                && (self.lookup.is_some()
                    || !self.strings.is_empty()
                    || self.translations.as_ref().is_some_and(|t| !t.0.is_empty()))
            || self.facts.contains_key(&op)
    }

    fn hosted(
        &self,
        c: &Constants<'_>,
        a: &mut Arena,
        req: Request<'_>,
    ) -> Result<Option<Value>> {
        if self.lookup.is_some() && matches!(req.opcode, 13 | 61) {
            return self.localize(c, a, req).map(Some);
        }
        if req.opcode == 106
            && let Some(draws) = self.symbols
            && let Some(&Value::String(id)) = req.arguments.first()
        {
            let values = Values { constants: c, arena: a };
            return Ok(Some(Value::Bool(draws(values.string(id)?))));
        }
        let Some(host) = self
            .library_host
            .as_ref()
            .filter(|_| self.supplied(req.opcode))
        else {
            return Ok(None);
        };
        let mut call = crate::host::LibraryCall::new(c, a);
        host.builtin(req.opcode, req.arguments, &mut call)?;
        Ok(call.taken())
    }

    fn localize(&self, c: &Constants<'_>, a: &mut Arena, req: Request<'_>) -> Result<Value> {
        let v = Values {
            constants: c,
            arena: a,
        };
        let first = req.arguments.first().copied().unwrap_or(Value::Null);
        let mut args = Vec::with_capacity(req.arguments.len() + 1);
        let lookup = |key: &str| self.translated_text(key);
        if let Some(formatting) = &self.formatting
            && (req.opcode == 61 || req.arguments.len() > 1)
        {
            let mut key = v.text(first)?;
            let mut values = Vec::with_capacity(req.arguments.len());
            let mut skip = 1;
            if req.opcode == 61 {
                let (Value::String(_), Some(n)) =
                    (first, req.arguments.get(1).and_then(|&n| v.integer(n)))
                else {
                    return Ok(Value::Null);
                };
                if !key.ends_with("_other") {
                    key.push_str("_other");
                }
                values.push(Value::Int(n));
                skip = 2;
            }
            values.extend(req.arguments.iter().skip(skip).copied());
            let v = Values {
                constants: c,
                arena: a,
            };
            if let Some(text) = formatting(v, &key, &values) {
                return a.string(text);
            }
        }
        let v = Values {
            constants: c,
            arena: a,
        };
        let (template, skip) = if req.opcode == 61 {
            let (Value::String(id), Some(n)) =
                (first, req.arguments.get(1).and_then(|&n| v.integer(n)))
            else {
                return Ok(Value::Null);
            };
            let name = v.string(id)?;
            let base = name.strip_suffix("_other").unwrap_or(name);
            let singular = format!("{base}_one");
            let other = format!("{base}_other");
            args.push(Value::Int(n));
            let one = if n.unsigned_abs() == 1 {
                lookup(&singular).filter(|s| *s != singular)
            } else {
                None
            };
            (one.or_else(|| lookup(&other)).unwrap_or(other), 2)
        } else {
            let key = v.text(first)?;
            (lookup(&key).unwrap_or(key), 1)
        };
        if template.len() > STRING_BYTES {
            return Ok(Value::Null);
        }
        let format = a.string(template)?;
        if req.opcode == 13 && req.arguments.len() == 1 {
            return Ok(format);
        }
        args.insert(0, format);
        args.extend(req.arguments.iter().skip(skip).copied());
        crate::builtin_table::call(c, a, 48, &args)
    }
}

fn exact(side: f64) -> Value {
    if side.round() == side && side < 1e9 {
        Value::Int(side as i64)
    } else {
        Value::Double(side)
    }
}

pub fn asks_letters(name: &str) -> bool {
    measures(name) || text_rows::answers(name)
}

pub use crate::builtins::text_rows::{
    InkBounds, LIMITS, TextLimits, container_room, ink_scale, line_limit, outline, positive_width,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TextMeasurement {
    pub drawing: bool,
    pub rounded: bool,
    pub shape: bool,
}

impl TextMeasurement {
    pub fn new(name: &str, spans: bool, rendered: bool) -> Option<Self> {
        let (drawing, rounded) = match name {
            "text.measure" => (false, true),
            "text.size" => (false, false),
            "text.drawingSize" => (true, false),
            _ => return None,
        };
        Some(Self { drawing, rounded, shape: spans && !drawing && (!rendered || !rounded) })
    }

    #[inline]
    pub fn width(self, width: f64, height: f64, lines: i64) -> Option<f64> {
        if !width.is_finite() || !height.is_finite() || width < 0. || height < 0. || lines < 0 {
            return None;
        }
        Some(if self.rounded { width.ceil() } else { width })
    }
}

fn measures(name: &str) -> bool {
    TextMeasurement::new(name, false, false).is_some()
}

fn measured(
    c: &Constants<'_>,
    a: &mut Arena,
    host: &dyn crate::host::PureHost,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>> {
    let v = Values {
        constants: c,
        arena: a,
    };
    let text = text_rows::source(v, args)?;
    let bounded = !TextMeasurement::new(name, false, false).ok_or(Error::InvalidReference)?.drawing;
    let query = text_rows::query(v, name, if bounded { args } else { &args[..args.len().min(2)] });
    let measured = match host.text_facts(&query) {
        Some(crate::host::TextFacts::Size(size, lines)) => Some((size, lines)),
        _ => host.text_size(&text, query.max_width, query.line_limit),
    };
    let Some((size, lines)) = measured else {
        return Ok(None);
    };
    let (size, lines) = if text.is_empty() {
        ([0.; 2], 0)
    } else {
        (size, lines)
    };
    let facts = [
        Value::Double(size[0]),
        Value::Double(size[1]),
        Value::Int(lines),
    ];
    measurement(c, a, name, &facts[..if bounded { 3 } else { 2 }]).map(Some)
}

fn measurement(c: &Constants<'_>, a: &mut Arena, name: &str, facts: &[Value]) -> Result<Value> {
    let [width, height, rest @ ..] = facts else {
        return Err(Error::InvalidReference);
    };
    let values = Values {
        constants: c,
        arena: a,
    };
    let plan = TextMeasurement::new(name, false, false).ok_or(Error::InvalidReference)?;
    let count = match (plan.drawing, rest) {
        (true, []) => 0,
        (false, [Value::Int(lines)]) => *lines,
        _ => return Err(Error::InvalidReference),
    };
    let height = values.double(*height).ok_or(Error::InvalidReference)?;
    let width = plan.width(values.double(*width).ok_or(Error::InvalidReference)?, height, count)
        .ok_or(Error::InvalidReference)?;
    let result = [Value::Double(width), Value::Double(height), Value::Int(count)];
    a.list(&result[..if plan.drawing { 2 } else { 3 }])
}

fn clusters(input: &[(u32, u32, bool)]) -> Result<Vec<Cluster>> {
    if input.len() > STRING_BYTES {
        return Err(Error::Limit("grapheme reply"));
    }
    Ok(input
        .iter()
        .map(|&(end, spelling, whitespace)| Cluster {
            end,
            spelling,
            whitespace,
        })
        .collect())
}

fn answer(
    c: &Constants<'_>,
    a: &mut Arena,
    facts: Answer<'_>,
    remaining: &mut usize,
) -> Result<Reply> {
    let mut charge = |size: usize| -> Result<()> {
        *remaining = remaining
            .checked_sub(size)
            .ok_or(Error::Limit("environment answer bytes"))?;
        Ok(())
    };
    match facts {
        Answer::Value(_) => charge(size_of::<Value>())?,
        Answer::Format(items) => charge(size_of_val(items))?,
        Answer::Graphemes(source, part) => {
            charge(size_of_val(source))?;
            charge(size_of_val(part))?;
        }
        Answer::Emoji(bytes) => charge(bytes.len())?,
        Answer::Canonical(pairs) => {
            charge(size_of_val(pairs))?;
            for (source, canonical) in pairs {
                charge(source.len())?;
                charge(canonical.len())?;
            }
        }
    }
    Ok(match facts {
        Answer::Value(input) => Reply::Value(input.value(c, a)?),
        Answer::Format(items) if items.len() <= COLLECTION_LIMIT => {
            Reply::Format(items.iter().map(|v| v.value(c, a)).collect::<Result<_>>()?)
        }
        Answer::Graphemes(source, part) => Reply::Graphemes(clusters(source)?, clusters(part)?),
        Answer::Emoji(bytes) if bytes.len() <= STATE_BYTES => Reply::Emoji(bytes.to_vec()),
        Answer::Canonical(pairs) if pairs.len() <= COLLECTION_LIMIT => {
            if pairs
                .iter()
                .any(|(k, v)| k.len() > STRING_BYTES || v.len() > STRING_BYTES)
            {
                return Err(Error::Limit("Unicode forms"));
            }
            Reply::Canonical(Forms::new(
                pairs.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())),
            )?)
        }
        _ => return Err(Error::Limit("environment answer")),
    })
}

fn checked_answer(
    c: &Constants<'_>,
    a: &mut Arena,
    op: u8,
    facts: Answer<'_>,
    remaining: &mut usize,
) -> Result<Reply> {
    if matches!(op, 13 | 61) && !matches!(facts, Answer::Value(Input::Text(_) | Input::Null)) {
        return Err(Error::InvalidReference);
    }
    answer(c, a, facts, remaining)
}

impl Host for &Environment<'_> {
    fn integer_format(&self) -> Option<&LocaleInteger> {
        self.integers.filter(|_| !self.facts.contains_key(&55))
    }

    fn provides_localization(&self) -> bool {
        self.handles(13) || self.handles(61)
    }
    fn observes_seeds(&self) -> bool {
        self.handles(40)
    }

    fn resolve(
        &mut self,
        c: &Constants<'_>,
        a: &mut Arena,
        requests: &[Request<'_>],
        out: &mut Vec<Reply>,
    ) -> Result<()> {
        let mut remaining = STATE_BYTES;
        let mut missing = Vec::new();
        let mut positions = Vec::new();
        for &req in requests {
            let mut matched = None;
            if let Some(entries) = self.facts.get(&req.opcode) {
                for fact in entries {
                    if crate::host::arguments_match(c, a, fact.arguments, req.arguments)? {
                        matched = Some(fact.answer);
                        break;
                    }
                }
            }
            out.push(match matched {
                Some(facts) => checked_answer(c, a, req.opcode, facts, &mut remaining)?,
                None if let Some(value) = self.hosted(c, a, req)? => Reply::Value(value),
                None if self.supplied(req.opcode) => {
                    missing.push(Query {
                        opcode: req.opcode,
                        arguments: req.arguments,
                    });
                    positions.push(out.len());
                    Reply::Value(Value::Null)
                }
                None if matches!(req.opcode, 13 | 61) => Reply::Value(self.localize(c, a, req)?),
                None if crate::text_facts::supported(req.opcode) => crate::text_facts::reply(
                    Values {
                        constants: c,
                        arena: a,
                    },
                    req.opcode,
                    req.arguments,
                    &mut remaining,
                )?,
                None => return Err(Error::Unsupported("missing environment answer")),
            });
        }
        if !missing.is_empty() {
            let provider = self.provider.as_ref().ok_or(Error::InvalidReference)?.host();
            let values = Values {
                constants: c,
                arena: a,
            };
            if let Some(formats) = provider.formats(values, &missing)? {
                return formats.import(c, a, &missing, &positions, out, remaining);
            }
            let answers = provider.resolve(values, &missing)?;
            if answers.len() != missing.len() {
                return Err(Error::InvalidReference);
            }
            for ((req, index), reply) in missing.into_iter().zip(positions).zip(answers) {
                out[index] = checked_answer(c, a, req.opcode, reply, &mut remaining)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod image_size_tests {
    use super::*;
    use crate::host::PureHost;

    #[test]
    fn a_host_that_words_a_key_itself_gets_the_arguments() {
        let c = Constants::default();
        let mut arena = Arena::default();
        let env = Environment::default()
            .with_translation_lookup(|key| Some(match key {
                "item_other" => "%d items",
                _ => key,
            }.to_owned()))
            .with_translation_formatting(|values, key, args| match (key, args) {
                ("votes", &[n]) | ("item_other", &[n]) if values.integer(n) == Some(87) => {
                    Some(format!("{key} 87"))
                }
                _ => None,
            });
        for (opcode, key, count, expected) in [
            (13, "votes", 87, "votes 87"),
            (61, "item", 87, "item_other 87"),
            (61, "item", 3, "3 items"),
        ] {
            let name = arena.string(key.to_owned()).unwrap();
            let req = Request { opcode, arguments: &[name, Value::Int(count)] };
            let label = env.localize(&c, &mut arena, req).unwrap();
            let values = Values { constants: &c, arena: &arena };
            assert_eq!(values.text(label).unwrap(), expected);
        }
    }

    #[test]
    fn hosted_translations_use_raw_templates_and_rust_arguments() {
        let c = Constants::default();
        let mut arena = Arena::default();
        let env = Environment::default()
            .with_fact_host(&[13, 61], &Pictures)
            .with_translation_lookup(|key| Some(match key {
                "hello" => "Hello, %@!",
                "item_one" => "%d item",
                "item_other" => "%d items",
                "day_other" => "%d d",
                _ => key,
            }.to_owned()));
        let name = arena.string("hello".to_owned()).unwrap();
        let req = Request { opcode: 13, arguments: &[name] };
        let label = env.localize(&c, &mut arena, req).unwrap();
        let values = Values { constants: &c, arena: &arena };
        assert_eq!(values.text(label).unwrap(), "Hello, %@!");
        let who = arena.string("World".to_owned()).unwrap();
        for (opcode, key, arg, expected) in [
            (13, "hello", who, "Hello, World!"),
            (61, "item", Value::Int(1), "1 item"),
            (61, "item_other", Value::Int(2), "2 items"),
            (61, "day", Value::Int(1), "1 d"),
        ] {
            let name = arena.string(key.to_owned()).unwrap();
            let req = Request { opcode, arguments: &[name, arg] };
            let mut answers = Vec::new();
            crate::builtins::batch::evaluate(&c, &mut arena, &[req], &mut &env, &mut answers).unwrap();
            let values = Values { constants: &c, arena: &arena };
            assert_eq!(values.text(answers[0]).unwrap(), expected);
        }
    }

    struct Pictures;

    impl FactHost for Pictures {
        fn resolve(&self, _: Values<'_>, queries: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
            Ok(vec![Answer::Value(Input::Bool(false)); queries.len()])
        }
    }

    #[test]
    fn symbol_availability_uses_the_drawing_host_before_the_locale_host() {
        let c = Constants::default();
        let mut arena = Arena::default();
        let screen = Environment::default().with_symbols(&|name| name == "star.fill");
        assert!(screen.handles(106));
        let env = screen.with_fact_host(&[106], &Pictures);
        for (name, available) in [("star.fill", true), ("missing", false)] {
            let value = Input::Text(name).value(&c, &mut arena).unwrap();
            let request = Request { opcode: 106, arguments: &[value] };
            let mut answers = Vec::new();
            crate::builtins::batch::evaluate(&c, &mut arena, &[request], &mut &env, &mut answers).unwrap();
            assert_eq!(answers, [Value::Bool(available)]);
        }
    }

    #[test]
    fn the_answered_builtins_are_those_of_every_source() {
        let texts: Vec<_> = LocaleInteger::samples().map(|n| n.to_string()).collect();
        let texts: Vec<_> = texts.iter().map(String::as_str).collect();
        let integers = LocaleInteger::new(0, 0, "", &texts).unwrap();
        let symbols = |_: &str| true;
        let facts = [0, 13, 63, 64, 112].map(|opcode| Fact { opcode, arguments: &[], answer: Answer::Value(Input::Null) });
        let translations = |pairs: &[(&str, &str)]| std::sync::Arc::new(Translations::new(pairs.iter().copied()).unwrap());
        for choice in 0..512u32 {
            let has = |bit: u32| choice >> bit & 1 != 0;
            let strings: &[_] = if has(0) { &[("a", "b")] } else { &[] };
            let facts = if has(1) { &facts[..] } else { &[] };
            let mut environment = Environment::new(strings, facts).unwrap();
            let mut supplied: &[u8] = &[];
            if has(2) {
                environment = environment.with_translations(translations(&[("a", "b")]));
            }
            if has(3) {
                environment = environment.with_translations(translations(&[]));
            }
            if has(4) {
                environment = environment.with_translation_lookup(|_| None);
            }
            if has(5) {
                environment = environment.with_integer_format(&integers);
            }
            if has(6) {
                environment = environment.with_symbols(&symbols);
            }
            if has(7) {
                supplied = &[1, 13, 64, 200, 255];
                environment = environment.with_fact_host(supplied, &Pictures);
            }
            if has(8) {
                supplied = &[55, 127, 128];
                environment = environment.with_owned_fact_host(supplied, std::sync::Arc::new(Pictures));
            }
            let translated = has(0) || has(4) || has(2) && !has(3);
            for op in 0..=255 {
                let expected = facts.iter().any(|fact| fact.opcode == op)
                    || supplied.contains(&op)
                    || matches!(op, 13 | 61) && translated
                    || op == 55 && has(5)
                    || op == 106 && has(6);
                assert_eq!(environment.handles(op), expected, "{choice} {op}");
            }
        }
    }

    impl PureHost for Pictures {
        fn reply(&self, name: &str, values: Values<'_>, args: &[Value]) -> Result<Option<Input<'_>>> {
            assert_eq!(name, "image.size");
            Ok(match values.text(args[0])?.as_str() {
                "recorded" => Some(Input::List(&[Input::Int(6), Input::Double(2.5)])),
                "empty" => Some(Input::Null),
                _ => None,
            })
        }

        fn image_size(&self, name: &str) -> Option<[f64; 2]> {
            match name {
                "catalog" => Some([24., 36.5]),
                "invalid" => Some([f64::NAN, 30.]),
                "negative" => Some([40., -1.]),
                "recorded" | "empty" => unreachable!(),
                _ => None,
            }
        }
    }

    #[test]
    fn only_unscripted_image_sizes_use_valid_catalog_dimensions() {
        let c = Constants::default();
        let mut arena = Arena::default();
        let env = Environment::default().with_pure_host(&Pictures);
        for (key, expected) in [
            ("recorded", Some([Value::Int(6), Value::Double(2.5)])),
            ("catalog", Some([Value::Int(24), Value::Double(36.5)])),
            ("invalid", None),
            ("negative", None),
            ("missing", None),
            ("empty", None),
        ] {
            let name = Input::Text(key).value(&c, &mut arena).unwrap();
            let value = env.image_size(&c, &mut arena, &[name]).unwrap();
            if let Some(sides) = expected {
                let Value::List(range) = value else { panic!() };
                let values = Values { constants: &c, arena: &arena };
                assert_eq!(values.list(range).unwrap(), sides);
            } else {
                assert_eq!(value, Value::Null);
            }
        }
    }
}
