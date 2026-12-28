//! Runs the cases of `rust/tools/proof/overrides.py` through `loom_tools::overrides`.
//! Prints the same lines as `rust/tools/proof/overrides_driver.swift`.
//! Usage: overrides <ops.json> <output directory>

use loom_tools::{
    Record, Value, json,
    overrides::{
        History, HistoryStore, Move, OverrideRecord, Signer, State, Version, Versioning,
        history::{report_date, summary},
        merge::{self, MergeResult},
        record::{self, Base, base64, bounded, join_requests, sha256_text},
        rules::screen_id_of_file,
        signing,
        storage::{Folder, signature_path},
    },
    protocol::printed,
};
use std::{cell::Cell, fs, path::Path, rc::Rc};

fn hexs(text: &str) -> String {
    signing::hex(text.as_bytes())
}

fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// Hex of the bytes, or their SHA-256 when there are many.
fn big(data: &[u8]) -> String {
    if data.len() > 100_000 {
        format!("sha:{}", record::sha256_hex(data))
    } else {
        signing::hex(data)
    }
}

fn bits(date: f64) -> String {
    format!("{:x}", date.to_bits())
}

fn opt(text: Option<&str>) -> String {
    text.map_or("nil".into(), hexs)
}

fn string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.to_string(),
        Some(Value::Record(spec)) => {
            let rep = spec.get("rep").and_then(Value::as_list).expect("rep");
            rep[0]
                .as_str()
                .unwrap()
                .repeat(rep[1].as_int().unwrap() as usize)
        }
        _ => String::new(),
    }
}

fn field<'a>(record: &'a Record, key: &str) -> &'a Value {
    record.get(key).unwrap_or_else(|| panic!("missing {key}"))
}

fn text(record: &Record, key: &str) -> String {
    field(record, key).as_str().unwrap().to_owned()
}

fn int(record: &Record, key: &str) -> i64 {
    field(record, key).as_int().unwrap()
}

fn double(record: &Record, key: &str) -> f64 {
    field(record, key).as_double().unwrap()
}

fn dump_base(base: &Option<Base>) -> String {
    let Some(b) = base else { return "-".into() };
    [
        hexs(&b.flavour),
        hexs(&b.build),
        b.revision.to_string(),
        hexs(&b.abi),
        hexs(&b.screen),
    ]
    .join(",")
}

fn dump_record(record: &Option<OverrideRecord>) -> String {
    let Some(r) = record else { return "nil".into() };
    [
        r.id.clone(),
        r.state.raw_value().into(),
        dump_base(&r.base),
        hexs(&r.base_source),
        hexs(&r.source),
        hexs(&r.request),
        hexs(&r.diff),
        bits(r.created),
        bits(r.updated),
        hexs(&r.reason),
        r.redo_requested.map_or("-".into(), bits),
        r.attempts.to_string(),
    ]
    .join("|")
}

fn dump_history(history: &Option<History>) -> String {
    let Some(h) = history else {
        return "nil".into();
    };
    let versions: Vec<String> = h
        .versions
        .iter()
        .map(|v| {
            [
                v.version.to_string(),
                hexs(&v.request),
                bits(v.date),
                hexs(&v.summary),
                hexs(&v.source),
                dump_base(&v.base),
                hexs(&v.base_source),
                hexs(&v.diff),
            ]
            .join(",")
        })
        .collect();
    format!(
        "{}|{}|{}|[{}]",
        h.id,
        h.current,
        bits(h.created),
        versions.join(";")
    )
}

fn json_hex(value: &Value) -> String {
    hexs(&printed(value))
}

fn make_base(value: Option<&Value>) -> Option<Base> {
    let o = value?.as_record()?;
    Some(Base {
        flavour: text(o, "flavour"),
        build: text(o, "build"),
        revision: int(o, "revision"),
        abi: text(o, "abi"),
        screen: text(o, "screen"),
    })
}

