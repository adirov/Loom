use crate::wire::{Val, decode_core, decode_packets, parse_json, with_inputs};
use loom_runtime::{
    access::AccessHost,
    binary::DecodeProfile,
    document::decode,
    environment::{Answer, Environment, FactHost, FormatBatch, Query, Translations},
    host::{Kind, LibraryCall, LibraryHost, NamedBinding, PureHost, SourceHost},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Trust, Value},
    session::Input,
    values::{Error, Result as RuntimeResult, STATE_BYTES, VALUE_DEPTH, Values},
};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

const LOCALE_OPCODES: &[u8] = &[
    55, 56, 57, 58, 59, 60, 66, 67, 75, 81, 82, 83, 84, 85, 86, 87, 102, 103, 106,
];

pub const GRAPHEME_FACT_OPCODES: &[u8] = &[0, 11, 20, 24, 31, 32, 33, 46, 47, 74, 96];

pub const ALL_FACT_OPCODES: &[u8] = &[
    0, 11, 20, 24, 31, 32, 33, 46, 47, 55, 56, 57, 58, 59, 60, 66, 67, 74, 75, 81, 82, 83, 84, 85,
    86, 87, 96, 102, 103, 106,
];

const STANDARD_NAMES: &[&str] = &[
    "scroll.to",
    "scroll.by",
    "scroll.toOffset",
    "scroll.reveal",
    "p2d.push",
    "p2d.velocity",
    "p2d.spin",
    "p2d.place",
    "p2d.gravity",
    "p2d.wake",
    "p2d.reset",
    "p2d.motor",
    "p2d.force",
    "p2d.torque",
    "p2d.input",
    "time.cancelAwaits",
    "format.bytes",
    "format.duration",
    "format.number",
    "format.dateTime",
    "format.time",
    "format.double",
    "text.withoutEmoji",
    "text.glyphCount",
    "text.rightToLeft",
    "text.trimCharacters",
    "text.double",
    "text.digits",
    "text.number",
    "format.percent",
    "format.languageName",
    "format.regionName",
    "format.scriptName",
    "time.dateParts",
    "text.drawingSize",
    "format.currency",
    "text.find",
    "text.measure",
    "text.size",
    "text.replacing",
    "time.dayStart",
    "time.tzOffset",
];

pub fn is_standard(name: &str) -> bool {
    STANDARD_NAMES.contains(&name)
}

#[derive(Default)]
pub struct CellsHost;

impl AccessHost for CellsHost {}

impl TextHost for CellsHost {
    fn text(&mut self, item: TextItem<'_>, max_width: f64) -> TextAnswer {
        let columns = ((max_width.clamp(0.0, 8e6) / 8.0) as usize).clamp(1, 1_000_000);
        let (mut rows, mut longest) = (0usize, 0usize);
        for line in item.text.split('\n') {
            let count = line.encode_utf16().count();
            rows += count.div_ceil(columns).max(1);
            longest = longest.max(count);
        }
        if item.line_limit > 0 {
            rows = rows.min(item.line_limit as usize);
        }
        TextAnswer {
            size: Size {
                width: columns.min(longest) as f64 * 8.0,
                height: rows as f64 * 16.0,
            },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 16.0,
            height: 16.0,
        }
    }
}

struct LocaleProcess {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Drop for LocaleProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct CombinedFactHost {
    program: Option<PathBuf>,
    dyld: Option<PathBuf>,
    process: Mutex<Option<LocaleProcess>>,
    locale_cache: Mutex<HashMap<String, Vec<u8>>>,
    clusters: Mutex<HashMap<String, &'static [(u32, u32, bool)]>>,
}

impl CombinedFactHost {
    pub fn new(program: Option<PathBuf>, dyld: Option<PathBuf>) -> Self {
        Self {
            program,
            dyld,
            process: Mutex::new(None),
            locale_cache: Mutex::new(HashMap::new()),
            clusters: Mutex::new(HashMap::new()),
        }
    }

    fn start(&self) -> RuntimeResult<LocaleProcess> {
        let program = self
            .program
            .as_ref()
            .ok_or(Error::Unsupported("locale host"))?;
        let mut cmd = Command::new(program);
        cmd.arg("locale")
            .env("TZ", "UTC")
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dyld) = &self.dyld {
            cmd.env("DYLD_LIBRARY_PATH", dyld);
        }
        let mut child = cmd
            .spawn()
            .map_err(|_| Error::Unsupported("locale host spawn"))?;
        let input = child.stdin.take().ok_or(Error::InvalidReference)?;
        let output = BufReader::new(child.stdout.take().ok_or(Error::InvalidReference)?);
        Ok(LocaleProcess {
            child,
            input,
            output,
        })
    }

