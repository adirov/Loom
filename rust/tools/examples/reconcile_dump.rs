//! Runs the steps of a script through the Rust reconciler and prints what the folder and the answers look
//! like after each one, in the format of `proof/reconcile.py`'s Swift driver.
//! Usage: reconcile_dump <script> <empty folder>

use loom_compiler::Trust;
use loom_tools::overrides::{
    Base, Outcome, OverrideRecord, State, Versioning,
    compile_cache::{Failure, Modules},
    module_overrides::{Compiler, ScreenResolver},
    reconciler::Reconciler,
    signing::Signer,
    watcher_policy::{RevisionTracker, SnapshotTracker},
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    rc::Rc,
};

#[derive(Clone)]
struct Stub {
    state: Vec<String>,
    sensitive: bool,
}

struct StubCompiler;

fn stub_compile(source: &str) -> Result<Stub, Failure> {
    if source.contains("BROKEN") {
        return Err(Failure {
            message: "broken".into(),
            transient: false,
        });
    }
    let state = source
        .split('\n')
        .filter_map(|line| line.strip_prefix("state "))
        .map(|rest| rest.split([' ', '=']).next().unwrap_or("").to_owned())
        .collect();
    Ok(Stub {
        state,
        sensitive: source.contains("meta sensitive"),
    })
}

impl Compiler for StubCompiler {
    type Doc = Stub;
    fn compile(
        &self,
        source: &str,
        _: Option<&str>,
        _: Trust,
        _: bool,
        _: Option<Modules>,
        _: Option<&str>,
    ) -> Result<Stub, Failure> {
        stub_compile(source)
    }
    fn violation(&self, _: &Stub, _: Trust, _: bool) -> Option<String> {
        None
    }
    fn state_names(&self, doc: &Stub) -> Vec<String> {
        doc.state.clone()
    }
    fn is_sensitive(&self, doc: &Stub) -> bool {
        doc.sensitive
    }
    fn accepts(&self, _: &Stub, _: &Stub) -> bool {
        true
    }
    fn keep_identity(&self, candidate: Stub, _: &Stub) -> Stub {
        candidate
    }
    fn libraries(&self, _: bool) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
}

fn hexs(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn arg(text: &str) -> Option<String> {
    (text != "-").then(|| String::from_utf8(unhex(text)).unwrap())
}

fn bits(date: f64) -> String {
    format!("{:x}", date.to_bits())
}

fn dump_base(base: &Option<Base>) -> String {
    match base {
        None => "-".into(),
        Some(b) => [
            hexs(&b.flavour),
            hexs(&b.build),
            b.revision.to_string(),
            hexs(&b.abi),
            hexs(&b.screen),
        ]
        .join(","),
    }
}

fn dump_record(record: &OverrideRecord) -> String {
    let redo = record.redo_requested.map_or("-".into(), bits);
    [
        record.id.clone(),
        record.state.raw_value().to_owned(),
        dump_base(&record.base),
        hexs(&record.base_source),
        hexs(&record.source),
        hexs(&record.request),
        hexs(&record.diff),
        bits(record.created),
        bits(record.updated),
        hexs(&record.reason),
        redo,
        record.attempts.to_string(),
    ]
    .join("|")
}

fn dump_outcome(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Current => "current".into(),
        Outcome::Reapplied => "reapplied".into(),
        Outcome::Pending(r) => format!("pending {}", hexs(r)),
        Outcome::Failed(r) => format!("failed {}", hexs(r)),
        Outcome::Skipped(r) => format!("skipped {}", hexs(r)),
    }
}