fn make_record(o: &Record) -> OverrideRecord {
    let mut record = OverrideRecord::new(
        &text(o, "id"),
        make_base(o.get("base")),
        &string(o.get("baseSource")),
        &string(o.get("source")),
        &string(o.get("request")),
        &string(o.get("diff")),
        double(o, "created"),
        double(o, "updated"),
        State::from_raw(&text(o, "state")).unwrap(),
    )
    .with_reason(&string(o.get("reason")));
    record.redo_requested = o.get("redo").and_then(Value::as_double);
    record.attempts = o.get("attempts").and_then(Value::as_int).unwrap_or(0);
    record
}

fn make_history(o: &Record) -> History {
    let mut history = History::new(&text(o, "id"), double(o, "created"));
    history.current = int(o, "current");
    for entry in field(o, "versions").as_list().unwrap() {
        let e = entry.as_record().unwrap();
        history.versions.push(
            Version::new(
                int(e, "version"),
                &string(e.get("request")),
                double(e, "date"),
                &string(e.get("summary")),
                &string(e.get("source")),
            )
            .with_base(
                make_base(e.get("base")),
                &string(e.get("baseSource")),
                &string(e.get("diff")),
            ),
        );
    }
    history
}

fn screen_valid(policy: &str) -> impl Fn(&str) -> bool + '_ {
    move |id| match policy {
        "all" => true,
        "none" => false,
        name => id == name,
    }
}

fn fail(error: loom_tools::overrides::OverrideError) -> String {
    format!("error {}", hexs(&error.0))
}

fn state_line(store: &HistoryStore, id: &str) -> String {
    let folder = &store.folder;
    let shown = store.shown_source(id);
    let problem = folder
        .override_path(id)
        .and_then(|path| fs::read(path).ok())
        .map_or("-".to_owned(), |data| {
            opt(folder.version_problem(id, &data).as_deref())
        });
    format!(
        "shown={} record={} problem={} active={}",
        opt(shown.as_deref()),
        dump_record(&folder.record(id)),
        problem,
        opt(folder.active_override_source(id).as_deref())
    )
}

