#![forbid(unsafe_code)]

//! The answers of the preview logic to the command lines of `proof/preview.py`, in the format of `proof/preview/driver.swift`.

use loom_tools::{
    Value,
    preview::{
        Candidate, CapturedTile, CompilationFailure, ConsentState, DevicePreset, EventLog, Pixels, PreviewSymbol, Rect, SessionState,
        SessionTransition, SheetLayout, Size, StageLayout, assemble, candidates, decode_variants, double_description, literal, tile_label,
        variant_reports,
    },
    protocol::{Fields, object},
    scenario::{Scenario, Scenarios},
};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::PathBuf,
};

fn unhex(text: &str) -> String {
    if text == "-" {
        return String::new();
    }
    let bytes: Vec<u8> = (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn hex(text: &str) -> String {
    if text.is_empty() { "-".into() } else { text.bytes().map(|b| format!("{b:02x}")).collect() }
}

fn double(bits: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(bits, 16).unwrap())
}

fn optional_double(bits: &str) -> Option<f64> {
    (bits != "-").then(|| double(bits))
}

fn describe(value: f64) -> String {
    double_description(value)
}

fn canonical(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => describe(*i as f64),
        Value::Double(d) => describe(*d),
        Value::String(s) => format!("s{}", hex(s)),
        Value::List(items) => format!("[{}]", items.iter().map(canonical).collect::<Vec<_>>().join(",")),
        Value::Record(record) => {
            let mut pairs: Vec<_> = record.iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(b.0));
            format!("{{{}}}", pairs.into_iter().map(|(k, v)| format!("k{}:{}", hex(k), canonical(v))).collect::<Vec<_>>().join(","))
        }
        Value::LongList(_) => "?".into(),
    }
}

fn rect(r: Rect) -> String {
    [r.min_x(), r.min_y(), r.standard_width(), r.standard_height()].map(describe).join(",")
}

fn value(tokens: &mut std::vec::IntoIter<&str>) -> Value {
    let token = tokens.next().unwrap();
    let body = &token[1..];
    match &token[..1] {
        "N" => Value::Null,
        "B" => Value::Bool(body == "1"),
        "I" => Value::Int(body.parse().unwrap()),
        "D" => Value::Double(double(body)),
        "S" => Value::string(&unhex(body)),
        "L" => Value::list((0..body.parse().unwrap()).map(|_| value(tokens)).collect()),
        _ => {
            let mut record = loom_tools::Record::empty();
            for _ in 0..body.parse::<usize>().unwrap() {
                let key = unhex(tokens.next().unwrap());
                record.set(&key, value(tokens));
            }
            Value::Record(record)
        }
    }
}

fn pixels(list: &str) -> Vec<Pixels> {
    if list == "-" {
        return vec![];
    }
    list.split(',')
        .map(|pair| {
            let (w, h) = pair.split_once('x').unwrap();
            Pixels::new(w.parse().unwrap(), h.parse().unwrap())
        })
        .collect()
}

struct Compile {
    source: String,
    id: i64,
}

struct Failure {
    message: String,
    line: i64,
    column: i64,
}

impl CompilationFailure for Failure {
    fn message(&self) -> &str {
        &self.message
    }
    fn line(&self) -> i64 {
        self.line
    }
    fn column(&self) -> i64 {
        self.column
    }
}

fn transition(t: SessionTransition) -> String {
    match t {
        SessionTransition::Show => "show".into(),
        SessionTransition::Blocked { title, detail } => format!("blocked:{}:{}", hex(&title), hex(&detail)),
        SessionTransition::Error(message) => format!("error:{}", hex(&message)),
        SessionTransition::Recompile => "recompile".into(),
    }
}

fn session_state(s: &SessionState<Compile>) -> String {
    let id = |c: Option<&Compile>| c.map_or("nil".to_string(), |c| c.id.to_string());
    let blocked = s.blocked().map_or("nil".to_string(), |(t, d)| format!("{}:{}", hex(t), hex(d)));
    format!(
        "c={} bc={} b={blocked} e={} p={} s={}",
        id(s.compilation()),
        id(s.blocked_compilation()),
        s.error().map_or("nil".to_string(), hex),
        id(s.pending_recheck()),
        hex(&s.source("fb"))
    )
}