struct Shared {
    build: String,
    abi: String,
    revision: i64,
    served: BTreeMap<String, String>,
    bases: BTreeMap<String, String>,
    clock: f64,
    tracked: bool,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let script = fs::read_to_string(&args[1]).unwrap();
    let folder = PathBuf::from(&args[2]);
    fs::create_dir_all(&folder).unwrap();
    let shared = Rc::new(RefCell::new(Shared {
        build: "100".into(),
        abi: "a".repeat(64),
        revision: 0,
        served: BTreeMap::new(),
        bases: BTreeMap::new(),
        clock: 1_700_000_000.0,
        tracked: true,
    }));
    let key: Vec<u8> = (0..32u8)
        .map(|i| i.wrapping_mul(5).wrapping_add(1))
        .collect();
    let signer = Rc::new(Signer::new(move || Some(key.clone())));
    let mut resolver =
        ScreenResolver::new(Some(folder.clone()), None, Some(signer), true, StubCompiler);
    let clock = shared.clone();
    resolver.folder.now = Some(Rc::new(move || clock.borrow().clock));
    let (bases, bundled, now) = (shared.clone(), shared.clone(), shared.clone());
    let mut reconciler = Reconciler::new(
        resolver,
        move |id| bases.borrow().bases.get(id).cloned(),
        move |id| {
            bundled
                .borrow()
                .bases
                .get(id)
                .and_then(|s| stub_compile(s).ok())
        },
        move || now.borrow().clock,
    );
    let refresh = |reconciler: &mut Reconciler<StubCompiler>| {
        let current = shared.borrow();
        let mut versioning = Versioning::new("beta", &current.build, &current.abi);
        let (revision, served) = (shared.clone(), shared.clone());
        versioning.revision = Rc::new(move || revision.borrow().revision);
        versioning.screen =
            Rc::new(move |id| served.borrow().served.get(id).cloned().unwrap_or_default());
        reconciler.resolver.versioning = current.tracked.then_some(versioning);
        reconciler.resolver.sync_folder();
    };
    refresh(&mut reconciler);
    let locked_prefix: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let revision = Cell::new(RevisionTracker::new());
    let mut snapshots = SnapshotTracker::new();
    let mut last = revision.get().current();
    for (number, line) in script.lines().enumerate() {
        let fields: Vec<&str> = line.split('\t').collect();
        shared.borrow_mut().clock = 1_700_000_000.0 + (number as f64) * 10.0;
        println!("step {number} {}", fields[0]);
        match fields[0] {
            "base" => {
                let (id, text) = (arg(fields[1]).unwrap(), arg(fields[2]));
                match text {
                    Some(text) => shared.borrow_mut().bases.insert(id, text),
                    None => shared.borrow_mut().bases.remove(&id),
                };
            }
            "version" => {
                {
                    let mut s = shared.borrow_mut();
                    s.build = arg(fields[1]).unwrap();
                    s.abi = arg(fields[2]).unwrap();
                    s.revision = fields[3].parse().unwrap();
                    s.tracked = fields[4] == "1";
                }
                refresh(&mut reconciler);
            }
            "served" => {
                let (id, hash) = (arg(fields[1]).unwrap(), arg(fields[2]));
                match hash {
                    Some(hash) => shared.borrow_mut().served.insert(id, hash),
                    None => shared.borrow_mut().served.remove(&id),
                };
            }
            "write" => {
                let (id, source, request, base) = (
                    arg(fields[1]).unwrap(),
                    arg(fields[2]).unwrap(),
                    arg(fields[3]).unwrap(),
                    arg(fields[4]),
                );
                let result = reconciler.resolver.folder.write_override(
                    &id,
                    &source,
                    &request,
                    base.as_deref(),
                    State::Current,
                );
                println!(
                    "wrote {}",
                    result.map_or_else(|e| format!("error {}", hexs(&e.0)), |_| "ok".into())
                );
            }
            "raw" => {
                let name = arg(fields[1]).unwrap();
                fs::write(folder.join(&name), unhex(fields[2])).unwrap();
            }
            "del" => {
                let _ = fs::remove_file(folder.join(arg(fields[1]).unwrap()));
            }
            "lock" => {
                *locked_prefix.borrow_mut() = arg(fields[1]);
                let prefix = locked_prefix.clone();
                reconciler.resolver.locked_screen = Some(Rc::new(move |id: &str| {
                    prefix
                        .borrow()
                        .as_ref()
                        .is_some_and(|p| id.starts_with(p.as_str()))
                }));
                reconciler.resolver.sync_folder();
            }
            "recon_all" => {
                let ids: Option<BTreeSet<String>> =
                    (fields[1] != "-").then(|| fields[1].split(',').map(String::from).collect());
                for (id, outcome) in reconciler.reconcile_all(ids.as_ref()) {
                    println!("outcome {id} {}", dump_outcome(&outcome));
                }
            }
            "recon" => {
                let id = arg(fields[1]).unwrap();
                println!("outcome {id} {}", dump_outcome(&reconciler.reconcile(&id)));
            }
            "stale" => {
                let ids: Option<BTreeSet<String>> =
                    (fields[1] != "-").then(|| fields[1].split(',').map(String::from).collect());
                println!("stale {}", reconciler.stale_ids(ids.as_ref()).join(","));
            }
            "redo" => reconciler.mark_redo_requested(&arg(fields[1]).unwrap()),
            "fail" => {
                let result =
                    reconciler.mark_failed(&arg(fields[1]).unwrap(), &arg(fields[2]).unwrap());
                println!(
                    "failed {}",
                    result.map_or_else(|e| format!("error {}", hexs(&e.0)), |_| "ok".into())
                );
            }
            "retry" => {
                let result = reconciler.retry(&arg(fields[1]).unwrap());
                println!(
                    "retry {}",
                    result.map_or_else(|e| format!("error {}", hexs(&e.0)), |_| "ok".into())
                );
            }
            "prev" => {
                let id = arg(fields[1]).unwrap();
                println!(
                    "prev {}",
                    reconciler
                        .previous_source(&id)
                        .map_or("nil".into(), |s| hexs(&s))
                );
            }
            "snapshot" => {
                let mut next = BTreeMap::new();
                for pair in fields[1].split(';').filter(|p| !p.is_empty()) {
                    let (name, bytes) = pair.split_once('=').unwrap();
                    next.insert(String::from_utf8(unhex(name)).unwrap(), unhex(bytes));
                }
                let changed = snapshots.changed(next);
                println!(
                    "changed {}",
                    changed.iter().cloned().collect::<Vec<_>>().join(",")
                );
                println!(
                    "warm {}",
                    SnapshotTracker::warm_ids(&changed)
                        .into_iter()
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
            "reload" => {
                let mut tracker = revision.get();
                tracker.reload();
                revision.set(tracker);
                println!(
                    "latest {} {}",
                    tracker.is_latest(last),
                    tracker.is_latest(tracker.current())
                );
                last = tracker.current();
            }
            other => panic!("unknown step {other}"),
        }
        let mut names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .collect();
        names.sort();
        for name in names {
            println!(
                "file {name} {}",
                fs::read(folder.join(&name)).map_or("-".into(), |b| b
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>())
            );
        }
        for record in reconciler.records() {
            println!("record {}", dump_record(&record));
        }
        println!("ids {}", reconciler.override_ids().join(","));
    }
}