fn session(spec: &Record, directory: &Path) -> String {
    let key = spec.get("key").and_then(Value::as_str).map(unhex);
    let clock = Rc::new(Cell::new(1_700_000_000.0));
    let signer = key
        .clone()
        .map(|key| Rc::new(Signer::new(move || Some(key.clone()))));
    let mut folder = Folder::new(
        directory,
        signer,
        spec.get("require")
            .map_or(true, |v| matches!(v, Value::Bool(true))),
    );
    let mut build = text(spec, "build");
    let mut abi = text(spec, "abi");
    let mut screen = String::new();
    let versioned = !matches!(spec.get("versioning"), Some(Value::Bool(false)));
    let tick = clock.clone();
    folder.now = Some(Rc::new(move || tick.get()));
    let refresh = |folder: &mut Folder, build: &str, abi: &str, screen: &str| {
        folder.versioning = versioned.then(|| {
            let mut versioning = Versioning::new("beta", build, abi);
            versioning.revision = Rc::new(|| 3);
            let screen = screen.to_owned();
            versioning.screen = Rc::new(move |_| screen.clone());
            versioning
        });
    };
    refresh(&mut folder, &build, &abi, &screen);
    let mut current = text(spec, "base");
    let tick = clock.clone();
    let mut store = HistoryStore::new(folder, move || tick.get());
    let mut lines = Vec::new();
    let id = "s";
    for step in field(spec, "steps").as_list().unwrap() {
        let step = step.as_record().unwrap();
        let line = match text(step, "k").as_str() {
            "edit" => {
                clock.set(clock.get() + 1.0);
                let old = store.shown_source(id).unwrap_or_else(|| current.clone());
                let new = old.replace(&text(step, "from"), &text(step, "to"));
                let request = text(step, "request");
                let prior = store.prepare(id);
                let result = store
                    .folder
                    .write_override(id, &new, &request, Some(&current), State::Current)
                    .and_then(|_| {
                        store.installed(
                            &prior,
                            &new,
                            &request,
                            &summary(&old, &new),
                            Some(&current),
                        )
                    });
                match result {
                    Ok(h) => format!("ok {}", dump_history(&Some(h))),
                    Err(e) => fail(e),
                }
            }
            "move" => {
                let n = step.get("n").and_then(Value::as_int).unwrap_or(1);
                let kind = text(step, "m");
                let step_move = match kind.as_str() {
                    "undo" => Move::Undo(n),
                    "redo" => Move::Redo(n),
                    _ => Move::Goto(n),
                };
                let reject = matches!(step.get("reject"), Some(Value::Bool(true)));
                let result = store
                    .history(id)
                    .and_then(|h| h.target(step_move))
                    .and_then(|target| {
                        store.restore(id, target, Some(&current), |_| {
                            reject.then(|| "no".to_owned())
                        })
                    });
                match result {
                    Ok(h) => format!("ok {}", dump_history(&Some(h))),
                    Err(e) => fail(e),
                }
            }
            "build" => {
                build = text(step, "build");
                if let Some(next) = step.get("abi").and_then(Value::as_str) {
                    abi = next.to_owned();
                }
                if let Some(next) = step.get("screen").and_then(Value::as_str) {
                    screen = next.to_owned();
                }
                if let Some(next) = step.get("base").and_then(Value::as_str) {
                    current = next.to_owned();
                }
                refresh(&mut store.folder, &build, &abi, &screen);
                "build".into()
            }
            "reapply" => {
                let result = store.history(id).and_then(|history| {
                    let version = history
                        .version(history.current)
                        .ok_or_else(|| {
                            loom_tools::overrides::OverrideError::new("no current version")
                        })?
                        .clone();
                    let merged = store.rebased(&version, id, Some(&current))?;
                    store.folder.write_override(
                        id,
                        &merged,
                        "",
                        Some(&current),
                        State::Reapplied,
                    )?;
                    Ok(merged)
                });
                match result {
                    Ok(merged) => format!("ok {}", hexs(&merged)),
                    Err(e) => fail(e),
                }
            }
            "components" => {
                clock.set(clock.get() + 1.0);
                let source = text(step, "source");
                let prior = store.prepare("components");
                let result = store.folder.write_components(&source).and_then(|_| {
                    store.installed(&prior, &source, &text(step, "request"), "x", None)
                });
                match result {
                    Ok(h) => format!("ok {}", dump_history(&Some(h))),
                    Err(e) => fail(e),
                }
            }
            "tamper" => {
                let target = step.get("id").and_then(Value::as_str).unwrap_or(id);
                if let Some(path) = store.path(target)
                    && let Ok(mut data) = fs::read(&path)
                {
                    data.push(32);
                    let _ = fs::write(&path, data);
                }
                "tamper".into()
            }
            "dropsig" => {
                let target = step.get("id").and_then(Value::as_str).unwrap_or(id);
                if let Some(path) = store.path(target) {
                    let _ = fs::remove_file(signature_path(&path));
                }
                "dropsig".into()
            }
            "clock" => {
                clock.set(double(step, "t"));
                "clock".into()
            }
            "load" => {
                let target = step.get("id").and_then(Value::as_str).unwrap_or(id);
                match store.load(target) {
                    Ok(h) => format!("ok {}", dump_history(&h)),
                    Err(e) => fail(e),
                }
            }
            "remove" => {
                let target = step.get("id").and_then(Value::as_str).unwrap_or(id);
                match store.remove_shown(target) {
                    Ok(()) => "ok".into(),
                    Err(e) => fail(e),
                }
            }
            _ => "unknown".into(),
        };
        lines.push(format!("{line} {}", state_line(&store, id)));
    }
    lines.join("\n")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ops =
        json::read(&fs::read(&args[1]).expect("ops file"), 1 << 26, 64, false).expect("valid ops");
    let out_root = Path::new(&args[2]);
    for (index, op) in ops.as_list().expect("list").iter().enumerate() {
        let op = op.as_record().unwrap();
        let kind = text(op, "op");
        let line = match kind.as_str() {
            "diff" => {
                let (old, new) = (string(op.get("old")), string(op.get("new")));
                let context = op.get("ctx").and_then(Value::as_int).unwrap_or(3) as usize;
                let diff = merge::unified_diff(&old, &new, "x.loom", context);
                let changes = merge::changes_between(&old, &new).map(|list| {
                    list.iter()
                        .map(|c| {
                            format!(
                                "{},{},{},{}",
                                c.old_start, c.old_end, c.new_start, c.new_end
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(";")
                });
                format!(
                    "diff={} rev={} changes={} summary={}",
                    opt(diff.as_deref()),
                    opt(diff
                        .as_deref()
                        .and_then(|d| merge::reverse(d, &new))
                        .as_deref()),
                    changes.unwrap_or("nil".into()),
                    hexs(&summary(&old, &new))
                )
            }
            "merge" => match merge::merge(
                &string(op.get("base")),
                &string(op.get("ours")),
                &string(op.get("theirs")),
            ) {
                MergeResult::Merged(text) => format!("merged {}", hexs(&text)),
                MergeResult::Conflict(count) => format!("conflict {count}"),
                MergeResult::TooDifferent => "tooDifferent".into(),
            },
            "reverse" => {
                opt(merge::reverse(&string(op.get("diff")), &string(op.get("text"))).as_deref())
            }
            "sign" => {
                let key = op.get("key").and_then(Value::as_str).map(unhex);
                let signer = Signer::new(move || key.clone());
                let data = unhex(&text(op, "data"));
                let name = text(op, "name");
                let signature = signer.signature(&name, &data);
                let given = op.get("sidecar").and_then(Value::as_str).map(unhex);
                let verdict = |v: loom_tools::overrides::Signature| {
                    match v {
                        loom_tools::overrides::Signature::Signed => "signed",
                        loom_tools::overrides::Signature::Unsigned => "unsigned",
                        loom_tools::overrides::Signature::Mismatch => "mismatch",
                        loom_tools::overrides::Signature::NoKey => "noKey",
                    }
                    .to_owned()
                };
                format!(
                    "sig={} enc={} self={} decode={} verify={}",
                    signature.as_deref().map_or("nil".into(), signing::hex),
                    signature
                        .as_deref()
                        .map_or("nil".into(), |s| signing::hex(&signing::encode(s))),
                    signature
                        .as_deref()
                        .map_or("-".into(), |s| verdict(signer.verify(
                            &name,
                            &data,
                            &signing::encode(s)
                        ))),
                    given
                        .as_deref()
                        .and_then(signing::decode)
                        .map_or("nil".into(), |d| signing::hex(&d)),
                    given
                        .as_deref()
                        .map_or("-".into(), |g| verdict(signer.verify(&name, &data, g))),
                )
            }
            "text" => {
                let (value, next) = (string(op.get("text")), string(op.get("next")));
                format!(
                    "bounded={} join={} sha={}",
                    hexs(&bounded(&value, int(op, "limit") as usize)),
                    hexs(&join_requests(&value, &next)),
                    sha256_text(&value)
                )
            }
            "base" => {
                let base = Base::from_json(op.get("json"));
                format!(
                    "{} summary={} json={}",
                    dump_base(&base),
                    opt(base.as_ref().map(Base::summary).as_deref()),
                    base.as_ref().map_or("-".into(), |b| json_hex(&b.json()))
                )
            }
            "date" => report_date(double(op, "t")),
            "record" => {
                let record = make_record(field(op, "record").as_record().unwrap());
                match record.encoded() {
                    Ok(data) => {
                        let back = OverrideRecord::decode(&data, |_| true).ok();
                        format!(
                            "enc={} back={} report={}",
                            big(&data),
                            dump_record(&back),
                            json_hex(&record.report())
                        )
                    }
                    Err(e) => fail(e),
                }
            }
            "record_decode" => {
                let data = unhex(&text(op, "data"));
                let policy = text(op, "valid");
                match OverrideRecord::decode(&data, screen_valid(&policy)) {
                    Ok(record) => format!("ok {}", dump_record(&Some(record))),
                    Err(e) => fail(e),
                }
            }
            "history" => {
                let history = make_history(field(op, "history").as_record().unwrap());
                let mut moves: Vec<String> = Vec::new();
                for number in op.get("goto").and_then(Value::as_list).unwrap_or(&[]) {
                    moves.push(
                        history
                            .target(Move::Goto(number.as_int().unwrap()))
                            .map_or("err".into(), |n| n.to_string()),
                    );
                }
                for steps in op.get("steps").and_then(Value::as_list).unwrap_or(&[]) {
                    let steps = steps.as_int().unwrap();
                    moves.push(
                        history
                            .target(Move::Undo(steps))
                            .map_or("u-err".into(), |n| format!("u{n}")),
                    );
                    moves.push(
                        history
                            .target(Move::Redo(steps))
                            .map_or("r-err".into(), |n| format!("r{n}")),
                    );
                }
                let mut appended = history.clone();
                for entry in op.get("append").and_then(Value::as_list).unwrap_or(&[]) {
                    let e = entry.as_record().unwrap();
                    appended.append(
                        &string(e.get("request")),
                        &string(e.get("summary")),
                        &string(e.get("source")),
                        double(e, "date"),
                        make_base(e.get("base")),
                        "",
                        "",
                    );
                    if let Some(back) = e.get("back").and_then(Value::as_int) {
                        appended.current = back;
                    }
                }
                let moves = moves.join(",");
                match history.encoded() {
                    Ok(data) => {
                        let back = History::decode(&data, |_| true).ok();
                        format!(
                            "enc={} back={} report={} cursor={} moves={moves} appended={} requests={}",
                            big(&data),
                            dump_history(&back),
                            json_hex(&history.report()),
                            json_hex(&history.cursor()),
                            dump_history(&Some(appended)),
                            hexs(
                                &history
                                    .requests(op.get("upTo").and_then(Value::as_int).unwrap_or(99))
                            )
                        )
                    }
                    Err(e) => format!(
                        "{} moves={moves} appended={}",
                        fail(e),
                        dump_history(&Some(appended))
                    ),
                }
            }
            "history_decode" => {
                let data = unhex(&text(op, "data"));
                let policy = text(op, "valid");
                match History::decode(&data, screen_valid(&policy)) {
                    Ok(history) => format!("ok {}", dump_history(&Some(history))),
                    Err(e) => fail(e),
                }
            }
            "rules" => {
                let names: Vec<&str> = field(op, "names")
                    .as_list()
                    .unwrap()
                    .iter()
                    .map(|n| n.as_str().unwrap())
                    .collect();
                let ids: Vec<String> = names
                    .iter()
                    .map(|n| screen_id_of_file(n).unwrap_or("nil".into()))
                    .map(|s| hexs(&s))
                    .collect();
                let valid: String = names
                    .iter()
                    .map(|n| {
                        if loom_tools::overrides::decoders::is_valid_screen_id(n) {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect();
                format!("{} valid={valid}", ids.join(","))
            }
            "session" => {
                let directory = out_root.join(index.to_string());
                fs::create_dir_all(&directory).unwrap();
                format!("\n{}", session(op, &directory))
            }
            _ => "unknown".into(),
        };
        println!("{index} {kind} {line}");
    }
    let _ = base64;
}