    fn query_raw(&self, request: &str) -> RuntimeResult<Vec<u8>> {
        if let Ok(cache) = self.locale_cache.lock()
            && let Some(hit) = cache.get(request)
        {
            return Ok(hit.clone());
        }
        let mut guard = self.process.lock().map_err(|_| Error::InvalidReference)?;
        if guard.is_none() {
            *guard = Some(self.start()?);
        }
        let proc = guard.as_mut().ok_or(Error::InvalidReference)?;
        let io_err = |_| Error::Unsupported("locale host io");
        if proc.input.write_all(request.as_bytes()).is_err() {
            *guard = None;
            return Err(Error::Unsupported("locale host write"));
        }
        let mut size = [0u8; 4];
        if proc.output.read_exact(&mut size).is_err() {
            *guard = None;
            return Err(Error::Unsupported("locale host read"));
        }
        let n = u32::from_le_bytes(size) as usize;
        if n > STATE_BYTES {
            *guard = None;
            return Err(Error::Limit("locale reply"));
        }
        let mut packet = vec![0u8; n];
        proc.output.read_exact(&mut packet).map_err(io_err)?;
        drop(guard);
        if let Ok(mut cache) = self.locale_cache.lock()
            && cache.len() < 16_384
        {
            cache.insert(request.to_owned(), packet.clone());
        }
        Ok(packet)
    }
}

fn quoted(text: &mut String, prefix: &str, value: &str) {
    text.push('"');
    text.push_str(prefix);
    for ch in value.chars() {
        match ch {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            '\0'..='\x1f' => write!(text, "\\u{:04x}", ch as u32).unwrap(),
            _ => text.push(ch),
        }
    }
    text.push('"');
}

fn encode_locale_arg(values: Values<'_>, value: Value, text: &mut String, depth: usize) -> RuntimeResult<()> {
    if depth > VALUE_DEPTH || text.len() > STATE_BYTES * 3 {
        return Err(Error::Limit("locale query"));
    }
    match value {
        Value::Null => text.push_str("null"),
        Value::Int(n) => write!(text, "\"i{n}\"").unwrap(),
        Value::Double(n) => write!(text, "\"d{:x}\"", n.to_bits()).unwrap(),
        Value::Bool(b) => text.push_str(if b { "true" } else { "false" }),
        Value::String(id) => quoted(text, "s", values.string(id)?),
        Value::List(id) => {
            text.push('[');
            for (i, &item) in values.list(id)?.iter().enumerate() {
                if i > 0 {
                    text.push(',');
                }
                encode_locale_arg(values, item, text, depth + 1)?;
            }
            text.push(']');
        }
        Value::Record(id) => {
            text.push('{');
            let (keys, items) = values.record(id)?;
            for (i, (&key, &item)) in keys.iter().zip(items).enumerate() {
                if i > 0 {
                    text.push(',');
                }
                quoted(text, "", values.string(key)?);
                text.push(':');
                encode_locale_arg(values, item, text, depth + 1)?;
            }
            text.push('}');
        }
        Value::Spans(_) => return Err(Error::InvalidReference),
    }
    Ok(())
}

fn decode_format_batch(packet: &[u8], count: usize) -> RuntimeResult<FormatBatch> {
    let (val, rest) = decode_core(packet).map_err(|_| Error::InvalidReference)?;
    if !rest.is_empty() {
        return Err(Error::InvalidReference);
    }
    let Some(rows) = val.as_list() else {
        return Err(Error::InvalidReference);
    };
    if rows.len() != count {
        return Err(Error::InvalidReference);
    }
    let mut batch = FormatBatch::default();
    for row in rows {
        let Some(fields) = row.as_list() else {
            return Err(Error::InvalidReference);
        };
        if fields.len() > 9 {
            return Err(Error::InvalidReference);
        }
        with_inputs(fields, |inputs| batch.push(inputs))?;
    }
    Ok(batch)
}

fn compute_clusters(text: &str) -> &'static [(u32, u32, bool)] {
    let mut found: Vec<(u32, u32, bool)> = Vec::new();
    let mut joins = false;
    for (at, c) in text.char_indices() {
        let end = (at + c.len_utf8()) as u32;
        let extends = matches!(c as u32, 0x300..=0x36f | 0x200d | 0xfe0f | 0x1f3fb..=0x1f3ff);
        match found.last_mut() {
            Some(last) if extends || joins => last.0 = end,
            _ => found.push((end, c as u32, c.is_whitespace())),
        }
        joins = c == '\u{200d}';
    }
    Vec::leak(found)
}