fn answer(line: &str) -> String {
    let parts: Vec<&str> = line.split(' ').collect();
    match parts[0] {
        "DD" => {
            let number = double(parts[1]);
            format!("{} {}", hex(&describe(number)), hex(&literal(&Value::Double(number))))
        }
        "V" => {
            let variants = decode_variants(&unhex(parts[1])).unwrap_or_default();
            let scenarios = (parts[2] != "-").then(|| Scenarios::json(unhex(parts[2]).as_bytes()).unwrap());
            let skins: Vec<String> = if parts[3] == "-" { vec![] } else { unhex(parts[3]).split(',').map(String::from).collect() };
            let result = candidates(&variants, "base", scenarios.as_ref(), &skins, |edits, source| {
                Ok(source.to_string() + &edits.iter().filter_map(|e| e.string("new")).collect::<String>())
            });
            match result {
                Ok(list) => {
                    let line = |c: &Candidate| {
                        format!(
                            "{},{},{},{},{},{},{}",
                            hex(&c.label),
                            hex(&c.skin),
                            c.scenario.theme.clone().unwrap_or("nil".into()),
                            c.scenario.width.map_or("nil".into(), describe),
                            c.scenario.height.map_or("nil".into(), describe),
                            describe(c.scale),
                            hex(&c.source)
                        )
                    };
                    format!("OK {}", list.iter().map(line).collect::<Vec<_>>().join(";"))
                }
                Err(e) => format!("ERR {}", hex(&e)),
            }
        }
        "DV" => match decode_variants(&unhex(parts[1])) {
            Ok(rows) => format!("OK {}", rows.len()),
            Err(e) => format!("ERR {}", hex(&e)),
        },
        "TL" => {
            let candidate = Candidate { source: String::new(), skin: String::new(), scenario: Scenario::default(), label: unhex(parts[1]), scale: double(parts[2]) };
            hex(&tile_label(&candidate, double(parts[3]), double(parts[4])))
        }
        "RP" => {
            let tiles: Vec<(String, Vec<Value>)> = parts[1..]
                .iter()
                .filter(|t| **t != "-")
                .map(|tile| {
                    let (label, rows) = tile.split_once(':').unwrap();
                    (unhex(label), loom_tools::json::parse(&unhex(rows)).and_then(|v| v.as_list().map(<[Value]>::to_vec)).unwrap_or_default())
                })
                .collect();
            canonical(&Value::list(variant_reports(&tiles)))
        }
        "AS" => {
            let variants = decode_variants(&unhex(parts[1])).unwrap_or_default();
            let sizes: Vec<Vec<i64>> = parts[2].split(',').map(|s| s.split('x').map(|n| n.parse().unwrap()).collect()).collect();
            let output = (parts[4] != "-").then(|| PathBuf::from(unhex(parts[4])));
            let all = candidates(&variants, "base", None, &["zinc".into(), "amber".into()], |_, source| Ok(source.to_string()));
            let mut earlier: Vec<Vec<Pixels>> = vec![];
            let result = all.and_then(|all| {
                assemble(
                    &all,
                    output.as_deref(),
                    |index, candidate, before| {
                        earlier.push(before.to_vec());
                        let size = &sizes[index % sizes.len()];
                        let frame = Value::list(vec![Value::Int(0), Value::Int(0), Value::Int(size[0]), Value::Int(size[1])]);
                        let rows = vec![object([("id", Value::string("title")), ("kind", Value::string("text")), ("text", Value::string(&candidate.label)), ("frame", frame)])];
                        Ok(CapturedTile { image: index, pixels: Pixels::new(size[0], size[1]), label: candidate.label.clone(), rows })
                    },
                    |tiles, _| {
                        Ok(match parts[3] {
                            "nil" => None,
                            "empty" => Some(vec![]),
                            text => Some(unhex(text).into_bytes().into_iter().chain(tiles.iter().map(|t| t.image as u8)).collect()),
                        })
                    },
                )
            });
            match result {
                Ok(reply) => {
                    let earlier = earlier.iter().map(|e| e.iter().map(|p| format!("{}x{}", p.width, p.height)).collect::<Vec<_>>().join("+")).collect::<Vec<_>>().join("/");
                    let mut text = format!("OK {} {earlier}", canonical(&reply));
                    if let Some(output) = &output {
                        text += &format!(" {}", hex(&String::from_utf8_lossy(&fs::read(output).unwrap_or_default())));
                    }
                    text
                }
                Err(e) => format!("ERR {}", hex(&e)),
            }
        }
        "SL" => {
            let tiles = pixels(parts[1]);
            let Some(layout) = SheetLayout::new(&tiles) else { return "nil".into() };
            let mut frames = vec![];
            let mut out = vec![format!("{}x{}", layout.width, layout.height)];
            for index in 0..tiles.len() {
                let four = [layout.label(index), layout.picture(index), layout.top_down_label(index), layout.top_down_picture(index)];
                frames.extend(four);
                out.push(four.map(rect).join("|"));
            }
            let bounds = Rect::new(0., 0., layout.width as f64, layout.height as f64);
            out.push(frames.iter().map(|f| if bounds.contains(f) { "1" } else { "0" }).collect());
            out.push(
                frames.iter().enumerate().flat_map(|(i, a)| frames[..i].iter().map(move |b| if a.intersects(b) { "1" } else { "0" })).collect(),
            );
            out.join(" ")
        }
        "SF" => SheetLayout::fits(Size::new(double(parts[1]), double(parts[2])), double(parts[3]), &pixels(parts[4])).to_string(),
        "ST" => {
            let layout = StageLayout::new(
                Size::new(double(parts[1]), double(parts[2])),
                DevicePreset::ALL[parts[3].parse::<usize>().unwrap()],
                optional_double(parts[4]),
                double(parts[5]),
            );
            format!(
                "{} {} {}",
                [layout.stage, layout.header, layout.body, layout.body_bounds, layout.preview].map(rect).join("|"),
                describe(layout.corner),
                describe(layout.body_corner)
            )
        }
        "SZ" => describe(StageLayout::zoom(double(parts[1]))),
        "SP" => StageLayout::preset(optional_double(parts[1]), DevicePreset::ALL[parts[2].parse::<usize>().unwrap()])
            .map_or("nil".to_string(), |p| DevicePreset::ALL.iter().position(|&q| q == p).unwrap().to_string()),
        "SI" => rect(StageLayout::inspector_label(
            Size::new(double(parts[1]), double(parts[2])),
            Rect::new(double(parts[3]), double(parts[4]), double(parts[5]), double(parts[6])),
            Size::new(double(parts[7]), double(parts[8])),
        )),
        "SQ" => rect(StageLayout::performance_label(double(parts[1]), Size::new(double(parts[2]), double(parts[3])))),
        "EV" => {
            let mut log = EventLog::default();
            let mut out = vec![];
            for op in parts[1].split('/') {
                let fields: Vec<&str> = op.split(',').collect();
                match fields[0] {
                    "m" => log.set_max_events(fields[1].parse().unwrap()),
                    "c" => log.clear(),
                    _ => {
                        let mut tokens = fields[4].split('.').collect::<Vec<_>>().into_iter();
                        let count: usize = tokens.next().unwrap()[1..].parse().unwrap();
                        let arguments: Vec<Value> = (0..count).map(|_| value(&mut tokens)).collect();
                        let redact = |v: &Value| (v == &Value::string("secret")).then(|| Value::string("<redacted>"));
                        log.append(&unhex(fields[3]), &arguments, (fields[2] == "1").then_some(&redact as &dyn Fn(&Value) -> Option<Value>), Some(double(fields[1])));
                    }
                }
                let events = log.events().iter().map(|e| format!("{},{},{}", describe(e.time), hex(&e.name), hex(&e.arguments))).collect::<Vec<_>>().join(";");
                out.push(format!("{}:{events}", log.max_events()));
            }
            out.join(" | ")
        }
        "SS" => {
            let mut state = SessionState::new(|c: &Compile| c.source.clone());
            let mut out = vec![];
            for op in parts[1].split('/') {
                let f: Vec<&str> = op.split(',').collect();
                let compile = || Compile { source: unhex(f[1]), id: f[2].parse().unwrap() };
                let mut note = String::new();
                match f[0] {
                    "E" => {
                        let consent = if f[5] == "A" { ConsentState::Allowed } else { ConsentState::Blocked { title: unhex(f[6]), detail: unhex(f[7]) } };
                        let problem = (f[4] != "~").then(|| unhex(f[4]));
                        note = transition(state.evaluate(compile(), f[3] == "1", problem.as_deref(), &consent));
                    }
                    "A" => state.activate(compile()),
                    "R" => note = transition(state.review_consent(compile())),
                    "F" => state.fail(&Failure { message: unhex(f[1]), line: f[2].parse().unwrap(), column: f[3].parse().unwrap() }),
                    "S" => state.stop_preview(),
                    _ => state.release(),
                }
                out.push(format!("{note} {}", session_state(&state)));
            }
            out.join(" | ")
        }
        "SY" => PreviewSymbol::parse(&unhex(parts[1])).map_or("nil".to_string(), |s| format!("{},{},{}", hex(&s.name), describe(s.size), hex(&s.color))),
        _ => "unknown".into(),
    }
}

fn main() {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        writeln!(out, "{}", answer(&line.unwrap())).unwrap();
    }
}