impl FactHost for CombinedFactHost {
    fn formats(&self, values: Values<'_>, queries: &[Query<'_>]) -> RuntimeResult<Option<FormatBatch>> {
        if self.program.is_none() || !queries.iter().all(|q| LOCALE_OPCODES.contains(&q.opcode)) {
            return Ok(None);
        }
        let mut request = String::from("[");
        for (i, query) in queries.iter().enumerate() {
            if i > 0 {
                request.push(',');
            }
            write!(&mut request, "[{}", query.opcode).unwrap();
            for &arg in query.arguments {
                request.push(',');
                encode_locale_arg(values, arg, &mut request, 0)?;
            }
            request.push(']');
        }
        request.push_str("]\n");
        let packet = self.query_raw(&request)?;
        decode_format_batch(&packet, queries.len()).map(Some)
    }

    fn resolve(&self, values: Values<'_>, queries: &[Query<'_>]) -> RuntimeResult<Vec<Answer<'_>>> {
        let mut known = self.clusters.lock().map_err(|_| Error::PageFault)?;
        let mut of = |value: Option<&Value>| -> RuntimeResult<&'static [(u32, u32, bool)]> {
            let Some(&Value::String(id)) = value else {
                return Ok(&[]);
            };
            let text = values.string(id)?;
            if text.len() > 2048 {
                return Ok(&[]);
            }
            if let Some(&found) = known.get(text) {
                return Ok(found);
            }
            if known.len() >= 8192 {
                return Ok(&[]);
            }
            let found = compute_clusters(text);
            known.insert(text.to_owned(), found);
            Ok(found)
        };
        let mut answers = Vec::with_capacity(queries.len());
        for q in queries {
            answers.push(Answer::Graphemes(
                of(q.arguments.first())?,
                of(q.arguments.get(1))?,
            ));
        }
        Ok(answers)
    }
}

pub struct SharedResources {
    pub translations: Arc<Translations>,
    pub facts: Arc<CombinedFactHost>,
}

impl SharedResources {
    pub fn load(strings_path: Option<&Path>, locale_program: Option<PathBuf>, dyld: Option<PathBuf>) -> Result<Self, String> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        if let Some(path) = strings_path
            && path.exists()
        {
            let bytes = std::fs::read(path).map_err(|e| format!("read strings: {e}"))?;
            if !bytes.is_empty() {
                let (val, _) = decode_core(&bytes)?;
                if let Some(fields) = val.as_record() {
                    for (k, v) in fields {
                        if let Some(text) = v.as_str() {
                            pairs.push((k.clone(), text.to_owned()));
                        }
                    }
                }
            }
        }
        let borrowed: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let translations = Translations::new(borrowed)
            .map_err(|e| format!("translations: {e:?}"))?;
        Ok(Self {
            translations: Arc::new(translations),
            facts: Arc::new(CombinedFactHost::new(locale_program, dyld)),
        })
    }
}

#[derive(Clone, Debug)]
pub struct RecordedStep {
    pub op: String,
    pub arg: Val,
}

#[derive(Clone, Debug)]
pub struct ScenarioData {
    pub width: f64,
    pub height: f64,
    pub dark: bool,
    pub rtl: bool,
    pub translations: Vec<(String, String)>,
    pub initial_state: Vec<(String, Val)>,
    pub recorded_steps: Vec<RecordedStep>,
    pub pure_replies: BTreeMap<String, Vec<(Vec<Val>, Val)>>,
    pub source_initials: BTreeMap<String, Vec<Option<Val>>>,
    pub source_publishes: BTreeMap<String, Vec<Vec<(f64, Val)>>>,
    pub async_answers: BTreeMap<String, Vec<(f64, Result<Val, Val>)>>,
    pub action_replies: BTreeMap<String, Vec<Vec<(f64, String, Vec<Val>)>>>,
    pub list_samples: BTreeMap<String, Vec<Val>>,
}

pub struct LoadedPage {
    pub loomb: Vec<u8>,
    pub functions: Vec<String>,
    pub scenarios: Vec<ScenarioData>,
}

fn delay_ms(val: &Val) -> f64 {
    val.field("delayMs")
        .and_then(Val::as_f64)
        .unwrap_or(0.0)
        .clamp(0.0, 3_600_000.0)
}

fn collect_list_samples(fields: &[(String, Val)], out: &mut BTreeMap<String, Vec<Val>>) {
    for (k, v) in fields {
        if let Some(items) = v.as_list() {
            let bucket = out.entry(k.clone()).or_default();
            for item in items.iter().take(16) {
                if bucket.len() < 32 && !item.has_spans() {
                    bucket.push(item.clone());
                }
            }
        }
    }
}

fn parse_hosts_and_steps(
    hosts_bytes: &[u8],
    steps_bytes: &[u8],
) -> Result<Vec<ScenarioData>, String> {
    let host_packets = decode_packets(hosts_bytes)?;
    let step_packets = decode_packets(steps_bytes)?;
    if !step_packets.len().is_multiple_of(2) {
        return Err("odd step packet count".into());
    }
    let total_steps = step_packets.len() / 2;
    let mut step_cursor = 0usize;
    let mut scenarios = Vec::new();
    for header in host_packets {
        let (root, _) = decode_core(&header)?;
        let Some(fields) = root.as_list() else {
            return Err("invalid host header".into());
        };
        if fields.len() < 6 {
            return Err("short host header".into());
        }
        let n = fields[0].as_int().unwrap_or(0).max(0) as usize;
        let width = fields[1].as_f64().unwrap_or(400.0);
        let height = fields[2].as_f64().unwrap_or(700.0);
        let dark = fields[3].as_bool().unwrap_or(false);
        let rtl = fields[5].as_bool().unwrap_or(false);
        let mut translations = Vec::new();
        if let Some(extra) = fields.get(6).and_then(Val::as_record) {
            for (k, v) in extra {
                if let Some(text) = v.as_str() {
                    translations.push((k.clone(), text.to_owned()));
                }
            }
        }
        let mut pure_replies: BTreeMap<String, Vec<(Vec<Val>, Val)>> = BTreeMap::new();
        let mut source_initials: BTreeMap<String, Vec<Option<Val>>> = BTreeMap::new();
        let mut source_publishes: BTreeMap<String, Vec<Vec<(f64, Val)>>> = BTreeMap::new();
        let mut async_answers: BTreeMap<String, Vec<(f64, Result<Val, Val>)>> = BTreeMap::new();
        let mut action_replies: BTreeMap<String, Vec<Vec<(f64, String, Vec<Val>)>>> =
            BTreeMap::new();
        if let Some(calls) = fields[4].as_list() {
            for call in calls {
                let Some(parts) = call.as_list() else {
                    continue;
                };
                if parts.len() < 5 {
                    continue;
                }
                let Some(name) = parts[0].as_str() else {
                    continue;
                };
                let Some(kind) = parts[1].as_str() else {
                    continue;
                };
                let args = parts[2].as_list().unwrap_or(&[]).to_vec();
                let present = parts[3].as_bool().unwrap_or(false);
                let value = parts[4].strip_spans();
                let raw = parts.get(5).cloned().unwrap_or(Val::Null);
                match kind {
                    "pure" => {
                        pure_replies
                            .entry(name.to_owned())
                            .or_default()
                            .push((args, value));
                    }
                    "source" => {
                        source_initials
                            .entry(name.to_owned())
                            .or_default()
                            .push(present.then_some(value));
                        let mut pubs = Vec::new();
                        if let Some(items) = raw.field("publish").and_then(Val::as_list) {
                            for item in items {
                                if let Some(val) = item.field("value") {
                                    pubs.push((delay_ms(item), val.strip_spans()));
                                }
                            }
                        }
                        if !pubs.is_empty() {
                            source_publishes
                                .entry(name.to_owned())
                                .or_default()
                                .push(pubs);
                        }
                    }
                    "async" => {
                        let answer = match raw.field("error") {
                            Some(err) => Err(err.strip_spans()),
                            None => Ok(if present { value } else { Val::Null }),
                        };
                        async_answers
                            .entry(name.to_owned())
                            .or_default()
                            .push((delay_ms(&raw), answer));
                    }
                    "action" => {
                        let mut list = Vec::new();
                        let mut push_item = |item: &Val| {
                            if let Some(mut handler) =
                                item.field("handler").and_then(Val::as_str).map(str::to_owned)
                            {
                                if handler == "$event"
                                    && let Some(first) = args.first().and_then(Val::as_str)
                                {
                                    handler = first.to_owned();
                                }
                                let hargs = item
                                    .field("args")
                                    .and_then(Val::as_list)
                                    .map(|a| a.iter().map(Val::strip_spans).collect())
                                    .unwrap_or_default();
                                list.push((delay_ms(item), handler, hargs));
                            }
                        };
                        if let Some(item) = raw.field("reply") {
                            push_item(item);
                        }
                        if let Some(items) = raw.field("replies").and_then(Val::as_list) {
                            for item in items {
                                push_item(item);
                            }
                        }
                        if !list.is_empty() {
                            action_replies
                                .entry(name.to_owned())
                                .or_default()
                                .push(list);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut initial_state = Vec::new();
        let mut recorded_steps = Vec::new();
        let mut list_samples = BTreeMap::new();
        for local_i in 0..n {
            if step_cursor >= total_steps {
                break;
            }
            let cmd_bytes = &step_packets[step_cursor * 2];
            step_cursor += 1;
            let (op_val, rest) = decode_core(cmd_bytes)?;
            let (arg_val, _) = decode_core(rest)?;
            let op = op_val.as_str().unwrap_or("").to_owned();
            if local_i == 0 && op == "open" {
                if let Some(fields) = arg_val.as_record() {
                    initial_state = fields
                        .iter()
                        .map(|(k, v)| (k.clone(), v.strip_spans()))
                        .collect();
                    collect_list_samples(&initial_state, &mut list_samples);
                }
            } else {
                if op == "set"
                    && let Some(fields) = arg_val.as_record()
                {
                    collect_list_samples(fields, &mut list_samples);
                }
                recorded_steps.push(RecordedStep { op, arg: arg_val });
            }
        }
        scenarios.push(ScenarioData {
            width,
            height,
            dark,
            rtl,
            translations,
            initial_state,
            recorded_steps,
            pure_replies,
            source_initials,
            source_publishes,
            async_answers,
            action_replies,
            list_samples,
        });
    }
    Ok(scenarios)
}

fn load_unrecorded_scenarios(bundle_dir: &Path) -> Vec<ScenarioData> {
    let mut scenarios = Vec::new();
    let mock_path = bundle_dir.join("page.mock.json");
    if let Ok(text) = std::fs::read_to_string(&mock_path)
        && let Ok(val) = parse_json(&text)
    {
        let mut push_one = |obj: &Val| {
            let width = obj.field("width").and_then(Val::as_f64).unwrap_or(400.0);
            let height = obj.field("height").and_then(Val::as_f64).unwrap_or(700.0);
            let dark = obj
                .field("theme")
                .and_then(Val::as_str)
                .is_some_and(|t| t == "dark");
            let rtl = obj
                .field("direction")
                .and_then(Val::as_str)
                .is_some_and(|d| d == "rtl");
            let mut initial_state = Vec::new();
            if let Some(fields) = obj.field("state").and_then(Val::as_record) {
                initial_state = fields
                    .iter()
                    .map(|(k, v)| (k.clone(), v.strip_spans()))
                    .collect();
            }
            let mut list_samples = BTreeMap::new();
            collect_list_samples(&initial_state, &mut list_samples);
            scenarios.push(ScenarioData {
                width,
                height,
                dark,
                rtl,
                translations: Vec::new(),
                initial_state,
                recorded_steps: Vec::new(),
                pure_replies: BTreeMap::new(),
                source_initials: BTreeMap::new(),
                source_publishes: BTreeMap::new(),
                async_answers: BTreeMap::new(),
                action_replies: BTreeMap::new(),
                list_samples,
            });
        };
        if let Some(list) = val.field("scenarios").and_then(Val::as_list) {
            for item in list {
                push_one(item);
            }
        } else {
            push_one(&val);
        }
    }
    if scenarios.is_empty() {
        scenarios.push(ScenarioData {
            width: 400.0,
            height: 700.0,
            dark: false,
            rtl: false,
            translations: Vec::new(),
            initial_state: Vec::new(),
            recorded_steps: Vec::new(),
            pure_replies: BTreeMap::new(),
            source_initials: BTreeMap::new(),
            source_publishes: BTreeMap::new(),
            async_answers: BTreeMap::new(),
            action_replies: BTreeMap::new(),
            list_samples: BTreeMap::new(),
        });
    }
    scenarios
}

fn gunzip_file(path: &Path) -> Result<Vec<u8>, String> {
    let out = Command::new("/usr/bin/gzip")
        .arg("-dc")
        .arg(path)
        .output()
        .map_err(|e| format!("gzip spawn: {e}"))?;
    if !out.status.success() {
        return Err(format!("gzip failed on {}", path.display()));
    }
    Ok(out.stdout)
}

pub fn load_page(bundle_dir: &Path, proj_dir: Option<&Path>) -> Result<LoadedPage, String> {
    let loomb = std::fs::read(bundle_dir.join("page.loomb"))
        .map_err(|e| format!("read page.loomb: {e}"))?;
    let doc = decode(&loomb, DecodeProfile::Bundled).map_err(|e| format!("decode: {e}"))?;
    let functions: Vec<String> = doc
        .functions
        .iter()
        .filter_map(|&id| doc.constants.string(id).map(str::to_owned))
        .collect();
    let mut scenarios = Vec::new();
    if let Some(pdir) = proj_dir {
        let hosts_path = pdir.join("hosts");
        let steps_path = pdir.join("steps.gz");
        if hosts_path.exists() && steps_path.exists() {
            let hosts_bytes =
                std::fs::read(&hosts_path).map_err(|e| format!("read hosts: {e}"))?;
            let steps_bytes = gunzip_file(&steps_path)?;
            if let Ok(parsed) = parse_hosts_and_steps(&hosts_bytes, &steps_bytes)
                && !parsed.is_empty()
            {
                scenarios = parsed;
            }
        }
    }
    if scenarios.is_empty() {
        scenarios = load_unrecorded_scenarios(bundle_dir);
    }
    Ok(LoadedPage {
        loomb,
        functions,
        scenarios,
    })
}

pub struct RuntimeLibrary {
    pure_replies: BTreeMap<String, Vec<(Vec<Val>, Val)>>,
    source_initials: BTreeMap<String, Vec<Option<Val>>>,
    pure_cursor: Mutex<HashMap<String, usize>>,
    source_cursor: Mutex<HashMap<String, usize>>,
    clock: AtomicU64,
    dark: AtomicBool,
}

impl RuntimeLibrary {
    pub fn new(scenario: &ScenarioData) -> Self {
        Self {
            pure_replies: scenario.pure_replies.clone(),
            source_initials: scenario.source_initials.clone(),
            pure_cursor: Mutex::new(HashMap::new()),
            source_cursor: Mutex::new(HashMap::new()),
            clock: AtomicU64::new(0.0f64.to_bits()),
            dark: AtomicBool::new(scenario.dark),
        }
    }

    pub fn set_clock(&self, seconds: f64) {
        self.clock.store(seconds.to_bits(), Ordering::Relaxed);
    }

    pub fn set_dark(&self, dark: bool) {
        self.dark.store(dark, Ordering::Relaxed);
    }

    fn val_matches(recorded: &Val, values: Values<'_>, actual: Value, depth: usize) -> bool {
        if depth > 12 {
            return false;
        }
        match (recorded, actual) {
            (Val::Null, Value::Null) => true,
            (Val::Bool(a), Value::Bool(b)) => *a == b,
            (Val::Int(a), Value::Int(b)) => *a == b,
            (Val::Double(a), Value::Double(b)) => a.to_bits() == b.to_bits(),
            (Val::Int(a), Value::Double(b)) => (*a as f64) == b,
            (Val::Double(a), Value::Int(b)) => *a == (b as f64),
            (Val::Text(a), Value::String(b)) => values.string(b).ok() == Some(a.as_str()),
            (Val::List(a), Value::List(b)) => values.list(b).ok().is_some_and(|items| {
                a.len() == items.len()
                    && a.iter()
                        .zip(items)
                        .all(|(x, &y)| Self::val_matches(x, values, y, depth + 1))
            }),
            (Val::Record(a), Value::Record(b)) => {
                values.record(b).ok().is_some_and(|(keys, items)| {
                    a.len() == keys.len()
                        && keys.iter().zip(items).all(|(&k, &v)| {
                            values.string(k).ok().is_some_and(|kname| {
                                a.iter()
                                    .find(|(rk, _)| rk == kname)
                                    .is_some_and(|(_, rv)| Self::val_matches(rv, values, v, depth + 1))
                            })
                        })
                })
            }
            _ => false,
        }
    }

    fn pick_pure(&self, name: &str, values: Values<'_>, args: &[Value]) -> Option<Val> {
        let list = self.pure_replies.get(name)?;
        if list.is_empty() {
            return None;
        }
        for (rec_args, ans) in list {
            if rec_args.len() == args.len()
                && rec_args
                    .iter()
                    .zip(args)
                    .all(|(r, &a)| Self::val_matches(r, values, a, 0))
            {
                return Some(ans.clone());
            }
        }
        let mut cursors = self.pure_cursor.lock().ok()?;
        let c = cursors.entry(name.to_owned()).or_insert(0);
        let idx = *c % list.len();
        *c = c.wrapping_add(1);
        Some(list[idx].1.clone())
    }
}

impl LibraryHost for RuntimeLibrary {
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> RuntimeResult<()> {
        if let Some(val) = self.pick_pure(name, call.values(), args) {
            return with_inputs(&[val], |inputs| call.answer(inputs[0]));
        }
        if name == "time.media" || name == "p2d.time" {
            let t = f64::from_bits(self.clock.load(Ordering::Relaxed));
            return call.answer(Input::Double(t));
        }
        if name == "theme.key" {
            let k = if self.dark.load(Ordering::Relaxed) { 2 } else { 1 };
            return call.answer(Input::Int(k));
        }
        if matches!(name, "text.measure" | "text.size" | "text.drawingSize") {
            let text_len = args
                .first()
                .and_then(|&v| match v {
                    Value::String(id) => call.values().string(id).ok().map(str::len),
                    _ => None,
                })
                .unwrap_or(0);
            let w = (text_len as f64) * 8.0;
            let fields = [("height", Input::Double(16.0)), ("width", Input::Double(w))];
            return call.answer(Input::Record(&fields));
        }
        if name == "time.tzOffset" {
            return call.answer(Input::Int(0));
        }
        if name == "time.dateParts" {
            let fields = [
                ("day", Input::Int(27)),
                ("hour", Input::Int(12)),
                ("minute", Input::Int(0)),
                ("month", Input::Int(12)),
                ("second", Input::Int(0)),
                ("weekday", Input::Int(1)),
                ("year", Input::Int(2026)),
            ];
            return call.answer(Input::Record(&fields));
        }
        if name.starts_with("format.") {
            return call.answer(Input::Text("0"));
        }
        call.answer(Input::Null)
    }
}

impl PureHost for RuntimeLibrary {
    fn image_size(&self, _name: &str) -> Option<[f64; 2]> {
        Some([16.0, 16.0])
    }

    fn reply(&self, _name: &str, _values: Values<'_>, _args: &[Value]) -> RuntimeResult<Option<Input<'_>>> {
        Ok(None)
    }
}

pub struct OpeningSources {
    lib: Arc<RuntimeLibrary>,
}

impl OpeningSources {
    pub fn new(lib: Arc<RuntimeLibrary>) -> Self {
        Self { lib }
    }
}

impl LibraryHost for OpeningSources {
    fn resolve(&self, name: &str, _args: &[Value], call: &mut LibraryCall<'_, '_>) -> RuntimeResult<()> {
        let Some(list) = self.lib.source_initials.get(name) else {
            return Ok(());
        };
        if list.is_empty() {
            return Ok(());
        }
        let mut cursors = self
            .lib
            .source_cursor
            .lock()
            .map_err(|_| Error::PageFault)?;
        let c = cursors.entry(name.to_owned()).or_insert(0);
        let idx = *c % list.len();
        *c = c.wrapping_add(1);
        if let Some(val) = &list[idx] {
            with_inputs(std::slice::from_ref(val), |inputs| call.answer(inputs[0]))?;
        }
        Ok(())
    }
}

impl SourceHost for RuntimeLibrary {
    fn initial(&self, _name: &str, _values: Values<'_>, _args: &[Value]) -> RuntimeResult<Option<Input<'_>>> {
        Ok(None)
    }
}

pub fn build_bindings(functions: &[String]) -> Vec<NamedBinding<'_, 'static>> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for name in functions {
        if is_standard(name) || !seen.insert(name.as_str()) {
            continue;
        }
        for kind in [Kind::Pure, Kind::Action, Kind::Source, Kind::Async] {
            out.push(NamedBinding {
                name: name.as_str(),
                kind,
                access: Trust::App,
                min_arguments: 0,
                max_arguments: 16,
                replies: &[],
            });
        }
    }
    out
}

pub fn build_environment(
    shared: &SharedResources,
    lib: Arc<RuntimeLibrary>,
    translations: &[(String, String)],
) -> Result<Environment<'static>, String> {
    let trans = if translations.is_empty() {
        shared.translations.clone()
    } else {
        let mut merged: Vec<(&str, &str)> = Vec::new();
        let mut used = std::collections::HashSet::new();
        for (k, v) in translations {
            if used.insert(k.as_str()) {
                merged.push((k.as_str(), v.as_str()));
            }
        }
        Arc::new(Translations::new(merged).map_err(|e| format!("scenario strings: {e:?}"))?)
    };
    let opcodes = if shared.facts.program.is_some() {
        ALL_FACT_OPCODES
    } else {
        GRAPHEME_FACT_OPCODES
    };
    Ok(Environment::default()
        .with_translations(trans)
        .with_owned_fact_host(opcodes, shared.facts.clone())
        .with_library_host(lib.clone())
        .with_opening_sources(Arc::new(OpeningSources::new(lib)))
        .with_synchronous_sources()
        .with_millisecond_clock())
}

#[derive(Clone)]
pub enum PendingEvent {
    Source {
        slot: loom_runtime::model::SlotId,
        generation: u64,
        value: Val,
    },
    Reply {
        request: u64,
        branch: u8,
        answer: Result<Val, Val>,
    },
    Handler {
        name: String,
        args: Vec<Val>,
    },
}

pub struct EffectScheduler {
    pub pending: Vec<(f64, PendingEvent)>,
    pub now: f64,
    pub source_cursor: HashMap<String, usize>,
    pub async_cursor: HashMap<String, usize>,
    pub action_cursor: HashMap<String, usize>,
}

impl EffectScheduler {
    pub fn new() -> Self {
        Self {
            pending: Vec::new(),
            now: 0.0,
            source_cursor: HashMap::new(),
            async_cursor: HashMap::new(),
            action_cursor: HashMap::new(),
        }
    }

    fn push(&mut self, due: f64, event: PendingEvent) {
        if self.pending.len() >= 256 {
            return;
        }
        let at = self.pending.partition_point(|e| e.0 <= due);
        self.pending.insert(at, (due, event));
    }

    pub fn collect(&mut self, session: &loom_runtime::session::Session<'_>, scenario: &ScenarioData) {
        use loom_runtime::host::Effect;
        for effect in session.effects() {
            match effect {
                Effect::Subscribe {
                    slot,
                    function,
                    generation,
                    ..
                } => {
                    let Some(&id) = session.document().functions.get(*function as usize) else {
                        continue;
                    };
                    let Some(name) = session.document().constants.string(id) else {
                        continue;
                    };
                    if let Some(lists) = scenario.source_publishes.get(name)
                        && !lists.is_empty()
                    {
                        let c = self.source_cursor.entry(name.to_owned()).or_insert(0);
                        let idx = *c % lists.len();
                        *c += 1;
                        for (delay, val) in &lists[idx] {
                            self.push(
                                self.now + delay / 1000.0,
                                PendingEvent::Source {
                                    slot: *slot,
                                    generation: *generation,
                                    value: val.clone(),
                                },
                            );
                        }
                    }
                }
                Effect::Await {
                    request,
                    branch,
                    function,
                    args,
                    ..
                } => {
                    let Some(&id) = session.document().functions.get(*function as usize) else {
                        continue;
                    };
                    let Some(name) = session.document().constants.string(id) else {
                        continue;
                    };
                    if name == "time.sleep" {
                        let dur = args
                            .first()
                            .and_then(|v| session.values().double(*v))
                            .unwrap_or(0.0)
                            .clamp(0.0, 10_000.0);
                        self.push(
                            self.now + dur / 1000.0,
                            PendingEvent::Reply {
                                request: *request,
                                branch: *branch,
                                answer: Ok(Val::Bool(true)),
                            },
                        );
                    } else if let Some(list) = scenario.async_answers.get(name)
                        && !list.is_empty()
                    {
                        let c = self.async_cursor.entry(name.to_owned()).or_insert(0);
                        let idx = *c % list.len();
                        *c += 1;
                        let (delay, ans) = &list[idx];
                        self.push(
                            self.now + delay / 1000.0,
                            PendingEvent::Reply {
                                request: *request,
                                branch: *branch,
                                answer: ans.clone(),
                            },
                        );
                    } else {
                        self.push(
                            self.now + 0.01,
                            PendingEvent::Reply {
                                request: *request,
                                branch: *branch,
                                answer: Ok(Val::Null),
                            },
                        );
                    }
                }
                Effect::Action { function, .. } => {
                    let Some(&id) = session.document().functions.get(*function as usize) else {
                        continue;
                    };
                    let Some(name) = session.document().constants.string(id) else {
                        continue;
                    };
                    if let Some(lists) = scenario.action_replies.get(name)
                        && !lists.is_empty()
                    {
                        let c = self.action_cursor.entry(name.to_owned()).or_insert(0);
                        let idx = *c % lists.len();
                        *c += 1;
                        for (delay, handler, hargs) in &lists[idx] {
                            let exists = session.document().handlers.iter().any(|h| {
                                session.document().constants.string(h.name)
                                    == Some(handler.as_str())
                            });
                            if exists {
                                self.push(
                                    self.now + delay / 1000.0,
                                    PendingEvent::Handler {
                                        name: handler.clone(),
                                        args: hargs.clone(),
                                    },
                                );
                            }
                        }
                    }
                }
                Effect::CancelAwait { request, branch } => {
                    self.pending.retain(|(_, ev)| {
                        !matches!(
                            ev,
                            PendingEvent::Reply { request: r, branch: b, .. }
                                if *r == *request && *b == *branch
                        )
                    });
                }
                Effect::ActionStopped(_) | Effect::Handled { .. } | Effect::Timer { .. } | Effect::Emit { .. } => {}
            }
        }
    }

    pub fn take_due(&mut self, until: f64) -> Vec<(f64, PendingEvent)> {
        let mut out = Vec::new();
        while self.pending.first().is_some_and(|e| e.0 <= until) && out.len() < 32 {
            out.push(self.pending.remove(0));
        }
        out
    }
}
