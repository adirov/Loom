use crate::check::{check_snapshot, moves_on_reason, visual_fingerprint};
use crate::host::{
    CellsHost, EffectScheduler, LoadedPage, PendingEvent, RuntimeLibrary, ScenarioData,
    SharedResources, build_bindings, build_environment,
};
use crate::wire::{Val, val_from_runtime, with_inputs};
use loom_runtime::{
    access::offered_actions,
    controls::{
        Point,
        actions::Tap,
        batch::{Input as ControlInput, Pinch, TimedInput},
        field::{EditKind, TextEdit},
        field_display::FieldUpdate,
        gesture::{FingerEvent, Reach},
        scroll::PageDirection,
        stretch::Motion as StretchMotion,
        wheel::Phase,
    },
    display::{Grid, HostWallpaper},
    layout::{box_model::Size, tree::Kind},
    model::{SlotId, Trust, Value},
    page::{AccessAction, Page, Scroll, Surface},
    session::{Event, Input, ListOp, Session},
};
use std::{
    cell::RefCell,
    sync::Arc,
    time::{Duration, Instant},
};

thread_local! {
    static LAST_PANIC: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown:0:0".to_owned());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_owned()
        };
        LAST_PANIC.with(|slot| {
            *slot.borrow_mut() = Some(format!("{place} {msg}"));
        });
    }));
}

pub fn clear_panic() {
    LAST_PANIC.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

pub fn take_panic() -> Option<String> {
    LAST_PANIC.with(|slot| slot.borrow_mut().take())
}

#[derive(Clone, Copy)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xBF58_476D_1CE4_E5B9;
        Self(if s == 0 { 1 } else { s })
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next() % (bound as u64)) as usize
        }
    }

    pub fn bool(&mut self) -> bool {
        (self.next() & 1) == 1
    }

    pub fn frac(&mut self) -> f64 {
        ((self.next() >> 11) as f64) / ((1u64 << 53) as f64)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum RowMutKind {
    Insert,
    Remove,
    Move,
    Patch,
    Empty,
    Refill,
    ReverseSet,
    ReorderEvent,
}

#[derive(Clone, Debug)]
pub enum Action {
    Recorded(usize),
    Scroll {
        pick: usize,
        delta: f64,
    },
    Wheel {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        phase: u8,
        precise: bool,
    },
    Hover {
        x: f64,
        y: f64,
        leave: bool,
    },
    PressDrag {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        outside: bool,
        cancel: bool,
        clicks: u32,
        drag: bool,
    },
    PressOnly {
        x: f64,
        y: f64,
        drag: bool,
    },
    MoveOnly {
        x: f64,
        y: f64,
    },
    ReleaseOnly {
        x: f64,
        y: f64,
        outside: bool,
        cancel: bool,
    },
    FingerDrag {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        cancel: bool,
    },
    Pinch {
        x: f64,
        y: f64,
        rotate: bool,
        amount: f64,
    },
    ContextMenu {
        x: f64,
        y: f64,
    },
    KeyStep {
        forward: bool,
        key: u8,
    },
    FieldEdit {
        pick: usize,
        op: u8,
        text_idx: u8,
    },
    Resize {
        width: f64,
        height: f64,
    },
    ToggleDark,
    SetScale {
        factor: f64,
        backing: f64,
    },
    ToggleRtl,
    ToggleMotion,
    ToggleAccess,
    SetRowKeep {
        kind: u8,
    },
    RowMut {
        slot_pick: usize,
        kind: RowMutKind,
        salt: u64,
    },
    TurnPage {
        pick: usize,
        dir: u8,
    },
    ScrollMotion {
        pick: usize,
        kind: u8,
    },
    AccessAct {
        pick: usize,
        kind: u8,
    },
    Tick {
        dt: f64,
    },
    SuspendActivate,
    RefreshEnv,
    CloseReopen {
        scenario_pick: usize,
    },
    TargetInteract {
        pick: usize,
        op: u8,
        alt: bool,
    },
    NestedRowMut {
        slot_pick: usize,
        kind: RowMutKind,
        salt: u64,
    },
    RowBurst {
        slot_pick: usize,
        salt: u64,
    },
    CallHandler {
        pick: usize,
        arg_kind: u8,
    },
    SurfaceMut {
        kind: u8,
    },
}

const KEYS: &[&str] = &[
    "return",
    "escape",
    "tab",
    "backspace",
    "delete",
    "left",
    "right",
    "up",
    "down",
    "space",
    "a",
    "home",
    "end",
];

const FIELD_TEXTS: &[&str] = &[
    "hello",
    "Telegram 🚀 Привет мир",
    "line1\nline2\nline3",
    "0123456789",
    "",
    "a very long string to trigger wrapping and scrolling inside input fields across narrow widths",
    "🔥✨🎉",
    "   ",
];

const SIZES: &[(f64, f64)] = &[
    (0.0, 0.0),
    (1.0, 1.0),
    (12.0, 12.0),
    (60.0, 80.0),
    (120.0, 200.0),
    (220.0, 320.0),
    (360.0, 640.0),
    (400.0, 700.0),
    (640.0, 480.0),
    (1024.0, 768.0),
    (1440.0, 900.0),
    (2048.0, 1200.0),
];

impl Action {
    pub fn short(&self) -> String {
        match *self {
            Self::Recorded(i) => format!("rec({i})"),
            Self::Scroll { pick, delta } => format!("scroll({pick},{delta:.1})"),
            Self::Wheel { x, y, dx, dy, phase, precise } => {
                format!("wheel({x:.2},{y:.2},{dx:.1},{dy:.1},{phase},{precise})")
            }
            Self::Hover { x, y, leave } => format!("hover({x:.2},{y:.2},{leave})"),
            Self::PressDrag { x0, y0, x1, y1, outside, cancel, clicks, drag } => {
                format!("drag({x0:.2},{y0:.2}->{x1:.2},{y1:.2},out={outside},can={cancel},c={clicks},d={drag})")
            }
            Self::PressOnly { x, y, drag } => format!("press({x:.2},{y:.2},d={drag})"),
            Self::MoveOnly { x, y } => format!("move({x:.2},{y:.2})"),
            Self::ReleaseOnly { x, y, outside, cancel } => {
                format!("release({x:.2},{y:.2},out={outside},can={cancel})")
            }
            Self::FingerDrag { x0, y0, x1, y1, cancel } => {
                format!("finger({x0:.2},{y0:.2}->{x1:.2},{y1:.2},can={cancel})")
            }
            Self::Pinch { x, y, rotate, amount } => {
                format!("pinch({x:.2},{y:.2},rot={rotate},{amount:.2})")
            }
            Self::ContextMenu { x, y } => format!("menu({x:.2},{y:.2})"),
            Self::KeyStep { forward, key } => format!("key(fwd={forward},{})", KEYS[key as usize % KEYS.len()]),
            Self::FieldEdit { pick, op, text_idx } => format!("field({pick},op={op},t={text_idx})"),
            Self::Resize { width, height } => format!("resize({width:.0}x{height:.0})"),
            Self::ToggleDark => "dark".into(),
            Self::SetScale { factor, backing } => format!("scale({factor},{backing})"),
            Self::ToggleRtl => "rtl".into(),
            Self::ToggleMotion => "motion".into(),
            Self::ToggleAccess => "access".into(),
            Self::SetRowKeep { kind } => format!("rowkeep({kind})"),
            Self::RowMut { slot_pick, kind, salt } => format!("rowmut({slot_pick},{kind:?},{salt})"),
            Self::TurnPage { pick, dir } => format!("turnpage({pick},{dir})"),
            Self::ScrollMotion { pick, kind } => format!("smotion({pick},{kind})"),
            Self::AccessAct { pick, kind } => format!("a11y({pick},{kind})"),
            Self::Tick { dt } => format!("tick({dt:.4})"),
            Self::SuspendActivate => "suspend_activate".into(),
            Self::RefreshEnv => "refresh_env".into(),
            Self::CloseReopen { scenario_pick } => format!("reopen({scenario_pick})"),
            Self::TargetInteract { pick, op, alt } => format!("target({pick},op={op},alt={alt})"),
            Self::NestedRowMut { slot_pick, kind, salt } => {
                format!("nestmut({slot_pick},{kind:?},{salt})")
            }
            Self::RowBurst { slot_pick, salt } => format!("burst({slot_pick},{salt})"),
            Self::CallHandler { pick, arg_kind } => format!("handler({pick},{arg_kind})"),
            Self::SurfaceMut { kind } => format!("surface({kind})"),
        }
    }
}

pub fn generate_actions(page: &LoadedPage, seed: u64, count: usize) -> (usize, Vec<Action>) {
    let mut rng = Rng::new(seed);
    let initial_scenario = rng.usize(page.scenarios.len().max(1));
    let rec_len = page
        .scenarios
        .get(initial_scenario)
        .map_or(0, |s| s.recorded_steps.len());
    let mut actions = Vec::with_capacity(count);
    for _ in 0..count {
        let roll = rng.usize(100);
        let action = if roll < 14 && rec_len > 0 {
            Action::Recorded(rng.usize(rec_len))
        } else if roll < 30 {
            Action::TargetInteract {
                pick: rng.usize(64),
                op: rng.usize(10) as u8,
                alt: rng.bool(),
            }
        } else if roll < 40 {
            let sign = if rng.bool() { 1.0 } else { -1.0 };
            let delta = match rng.usize(5) {
                0 => sign * (1.0 + rng.usize(15) as f64),
                1 => sign * (20.0 + rng.usize(120) as f64),
                2 => sign * (200.0 + rng.usize(1200) as f64),
                3 => sign * (5000.0 + rng.usize(50_000) as f64),
                _ => sign * 100_000.0,
            };
            Action::Scroll {
                pick: rng.usize(16),
                delta,
            }
        } else if roll < 46 {
            let sign_x = if rng.bool() { 1.0 } else { -1.0 };
            let sign_y = if rng.bool() { 1.0 } else { -1.0 };
            let mag = match rng.usize(4) {
                0 => 2.0,
                1 => 25.0,
                2 => 400.0,
                _ => 20_000.0,
            };
            Action::Wheel {
                x: rng.frac(),
                y: rng.frac(),
                dx: if rng.bool() { sign_x * mag } else { 0.0 },
                dy: sign_y * mag,
                phase: rng.usize(6) as u8,
                precise: rng.bool(),
            }
        } else if roll < 51 {
            Action::Hover {
                x: rng.frac() * 1.4 - 0.2,
                y: rng.frac() * 1.4 - 0.2,
                leave: rng.usize(3) == 0,
            }
        } else if roll < 55 {
            Action::PressDrag {
                x0: rng.frac(),
                y0: rng.frac(),
                x1: rng.frac() * 1.6 - 0.3,
                y1: rng.frac() * 1.6 - 0.3,
                outside: rng.usize(3) == 0,
                cancel: rng.usize(4) == 0,
                clicks: (rng.usize(2) + 1) as u32,
                drag: rng.bool(),
            }
        } else if roll < 59 {
            match rng.usize(3) {
                0 => Action::PressOnly {
                    x: rng.frac(),
                    y: rng.frac(),
                    drag: rng.bool(),
                },
                1 => Action::MoveOnly {
                    x: rng.frac() * 1.6 - 0.3,
                    y: rng.frac() * 1.6 - 0.3,
                },
                _ => Action::ReleaseOnly {
                    x: rng.frac() * 1.6 - 0.3,
                    y: rng.frac() * 1.6 - 0.3,
                    outside: rng.bool(),
                    cancel: rng.usize(3) == 0,
                },
            }
        } else if roll < 62 {
            Action::FingerDrag {
                x0: rng.frac(),
                y0: rng.frac(),
                x1: rng.frac() * 1.4 - 0.2,
                y1: rng.frac() * 1.4 - 0.2,
                cancel: rng.bool(),
            }
        } else if roll < 64 {
            Action::Pinch {
                x: rng.frac(),
                y: rng.frac(),
                rotate: rng.bool(),
                amount: (rng.frac() - 0.5) * 2.0,
            }
        } else if roll < 66 {
            Action::ContextMenu {
                x: rng.frac(),
                y: rng.frac(),
            }
        } else if roll < 71 {
            Action::KeyStep {
                forward: rng.bool(),
                key: rng.usize(KEYS.len()) as u8,
            }
        } else if roll < 76 {
            Action::FieldEdit {
                pick: rng.usize(16),
                op: rng.usize(5) as u8,
                text_idx: rng.usize(FIELD_TEXTS.len()) as u8,
            }
        } else if roll < 81 {
            let (width, height) = SIZES[rng.usize(SIZES.len())];
            Action::Resize { width, height }
        } else if roll < 83 {
            Action::ToggleDark
        } else if roll < 85 {
            let (factor, backing) = match rng.usize(4) {
                0 => (1.0, 1.0),
                1 => (1.0, 2.0),
                2 => (2.0, 1.0),
                _ => (1.5, 2.0),
            };
            Action::SetScale { factor, backing }
        } else if roll < 87 {
            match rng.usize(5) {
                0 => Action::ToggleRtl,
                1 => Action::ToggleMotion,
                2 => Action::ToggleAccess,
                3 => Action::SetRowKeep {
                    kind: rng.usize(4) as u8,
                },
                _ => Action::SurfaceMut {
                    kind: rng.usize(7) as u8,
                },
            }
        } else if roll < 91 {
            let kind = match rng.usize(8) {
                0 => RowMutKind::Insert,
                1 => RowMutKind::Remove,
                2 => RowMutKind::Move,
                3 => RowMutKind::Patch,
                4 => RowMutKind::Empty,
                5 => RowMutKind::Refill,
                6 => RowMutKind::ReverseSet,
                _ => RowMutKind::ReorderEvent,
            };
            Action::RowMut {
                slot_pick: rng.usize(16),
                kind,
                salt: rng.next(),
            }
        } else if roll < 94 {
            if rng.bool() {
                let kind = match rng.usize(5) {
                    0 => RowMutKind::Insert,
                    1 => RowMutKind::Remove,
                    2 => RowMutKind::Move,
                    3 => RowMutKind::Patch,
                    _ => RowMutKind::Empty,
                };
                Action::NestedRowMut {
                    slot_pick: rng.usize(16),
                    kind,
                    salt: rng.next(),
                }
            } else {
                Action::RowBurst {
                    slot_pick: rng.usize(16),
                    salt: rng.next(),
                }
            }
        } else if roll < 97 {
            if rng.usize(3) == 0 {
                Action::CallHandler {
                    pick: rng.usize(32),
                    arg_kind: rng.usize(5) as u8,
                }
            } else {
                let dt = match rng.usize(4) {
                    0 => 0.0,
                    1 => 1.0 / 120.0,
                    2 => 1.0 / 60.0,
                    _ => 5.0,
                };
                Action::Tick { dt }
            }
        } else {
            match rng.usize(5) {
                0 => Action::CloseReopen {
                    scenario_pick: rng.usize(page.scenarios.len().max(1)),
                },
                1 => Action::TurnPage {
                    pick: rng.usize(8),
                    dir: rng.usize(4) as u8,
                },
                2 => Action::ScrollMotion {
                    pick: rng.usize(8),
                    kind: rng.usize(5) as u8,
                },
                3 => Action::AccessAct {
                    pick: rng.usize(32),
                    kind: rng.usize(32) as u8,
                },
                _ => {
                    if rng.bool() {
                        Action::SuspendActivate
                    } else {
                        Action::RefreshEnv
                    }
                }
            }
        };
        actions.push(action);
    }
    (initial_scenario, actions)
}

#[derive(Clone, Debug)]
pub struct Fault {
    pub kind: &'static str,
    pub step_index: usize,
    pub message: String,
    pub location: String,
}

pub struct RunOptions {
    pub check_timing_ms: Option<u64>,
    pub check_quiet: bool,
}

struct LiveRun<'a> {
    page_data: &'a LoadedPage,
    shared: &'a SharedResources,
    scenario_idx: usize,
    lib: Arc<RuntimeLibrary>,
    sched: EffectScheduler,
    surface: Surface,
    host: CellsHost,
    page: Page<'static>,
    next_row_id: i64,
    field_edits: std::collections::HashMap<u64, TextEdit>,
}

fn slot_id(doc: &loom_runtime::document::Document<'_>, name: &str) -> Option<SlotId> {
    doc.slots
        .iter()
        .position(|s| doc.constants.string(s.name) == Some(name))
        .map(|i| SlotId(i as u32))
}

fn instance_by_id(session: &Session<'_>, id: &str) -> Option<u32> {
    for (index, node) in session.instances().iter().enumerate() {
        let Some(props) = node.properties.slice(session.properties()) else {
            continue;
        };
        if props
            .iter()
            .any(|p| p.key == 48 && session.values().text(p.value).as_deref() == Ok(id))
        {
            return Some(index as u32);
        }
    }
    None
}

fn open_live<'a>(
    page_data: &'a LoadedPage,
    shared: &'a SharedResources,
    scenario_idx: usize,
) -> Result<LiveRun<'a>, Fault> {
    clear_panic();
    let idx = scenario_idx % page_data.scenarios.len().max(1);
    let scenario = &page_data.scenarios[idx];
    let lib = Arc::new(RuntimeLibrary::new(scenario));
    let env = build_environment(shared, lib.clone(), &scenario.translations).map_err(|e| Fault {
        kind: "error",
        step_index: 0,
        message: e,
        location: String::new(),
    })?;
    let bindings = build_bindings(&page_data.functions);
    let mut surface = Surface {
        viewport: Size {
            width: scenario.width.clamp(0.0, 4096.0),
            height: scenario.height.clamp(0.0, 4096.0),
        },
        now: 0.0,
        indicator: None,
        reduces_motion: false,
        reduces_transparency: false,
        flat_glass: false,
        nests_glass: false,
        raises_thumbs: false,
        overflows_viewport: false,
        button_feedback: Default::default(),
        inactive: false,
        app_active: false,
        draws_below: 0.,
        fields: Default::default(),
        grid: Grid {
            factor: 1.0,
            backing: 1.0,
        },
        dark: scenario.dark,
        right_to_left: scenario.rtl,
        row_keep: Some(4.0),
        resources: 1,
        accessibility: true,
        rests: false,
        renders_frames: false,
        capturing: false,
        layout_only: false,
    };
    let mut host = CellsHost;
    let doc = loom_runtime::document::decode(
        &page_data.loomb,
        loom_runtime::binary::DecodeProfile::Bundled,
    )
    .map_err(|e| Fault {
        kind: "decode",
        step_index: 0,
        message: format!("{e}"),
        location: String::new(),
    })?;
    let mut slot_pairs: Vec<(SlotId, Val)> = Vec::new();
    for (k, v) in &scenario.initial_state {
        if let Some(sid) = slot_id(&doc, k) {
            slot_pairs.push((sid, v.clone()));
        }
    }
    let vals: Vec<Val> = slot_pairs.iter().map(|(_, v)| v.clone()).collect();
    let opened = with_inputs(&vals, |inputs| {
        let initial: Vec<(SlotId, Input<'_>)> = slot_pairs
            .iter()
            .zip(inputs)
            .map(|((sid, _), &inp)| (*sid, inp))
            .collect();
        Page::open_owned_with_environment(
            &page_data.loomb,
            Trust::App,
            &initial,
            &bindings,
            env,
            surface,
            &mut host,
        )
    });
    let mut page = match opened {
        Ok(p) => p,
        Err(err) => {
            let panic_info = take_panic();
            let (kind, location, msg) = if let Some(p) = panic_info {
                let (loc, rest) = p.split_once(' ').unwrap_or(("", &p));
                ("panic", loc.to_owned(), format!("open: {rest} ({err:?})"))
            } else {
                ("error", String::new(), format!("open: {err:?}"))
            };
            return Err(Fault {
                kind,
                step_index: 0,
                message: msg,
                location,
            });
        }
    };
    let mut sched = EffectScheduler::new();
    if let Ok(snap) = page.snapshot() {
        sched.collect(snap.session, scenario);
        if let Err(e) = check_snapshot(&snap) {
            return Err(Fault {
                kind: "nan_or_invariant",
                step_index: 0,
                message: format!("open: {e}"),
                location: String::new(),
            });
        }
    }
    if scenario.rtl
        && let Some(sid) = slot_id(&doc, "env.rtl")
    {
        let _ = page.step(&[Event::Set(sid, Input::Bool(true))], &[], surface, &mut host);
    }
    surface.now = 0.0;
    Ok(LiveRun {
        page_data,
        shared,
        scenario_idx: idx,
        lib,
        sched,
        surface,
        host,
        page,
        next_row_id: 900_000,
        field_edits: std::collections::HashMap::new(),
    })
}

fn phase_from_u8(v: u8) -> Phase {
    match v % 6 {
        0 => Phase::None,
        1 => Phase::MayBegin,
        2 => Phase::Began,
        3 => Phase::Changed,
        4 => Phase::Ended,
        _ => Phase::Cancelled,
    }
}

fn make_fresh_row(sample: Option<&Val>, fresh_id: i64) -> Val {
    match sample {
        Some(Val::Record(fields)) => {
            let mut out = Vec::with_capacity(fields.len() + 1);
            let mut had_id = false;
            for (k, v) in fields {
                if k == "id" || k == "key" {
                    had_id = true;
                    match v {
                        Val::Text(_) => out.push((k.clone(), Val::Text(format!("rnd_{fresh_id}")))),
                        _ => out.push((k.clone(), Val::Int(fresh_id))),
                    }
                } else {
                    out.push((k.clone(), v.clone()));
                }
            }
            if !had_id {
                out.push(("id".into(), Val::Int(fresh_id)));
            }
            Val::Record(out)
        }
        Some(Val::Int(_)) => Val::Int(1 + (fresh_id % 4)),
        Some(Val::Text(_)) => Val::Text(format!("item_{fresh_id}")),
        Some(other) => other.clone(),
        None => Val::Record(vec![
            ("id".into(), Val::Int(fresh_id)),
            ("title".into(), Val::Text(format!("Row {fresh_id}"))),
        ]),
    }
}

fn row_key_of(val: &Val) -> Val {
    val.field("id")
        .or_else(|| val.field("key"))
        .cloned()
        .unwrap_or_else(|| val.clone())
}

fn make_tap(w: f64, h: f64) -> impl FnMut(u32, Option<Point>, bool) -> Tap {
    move |_, local, _| {
        let p = local.unwrap_or(Point {
            x: w * 0.5,
            y: h * 0.5,
        });
        Tap {
            local: p,
            window: p,
            modifiers: 0,
        }
    }
}

impl<'a> LiveRun<'a> {
    fn scenario(&self) -> &'a ScenarioData {
        &self.page_data.scenarios[self.scenario_idx]
    }

    fn drain_due(&mut self, step_index: usize) -> Result<(), Fault> {
        let mut delivered = 0usize;
        while delivered < 8 {
            let due = self.sched.take_due(self.surface.now);
            if due.is_empty() {
                break;
            }
            for (_, ev) in due {
                delivered += 1;
                let res = match ev {
                    PendingEvent::Source {
                        slot,
                        generation,
                        value,
                    } => with_inputs(&[value], |inp| {
                        self.page
                            .step(
                                &[Event::Source {
                                    slot,
                                    generation,
                                    value: inp[0],
                                }],
                                &[],
                                self.surface,
                                &mut self.host,
                            )
                            .map(|_| ())
                    }),
                    PendingEvent::Reply {
                        request,
                        branch,
                        answer,
                    } => match answer {
                        Ok(v) => with_inputs(&[v], |inp| {
                            self.page
                                .step(
                                    &[Event::Reply {
                                        request,
                                        branch,
                                        answer: Ok(inp[0]),
                                    }],
                                    &[],
                                    self.surface,
                                    &mut self.host,
                                )
                                .map(|_| ())
                        }),
                        Err(e) => with_inputs(&[e], |inp| {
                            self.page
                                .step(
                                    &[Event::Reply {
                                        request,
                                        branch,
                                        answer: Err(inp[0]),
                                    }],
                                    &[],
                                    self.surface,
                                    &mut self.host,
                                )
                                .map(|_| ())
                        }),
                    },
                    PendingEvent::Handler { name, args } => with_inputs(&args, |inp| {
                        self.page
                            .step(
                                &[Event::Handler(&name, inp)],
                                &[],
                                self.surface,
                                &mut self.host,
                            )
                            .map(|_| ())
                    }),
                };
                match res {
                    Ok(()) => {
                        let snap = self.page.snapshot().map_err(|e| Fault {
                            kind: "error",
                            step_index,
                            message: format!("pending snapshot: {e:?}"),
                            location: String::new(),
                        })?;
                        self.sched.collect(snap.session, self.scenario());
                        check_snapshot(&snap).map_err(|e| Fault {
                            kind: "nan_or_invariant",
                            step_index,
                            message: e,
                            location: String::new(),
                        })?;
                    }
                    Err(err) => {
                        if let Some(p) = take_panic() {
                            let (loc, rest) = p.split_once(' ').unwrap_or(("", &p));
                            return Err(Fault {
                                kind: "panic",
                                step_index,
                                message: format!("pending delivery: {rest} ({err:?})"),
                                location: loc.to_owned(),
                            });
                        }
                        if matches!(err, loom_runtime::values::Error::PageFault) {
                            return Err(Fault {
                                kind: "error",
                                step_index,
                                message: format!("pending delivery failed page: {err:?}"),
                                location: String::new(),
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn execute(&mut self, action: &Action, step_index: usize) -> Result<(), Fault> {
        clear_panic();
        let w = self.surface.viewport.width.max(1.0);
        let h = self.surface.viewport.height.max(1.0);
        let mut step_result: Result<(), loom_runtime::values::Error> = Ok(());

        match action {
            Action::Recorded(rec_idx) => {
                let steps = &self.scenario().recorded_steps;
                if let Some(rec) = steps.get(*rec_idx) {
                    match rec.op.as_str() {
                        "set" => {
                            if let Some(fields) = rec.arg.as_record()
                                && let Ok(snap) = self.page.snapshot()
                            {
                                let mut pairs: Vec<(SlotId, Val)> = Vec::new();
                                for (k, v) in fields {
                                    if let Some(sid) = slot_id(snap.session.document(), k) {
                                        pairs.push((sid, v.strip_spans()));
                                    }
                                }
                                let vals: Vec<Val> = pairs.iter().map(|(_, v)| v.clone()).collect();
                                step_result = with_inputs(&vals, |inputs| {
                                    let evs: Vec<Event<'_>> = pairs
                                        .iter()
                                        .zip(inputs)
                                        .map(|((sid, _), &inp)| Event::Set(*sid, inp))
                                        .collect();
                                    self.page
                                        .step(&evs, &[], self.surface, &mut self.host)
                                        .map(|_| ())
                                });
                            }
                        }
                        "handle" => {
                            if let Some(items) = rec.arg.as_list()
                                && let Some(name) = items.first().and_then(Val::as_str)
                            {
                                let rest: Vec<Val> =
                                    items[1..].iter().map(Val::strip_spans).collect();
                                step_result = with_inputs(&rest, |inputs| {
                                    self.page
                                        .step(
                                            &[Event::Handler(name, inputs)],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                        }
                        "advance" => {
                            let dt = 1.0 / 60.0;
                            self.surface.now += dt;
                            self.lib.set_clock(self.surface.now);
                            self.sched.now = self.surface.now;
                            step_result = self
                                .page
                                .step(
                                    &[Event::Clock(self.surface.now)],
                                    &[],
                                    self.surface,
                                    &mut self.host,
                                )
                                .map(|_| ());
                        }
                        "scroll" | "scrollIfPresent" => {
                            let mut target_inst = None;
                            let mut delta = 240.0;
                            if let Ok(snap) = self.page.snapshot() {
                                if let Some(args) = rec.arg.as_list() {
                                    if let Some(id) = args.first().and_then(Val::as_str) {
                                        target_inst = instance_by_id(snap.session, id);
                                    }
                                    if let Some(d) = args.last().and_then(Val::as_f64)
                                        && d.is_finite()
                                    {
                                        delta = d.clamp(-100_000.0, 100_000.0);
                                    }
                                }
                                if target_inst.is_none() {
                                    target_inst = (0..snap.session.instances().len())
                                        .find(|&i| {
                                            snap.layout.element(i).is_some_and(|e| {
                                                matches!(
                                                    snap.layout.layout.n(e).kind,
                                                    Kind::Scroll | Kind::HScroll
                                                )
                                            })
                                        })
                                        .map(|i| i as u32);
                                }
                            }
                            if let Some(inst) = target_inst {
                                step_result = self
                                    .page
                                    .step(
                                        &[],
                                        &[Scroll {
                                            instance: inst,
                                            distance: delta,
                                        }],
                                        self.surface,
                                        &mut self.host,
                                    )
                                    .map(|_| ());
                            }
                        }
                        "tap" | "select" | "type" | "menu" | "focus" | "move" => {
                            if let Some(args) = rec.arg.as_list()
                                && let Some(id) = args.first().and_then(Val::as_str)
                                && let Ok(snap) = self.page.snapshot()
                                && let Some(inst) = instance_by_id(snap.session, id)
                                && let Some(e) = snap.layout.element(inst as usize)
                            {
                                let f = snap.layout.layout.n(e).frame;
                                let pt = Point {
                                    x: f.x + f.width * 0.5,
                                    y: f.y + f.height * 0.5,
                                };
                                let t = self.surface.now;
                                if rec.op == "tap" {
                                    let inputs = [
                                        TimedInput {
                                            time: t,
                                            event: ControlInput::Press { point: pt },
                                        },
                                        TimedInput {
                                            time: t,
                                            event: ControlInput::Release {
                                                point: pt,
                                                window_local: Some(pt),
                                                cancelled: false,
                                            },
                                        },
                                    ];
                                    step_result = self
                                        .page
                                        .step_inputs(
                                            &[],
                                            &inputs,
                                            self.surface,
                                            &mut self.host,
                                            make_tap(w, h),
                                        )
                                        .map(|_| ());
                                } else if rec.op == "focus" {
                                    let inputs = [TimedInput {
                                        time: t,
                                        event: ControlInput::Focus(Some(inst)),
                                    }];
                                    step_result = self
                                        .page
                                        .step_inputs(
                                            &[],
                                            &inputs,
                                            self.surface,
                                            &mut self.host,
                                            make_tap(w, h),
                                        )
                                        .map(|_| ());
                                } else if rec.op == "menu" {
                                    let inputs = [TimedInput {
                                        time: t,
                                        event: ControlInput::ContextMenu {
                                            point: pt,
                                            segments: None,
                                        },
                                    }];
                                    step_result = self
                                        .page
                                        .step_inputs(
                                            &[],
                                            &inputs,
                                            self.surface,
                                            &mut self.host,
                                            make_tap(w, h),
                                        )
                                        .map(|_| ());
                                } else if rec.op == "select"
                                    && let Some(idx) = args.get(1).and_then(Val::as_int)
                                    && idx >= 0
                                {
                                    let inputs = [TimedInput {
                                        time: t,
                                        event: ControlInput::Pick {
                                            instance: inst,
                                            index: idx as usize,
                                        },
                                    }];
                                    step_result = self
                                        .page
                                        .step_inputs(
                                            &[],
                                            &inputs,
                                            self.surface,
                                            &mut self.host,
                                            make_tap(w, h),
                                        )
                                        .map(|_| ());
                                } else if rec.op == "type"
                                    && let Some(text) = args.get(1).and_then(Val::as_str)
                                {
                                    let identity = snap.session.instances()[inst as usize].identity;
                                    let edit = self
                                        .field_edits
                                        .entry(identity.0)
                                        .or_insert_with(|| TextEdit::new("", 4096, true));
                                    let end = edit.text().encode_utf16().count();
                                    edit.select(end, end);
                                    let _ = edit.replace(
                                        &loom_runtime::controls::characters::AsciiCharacters,
                                        text,
                                        EditKind::Typing,
                                    );
                                    let edit_clone = edit.clone();
                                    let inputs = [
                                        TimedInput {
                                            time: t,
                                            event: ControlInput::Focus(Some(inst)),
                                        },
                                        TimedInput {
                                            time: t,
                                            event: ControlInput::Field(FieldUpdate {
                                                identity,
                                                edit: &edit_clone,
                                                key_window: true,
                                            }),
                                        },
                                    ];
                                    step_result = self
                                        .page
                                        .step_inputs(
                                            &[],
                                            &inputs,
                                            self.surface,
                                            &mut self.host,
                                            make_tap(w, h),
                                        )
                                        .map(|_| ());
                                }
                            }
                        }
                        _ => {
                            step_result = self
                                .page
                                .step(&[], &[], self.surface, &mut self.host)
                                .map(|_| ());
                        }
                    }
                }
            }
            Action::Scroll { pick, delta } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let scrolls: Vec<u32> = (0..snap.session.instances().len())
                        .filter(|&i| {
                            snap.layout.element(i).is_some_and(|e| {
                                matches!(
                                    snap.layout.layout.n(e).kind,
                                    Kind::Scroll | Kind::HScroll
                                )
                            })
                        })
                        .map(|i| i as u32)
                        .collect();
                    if scrolls.is_empty() {
                        None
                    } else {
                        Some(scrolls[*pick % scrolls.len()])
                    }
                });
                if let Some(inst) = target {
                    step_result = self
                        .page
                        .step(
                            &[],
                            &[Scroll {
                                instance: inst,
                                distance: *delta,
                            }],
                            self.surface,
                            &mut self.host,
                        )
                        .map(|_| ());
                }
            }
            Action::Wheel { x, y, dx, dy, phase, precise } => {
                let t = self.surface.now;
                let inputs = [TimedInput {
                    time: t,
                    event: ControlInput::Wheel {
                        point: Point { x: x * w, y: y * h },
                        dx: *dx,
                        dy: *dy,
                        phase: phase_from_u8(*phase),
                        momentum: Phase::None,
                        precise: *precise,
                        modifiers: 0,
                        inverted: false,
                    },
                }];
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::Hover { x, y, leave } => {
                let t = self.surface.now;
                let pt = Point { x: x * w, y: y * h };
                let inputs = [TimedInput {
                    time: t,
                    event: ControlInput::Hover {
                        point: pt,
                        leave_local: if *leave { Some(Point { x: -50.0, y: -50.0 }) } else { None },
                        content_changed: false,
                    },
                }];
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::PressDrag { x0, y0, x1, y1, outside, cancel, clicks, drag } => {
                let t = self.surface.now;
                let p0 = Point { x: x0 * w, y: y0 * h };
                let p1 = if *outside {
                    Point { x: -100.0, y: h + 100.0 }
                } else {
                    Point { x: x1 * w, y: y1 * h }
                };
                let mut inputs = Vec::new();
                if *drag {
                    inputs.push(TimedInput {
                        time: t,
                        event: ControlInput::Press { point: p0 },
                    });
                    inputs.push(TimedInput {
                        time: t,
                        event: ControlInput::DragBegin { point: p0 },
                    });
                    inputs.push(TimedInput {
                        time: t + 0.008,
                        event: ControlInput::MovePress {
                            point: p1,
                            threshold: 4.0,
                        },
                    });
                    inputs.push(TimedInput {
                        time: t + 0.008,
                        event: ControlInput::DragMove {
                            point: p1,
                            threshold: 4.0,
                            modifiers: 0,
                        },
                    });
                    inputs.push(TimedInput {
                        time: t + 0.016,
                        event: ControlInput::DragEnd {
                            point: p1,
                            threshold: 4.0,
                            modifiers: 0,
                        },
                    });
                    if *cancel {
                        inputs.push(TimedInput {
                            time: t + 0.016,
                            event: ControlInput::CancelPress,
                        });
                    } else {
                        inputs.push(TimedInput {
                            time: t + 0.016,
                            event: ControlInput::Release {
                                point: p1,
                                window_local: (!*outside).then_some(p1),
                                cancelled: false,
                            },
                        });
                    }
                } else {
                    inputs.push(TimedInput {
                        time: t,
                        event: ControlInput::ClickPress {
                            point: p0,
                            clicks: *clicks,
                        },
                    });
                    if *clicks > 1 {
                        inputs.push(TimedInput {
                            time: t,
                            event: ControlInput::DoubleTap {
                                point: p0,
                                clicks: *clicks,
                            },
                        });
                    }
                    inputs.push(TimedInput {
                        time: t + 0.016,
                        event: ControlInput::CheckHold {
                            point: p0,
                            window_hit: !*outside,
                            shown: true,
                        },
                    });
                    inputs.push(TimedInput {
                        time: t + 0.016,
                        event: ControlInput::Release {
                            point: p1,
                            window_local: (!*outside).then_some(p1),
                            cancelled: *cancel,
                        },
                    });
                }
                self.surface.now = t + 0.016;
                self.lib.set_clock(self.surface.now);
                self.sched.now = self.surface.now;
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::PressOnly { x, y, drag } => {
                let t = self.surface.now;
                let p = Point { x: x * w, y: y * h };
                let mut inputs = vec![TimedInput {
                    time: t,
                    event: ControlInput::Press { point: p },
                }];
                if *drag {
                    inputs.push(TimedInput {
                        time: t,
                        event: ControlInput::DragBegin { point: p },
                    });
                }
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::MoveOnly { x, y } => {
                let t = self.surface.now;
                let p = Point { x: x * w, y: y * h };
                let inputs = [
                    TimedInput {
                        time: t,
                        event: ControlInput::MovePress {
                            point: p,
                            threshold: 4.0,
                        },
                    },
                    TimedInput {
                        time: t,
                        event: ControlInput::DragMove {
                            point: p,
                            threshold: 4.0,
                            modifiers: 0,
                        },
                    },
                ];
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::ReleaseOnly { x, y, outside, cancel } => {
                let t = self.surface.now;
                let p = if *outside {
                    Point { x: -120.0, y: h + 120.0 }
                } else {
                    Point { x: x * w, y: y * h }
                };
                let inputs = [
                    TimedInput {
                        time: t,
                        event: ControlInput::DragEnd {
                            point: p,
                            threshold: 4.0,
                            modifiers: 0,
                        },
                    },
                    TimedInput {
                        time: t,
                        event: if *cancel {
                            ControlInput::CancelPress
                        } else {
                            ControlInput::Release {
                                point: p,
                                window_local: (!*outside).then_some(p),
                                cancelled: false,
                            }
                        },
                    },
                ];
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::FingerDrag { x0, y0, x1, y1, cancel } => {
                let t = self.surface.now;
                let p0 = Point { x: x0 * w, y: y0 * h };
                let p1 = Point { x: x1 * w, y: y1 * h };
                let inputs = [
                    TimedInput {
                        time: t,
                        event: ControlInput::Finger {
                            event: FingerEvent::Down,
                            point: p0,
                            reach: Reach::Immediate,
                        },
                    },
                    TimedInput {
                        time: t + 0.008,
                        event: ControlInput::Finger {
                            event: FingerEvent::Move,
                            point: p1,
                            reach: Reach::Immediate,
                        },
                    },
                    TimedInput {
                        time: t + 0.016,
                        event: ControlInput::Finger {
                            event: if *cancel { FingerEvent::Cancel } else { FingerEvent::Up },
                            point: p1,
                            reach: Reach::Immediate,
                        },
                    },
                ];
                self.surface.now = t + 0.016;
                self.lib.set_clock(self.surface.now);
                self.sched.now = self.surface.now;
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::Pinch { x, y, rotate, amount } => {
                let t = self.surface.now;
                let pt = Point { x: x * w, y: y * h };
                let kind = if *rotate { Pinch::Rotate } else { Pinch::Magnify };
                let inputs = [
                    TimedInput {
                        time: t,
                        event: ControlInput::Pinch {
                            kind,
                            point: pt,
                            phase: Phase::Began,
                            amount: 0.0,
                        },
                    },
                    TimedInput {
                        time: t + 0.008,
                        event: ControlInput::Pinch {
                            kind,
                            point: pt,
                            phase: Phase::Changed,
                            amount: *amount,
                        },
                    },
                    TimedInput {
                        time: t + 0.016,
                        event: ControlInput::Pinch {
                            kind,
                            point: pt,
                            phase: Phase::Ended,
                            amount: *amount,
                        },
                    },
                ];
                self.surface.now = t + 0.016;
                self.lib.set_clock(self.surface.now);
                self.sched.now = self.surface.now;
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::ContextMenu { x, y } => {
                let t = self.surface.now;
                let inputs = [TimedInput {
                    time: t,
                    event: ControlInput::ContextMenu {
                        point: Point { x: x * w, y: y * h },
                        segments: None,
                    },
                }];
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::KeyStep { forward, key } => {
                let t = self.surface.now;
                let key_name = KEYS[*key as usize % KEYS.len()];
                let inputs = [
                    TimedInput {
                        time: t,
                        event: ControlInput::Traverse { forward: *forward },
                    },
                    TimedInput {
                        time: t,
                        event: ControlInput::Key(key_name),
                    },
                ];
                step_result = self
                    .page
                    .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                    .map(|_| ());
            }
            Action::FieldEdit { pick, op, text_idx } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let fields: Vec<(u32, loom_runtime::identity::InstanceId, Option<SlotId>, bool)> =
                        (0..snap.session.instances().len())
                            .filter_map(|i| {
                                let e = snap.layout.element(i)?;
                                let kind = snap.layout.layout.n(e).kind;
                                if matches!(
                                    kind,
                                    Kind::TextField
                                        | Kind::SearchField
                                        | Kind::TokenField
                                        | Kind::CodeField
                                ) {
                                    let inst = snap.session.instances()[i];
                                    let props = inst.properties.slice(snap.session.properties())?;
                                    let binding = props.iter().find_map(|p| p.binding);
                                    let on_change =
                                        props.iter().any(|p| p.key == 36 && p.action.is_some());
                                    Some((i as u32, inst.identity, binding, on_change))
                                } else {
                                    None
                                }
                            })
                            .collect();
                    if fields.is_empty() {
                        None
                    } else {
                        Some(fields[*pick % fields.len()])
                    }
                });
                if let Some((inst, identity, binding, on_change)) = target {
                    let edit = self
                        .field_edits
                        .entry(identity.0)
                        .or_insert_with(|| TextEdit::new("", 4096, true));
                    let sample = FIELD_TEXTS[*text_idx as usize % FIELD_TEXTS.len()];
                    let chars = loom_runtime::controls::characters::AsciiCharacters;
                    match *op % 5 {
                        0 => {
                            let end = edit.text().encode_utf16().count();
                            edit.select(end, end);
                            let _ = edit.replace(&chars, sample, EditKind::Typing);
                        }
                        1 => {
                            edit.select(0, edit.text().encode_utf16().count());
                            let _ = edit.replace(&chars, sample, EditKind::Typing);
                        }
                        2 => {
                            let len = edit.text().encode_utf16().count();
                            if len > 0 {
                                edit.delete(&[len.saturating_sub(3)..len]);
                            }
                        }
                        3 => {
                            let len = edit.text().encode_utf16().count();
                            edit.select(0, len);
                        }
                        _ => {
                            edit.select(0, edit.text().encode_utf16().count());
                            let _ = edit.replace(&chars, "", EditKind::Deleting);
                        }
                    }
                    let text_now = edit.text().to_owned();
                    let edit_clone = edit.clone();
                    let t = self.surface.now;
                    let mut events = Vec::new();
                    let changed_arg = [Input::Text(&text_now)];
                    if let Some(slot) = binding {
                        events.push(Event::Set(slot, Input::Text(&text_now)));
                    }
                    if on_change {
                        events.push(Event::ActivateWith {
                            instance: inst,
                            property: 36,
                            arguments: &changed_arg,
                        });
                    }
                    let inputs = [
                        TimedInput {
                            time: t,
                            event: ControlInput::Focus(Some(inst)),
                        },
                        TimedInput {
                            time: t,
                            event: ControlInput::Field(FieldUpdate {
                                identity,
                                edit: &edit_clone,
                                key_window: true,
                            }),
                        },
                    ];
                    step_result = self
                        .page
                        .step_inputs(&events, &inputs, self.surface, &mut self.host, make_tap(w, h))
                        .map(|_| ());
                }
            }
            Action::Resize { width, height } => {
                self.surface.viewport = Size {
                    width: *width,
                    height: *height,
                };
                step_result = self
                    .page
                    .step(&[], &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::ToggleDark => {
                self.surface.dark = !self.surface.dark;
                self.lib.set_dark(self.surface.dark);
                step_result = self
                    .page
                    .step(&[], &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::SetScale { factor, backing } => {
                self.surface.grid = Grid {
                    factor: *factor,
                    backing: *backing,
                };
                step_result = self
                    .page
                    .step(&[], &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::ToggleRtl => {
                self.surface.right_to_left = !self.surface.right_to_left;
                let mut evs = Vec::new();
                if let Ok(snap) = self.page.snapshot()
                    && let Some(sid) = slot_id(snap.session.document(), "env.rtl")
                {
                    evs.push(Event::Set(sid, Input::Bool(self.surface.right_to_left)));
                }
                step_result = self
                    .page
                    .step(&evs, &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::ToggleMotion => {
                self.surface.reduces_motion = !self.surface.reduces_motion;
                step_result = self
                    .page
                    .step(&[], &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::ToggleAccess => {
                self.surface.accessibility = !self.surface.accessibility;
                step_result = self
                    .page
                    .step(&[], &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::SetRowKeep { kind } => {
                self.surface.row_keep = match kind % 4 {
                    0 => None,
                    1 => Some(0.0),
                    2 => Some(4.0),
                    _ => Some(200.0),
                };
                step_result = self
                    .page
                    .step(&[], &[], self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::RowMut { slot_pick, kind, salt } => {
                let mut rng = Rng::new(*salt);
                if matches!(kind, RowMutKind::ReorderEvent) {
                    let target = self.page.snapshot().ok().and_then(|snap| {
                        let loops: Vec<(u32, u32)> = (0..snap.session.instances().len())
                            .filter_map(|i| {
                                let inst = snap.session.instances()[i];
                                if inst.kind != 16 {
                                    return None;
                                }
                                let e = snap.layout.element(i)?;
                                let count = snap.layout.layout.children(e).len() as u32;
                                (count >= 2).then_some((i as u32, count))
                            })
                            .collect();
                        if loops.is_empty() {
                            None
                        } else {
                            Some(loops[*slot_pick % loops.len()])
                        }
                    });
                    if let Some((inst, count)) = target {
                        let from = rng.usize(count as usize) as u32;
                        let to = rng.usize(count as usize) as u32;
                        step_result = self
                            .page
                            .step(
                                &[Event::Move {
                                    instance: inst,
                                    from,
                                    to,
                                }],
                                &[],
                                self.surface,
                                &mut self.host,
                            )
                            .map(|_| ());
                    }
                } else {
                    let candidate = self.page.snapshot().ok().and_then(|snap| {
                        let doc = snap.session.document();
                        let state = snap.session.state();
                        let values = snap.session.values();
                        let list_slots: Vec<(SlotId, String, Vec<Val>)> = doc
                            .slots
                            .iter()
                            .enumerate()
                            .filter_map(|(i, s)| {
                                let name = doc.constants.string(s.name)?.to_owned();
                                let cur = state[i];
                                if matches!(cur, Value::List(_))
                                    || self.scenario().list_samples.contains_key(&name)
                                {
                                    let items = match val_from_runtime(values, cur, 0) {
                                        Some(Val::List(v)) => v,
                                        _ => Vec::new(),
                                    };
                                    Some((SlotId(i as u32), name, items))
                                } else {
                                    None
                                }
                            })
                            .collect();
                        if list_slots.is_empty() {
                            None
                        } else {
                            Some(list_slots[*slot_pick % list_slots.len()].clone())
                        }
                    });
                    if let Some((sid, name, items)) = candidate {
                        let sample = items
                            .first()
                            .or_else(|| self.scenario().list_samples.get(&name).and_then(|v| v.first()))
                            .cloned();
                        match kind {
                            RowMutKind::Insert => {
                                self.next_row_id += 1;
                                let row = make_fresh_row(sample.as_ref(), self.next_row_id);
                                let at = rng.usize(items.len() + 1) as i64;
                                step_result = with_inputs(&[row], |inp| {
                                    let ops = [ListOp::Insert { at, record: inp[0] }];
                                    self.page
                                        .step(
                                            &[Event::ListOps {
                                                slot: sid,
                                                field: None,
                                                generation: None,
                                                ops: &ops,
                                            }],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                            RowMutKind::Remove => {
                                if !items.is_empty() {
                                    let idx = rng.usize(items.len());
                                    let key = row_key_of(&items[idx]);
                                    step_result = with_inputs(&[key], |inp| {
                                        let ops = [ListOp::Remove {
                                            key: inp[0],
                                            at: Some(idx),
                                        }];
                                        self.page
                                            .step(
                                                &[Event::ListOps {
                                                    slot: sid,
                                                    field: None,
                                                    generation: None,
                                                    ops: &ops,
                                                }],
                                                &[],
                                                self.surface,
                                                &mut self.host,
                                            )
                                            .map(|_| ())
                                    });
                                }
                            }
                            RowMutKind::Move => {
                                if items.len() >= 2 {
                                    let from = rng.usize(items.len());
                                    let to = rng.usize(items.len()) as i64;
                                    let key = row_key_of(&items[from]);
                                    step_result = with_inputs(&[key], |inp| {
                                        let ops = [ListOp::Move {
                                            key: inp[0],
                                            to,
                                            from: Some(from),
                                        }];
                                        self.page
                                            .step(
                                                &[Event::ListOps {
                                                    slot: sid,
                                                    field: None,
                                                    generation: None,
                                                    ops: &ops,
                                                }],
                                                &[],
                                                self.surface,
                                                &mut self.host,
                                            )
                                            .map(|_| ())
                                    });
                                }
                            }
                            RowMutKind::Patch => {
                                if !items.is_empty() {
                                    let idx = rng.usize(items.len());
                                    let key = row_key_of(&items[idx]);
                                    let mut updated = items[idx].clone();
                                    if let Val::Record(ref mut fields) = updated {
                                        for (k, v) in fields.iter_mut() {
                                            if k != "id" && k != "key" {
                                                match v {
                                                    Val::Bool(b) => *b = !*b,
                                                    Val::Int(n) => *n = n.saturating_add(1),
                                                    Val::Text(s) => {
                                                        if s.len() < 40 {
                                                            s.push('!');
                                                        } else {
                                                            s.truncate(8);
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                                break;
                                            }
                                        }
                                    }
                                    step_result = with_inputs(&[key, updated], |inp| {
                                        let ops = [ListOp::Update {
                                            key: inp[0],
                                            record: inp[1],
                                            at: Some(idx),
                                        }];
                                        self.page
                                            .step(
                                                &[Event::ListOps {
                                                    slot: sid,
                                                    field: None,
                                                    generation: None,
                                                    ops: &ops,
                                                }],
                                                &[],
                                                self.surface,
                                                &mut self.host,
                                            )
                                            .map(|_| ())
                                    });
                                }
                            }
                            RowMutKind::Empty => {
                                if !items.is_empty() {
                                    let ops = [ListOp::Splice {
                                        at: 0,
                                        count: items.len(),
                                        records: &[],
                                    }];
                                    step_result = self
                                        .page
                                        .step(
                                            &[Event::ListOps {
                                                slot: sid,
                                                field: None,
                                                generation: None,
                                                ops: &ops,
                                            }],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ());
                                }
                            }
                            RowMutKind::Refill => {
                                let count = 1 + rng.usize(8);
                                let mut fresh = Vec::with_capacity(count);
                                for _ in 0..count {
                                    self.next_row_id += 1;
                                    fresh.push(make_fresh_row(sample.as_ref(), self.next_row_id));
                                }
                                let list_val = Val::List(fresh);
                                step_result = with_inputs(&[list_val], |inp| {
                                    self.page
                                        .step(
                                            &[Event::Set(sid, inp[0])],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                            RowMutKind::ReverseSet => {
                                if items.len() >= 2 {
                                    let mut rev = items;
                                    rev.reverse();
                                    let list_val = Val::List(rev);
                                    step_result = with_inputs(&[list_val], |inp| {
                                        self.page
                                            .step(
                                                &[Event::Set(sid, inp[0])],
                                                &[],
                                                self.surface,
                                                &mut self.host,
                                            )
                                            .map(|_| ())
                                    });
                                }
                            }
                            RowMutKind::ReorderEvent => {}
                        }
                    }
                }
            }
            Action::TurnPage { pick, dir } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let scrolls: Vec<u32> = (0..snap.session.instances().len())
                        .filter(|&i| {
                            snap.layout.element(i).is_some_and(|e| {
                                matches!(
                                    snap.layout.layout.n(e).kind,
                                    Kind::Scroll | Kind::HScroll
                                )
                            })
                        })
                        .map(|i| i as u32)
                        .collect();
                    if scrolls.is_empty() {
                        None
                    } else {
                        Some(scrolls[*pick % scrolls.len()])
                    }
                });
                if let Some(inst) = target {
                    let direction = match dir % 4 {
                        0 => PageDirection::Left,
                        1 => PageDirection::Right,
                        2 => PageDirection::Up,
                        _ => PageDirection::Down,
                    };
                    let inputs = [TimedInput {
                        time: self.surface.now,
                        event: ControlInput::TurnPage {
                            instance: inst,
                            direction,
                        },
                    }];
                    step_result = self
                        .page
                        .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                        .map(|_| ());
                }
            }
            Action::ScrollMotion { pick, kind } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let scrolls: Vec<u32> = (0..snap.session.instances().len())
                        .filter(|&i| {
                            snap.layout.element(i).is_some_and(|e| {
                                matches!(
                                    snap.layout.layout.n(e).kind,
                                    Kind::Scroll | Kind::HScroll
                                )
                            })
                        })
                        .map(|i| i as u32)
                        .collect();
                    if scrolls.is_empty() {
                        None
                    } else {
                        Some(scrolls[*pick % scrolls.len()])
                    }
                });
                if let Some(inst) = target {
                    let motion = match kind % 5 {
                        0 => StretchMotion::Pull(60.0),
                        1 => StretchMotion::Release,
                        2 => StretchMotion::Glide(-120.0),
                        3 => StretchMotion::Frame,
                        _ => StretchMotion::Cancel,
                    };
                    let inputs = [TimedInput {
                        time: self.surface.now,
                        event: ControlInput::ScrollMotion {
                            instance: inst,
                            motion,
                            bounces: true,
                        },
                    }];
                    step_result = self
                        .page
                        .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                        .map(|_| ());
                }
            }
            Action::AccessAct { pick, kind } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let row = *pick % snap.access.len().max(1);
                    let instance = snap.access.get(row)?.instance;
                    let offered = offered_actions(snap.session, snap.layout, instance).ok()?;
                    let chosen = offered.get(usize::from(kind / 4) % offered.len().max(1)).map(|offered| offered.action);
                    Some((snap.revision, row as u32, chosen))
                });
                if let Some((rev, row, offered)) = target {
                    let act = match (kind % 4, offered) {
                        (0, _) => AccessAction::Press,
                        (1, _) => AccessAction::Increment,
                        (2, _) => AccessAction::Decrement,
                        (_, offered) => offered.unwrap_or(AccessAction::Named(0)),
                    };
                    let tap = Tap {
                        local: Point { x: 4.0, y: 4.0 },
                        window: Point { x: 4.0, y: 4.0 },
                        modifiers: 0,
                    };
                    step_result = self
                        .page
                        .accessibility_action(rev, row, act, tap, &mut self.host)
                        .map(|_| ());
                }
            }
            Action::Tick { dt } => {
                self.surface.now += *dt;
                self.lib.set_clock(self.surface.now);
                self.sched.now = self.surface.now;
                step_result = self
                    .page
                    .step(
                        &[Event::Clock(self.surface.now)],
                        &[],
                        self.surface,
                        &mut self.host,
                    )
                    .map(|_| ());
            }
            Action::SuspendActivate => {
                let _ = self.page.suspend_sources();
                step_result = self
                    .page
                    .activate_sources(self.surface, &mut self.host)
                    .map(|_| ());
            }
            Action::RefreshEnv => {
                if let Ok(env) = build_environment(
                    self.shared,
                    self.lib.clone(),
                    &self.scenario().translations,
                ) {
                    step_result = self
                        .page
                        .refresh_environment(env, self.surface, &mut self.host)
                        .map(|_| ());
                }
            }
            Action::CloseReopen { scenario_pick } => {
                let next = open_live(self.page_data, self.shared, *scenario_pick)?;
                *self = next;
                return Ok(());
            }
            Action::TargetInteract { pick, op, alt } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let instances = snap.session.instances();
                    let props_all = snap.session.properties();
                    let mut interactive = Vec::new();
                    let mut fallback = Vec::new();
                    for layer in &snap.display.layers {
                        let idx = layer.instance as usize;
                        if idx >= instances.len() {
                            continue;
                        }
                        if layer.frame.width <= 0.0 || layer.frame.height <= 0.0 {
                            continue;
                        }
                        let kind = Kind::from_code(instances[idx].kind);
                        let is_control = matches!(
                            kind,
                            Some(
                                Kind::Button
                                    | Kind::Toggle
                                    | Kind::Slider
                                    | Kind::StepSlider
                                    | Kind::Segments
                                    | Kind::TextField
                                    | Kind::SearchField
                                    | Kind::TokenField
                                    | Kind::CodeField
                                    | Kind::KeyEntry
                                    | Kind::ColorPicker
                                    | Kind::TimePicker
                                    | Kind::Scroll
                                    | Kind::HScroll
                                    | Kind::Chart
                                    | Kind::ChartPreview
                            )
                        );
                        let has_action = instances[idx]
                            .properties
                            .slice(props_all)
                            .is_some_and(|ps| ps.iter().any(|p| p.action.is_some()));
                        let item = (layer.instance, layer.frame, kind);
                        if is_control || has_action {
                            interactive.push(item);
                        } else {
                            fallback.push(item);
                        }
                    }
                    let pool = if !interactive.is_empty() {
                        &interactive
                    } else {
                        &fallback
                    };
                    if pool.is_empty() {
                        None
                    } else {
                        Some(pool[*pick % pool.len()])
                    }
                });
                if let Some((inst, frame, kind)) = target {
                    let t = self.surface.now;
                    let cx = frame.x + frame.width * 0.5;
                    let cy = frame.y + frame.height * 0.5;
                    let center = Point { x: cx, y: cy };
                    let left = Point {
                        x: frame.x + frame.width * 0.1,
                        y: cy,
                    };
                    let right = Point {
                        x: frame.x + frame.width * 0.9,
                        y: cy,
                    };
                    let mut inputs = Vec::new();
                    match op % 10 {
                        0 | 1 => {
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Press { point: center },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::Release {
                                    point: center,
                                    window_local: Some(center),
                                    cancelled: false,
                                },
                            });
                        }
                        2 => {
                            let p0 = if *alt { right } else { left };
                            let p1 = if *alt { left } else { right };
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Press { point: p0 },
                            });
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::DragBegin { point: p0 },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.008,
                                event: ControlInput::MovePress {
                                    point: center,
                                    threshold: 4.0,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.008,
                                event: ControlInput::DragMove {
                                    point: p1,
                                    threshold: 4.0,
                                    modifiers: 0,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::DragEnd {
                                    point: p1,
                                    threshold: 4.0,
                                    modifiers: 0,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::Release {
                                    point: p1,
                                    window_local: Some(p1),
                                    cancelled: false,
                                },
                            });
                        }
                        3 => {
                            let far = Point {
                                x: cx + if *alt { -120.0 } else { 120.0 },
                                y: cy + if *alt { -80.0 } else { 80.0 },
                            };
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Press { point: center },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.008,
                                event: ControlInput::MovePress {
                                    point: far,
                                    threshold: 4.0,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::Release {
                                    point: far,
                                    window_local: None,
                                    cancelled: *alt,
                                },
                            });
                        }
                        4 => {
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Hover {
                                    point: center,
                                    leave_local: None,
                                    content_changed: false,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::Hover {
                                    point: if *alt {
                                        Point { x: -40.0, y: -40.0 }
                                    } else {
                                        right
                                    },
                                    leave_local: alt.then_some(Point { x: -40.0, y: -40.0 }),
                                    content_changed: *alt,
                                },
                            });
                        }
                        5 => {
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::ContextMenu {
                                    point: center,
                                    segments: None,
                                },
                            });
                        }
                        6 => {
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::ClickPress {
                                    point: center,
                                    clicks: 2,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::DoubleTap {
                                    point: center,
                                    clicks: 2,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::CheckHold {
                                    point: center,
                                    window_hit: true,
                                    shown: true,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::Release {
                                    point: center,
                                    window_local: Some(center),
                                    cancelled: false,
                                },
                            });
                        }
                        7 => {
                            let idx = if *alt { 1 } else { 0 };
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Pick {
                                    instance: inst,
                                    index: idx,
                                },
                            });
                        }
                        8 => {
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Focus(if *alt { Some(inst) } else { None }),
                            });
                        }
                        _ => {
                            let dy = if *alt { -160.0 } else { 160.0 };
                            let dx = if matches!(kind, Some(Kind::HScroll)) { dy } else { 0.0 };
                            inputs.push(TimedInput {
                                time: t,
                                event: ControlInput::Wheel {
                                    point: center,
                                    dx,
                                    dy,
                                    phase: Phase::Began,
                                    momentum: Phase::None,
                                    precise: *alt,
                                    modifiers: 0,
                                    inverted: false,
                                },
                            });
                            inputs.push(TimedInput {
                                time: t + 0.016,
                                event: ControlInput::Wheel {
                                    point: center,
                                    dx,
                                    dy,
                                    phase: Phase::Ended,
                                    momentum: Phase::None,
                                    precise: *alt,
                                    modifiers: 0,
                                    inverted: false,
                                },
                            });
                        }
                    }
                    self.surface.now = t + 0.016;
                    self.lib.set_clock(self.surface.now);
                    self.sched.now = self.surface.now;
                    step_result = self
                        .page
                        .step_inputs(&[], &inputs, self.surface, &mut self.host, make_tap(w, h))
                        .map(|_| ());
                }
            }
            Action::NestedRowMut { slot_pick, kind, salt } => {
                let mut rng = Rng::new(*salt);
                let candidate = self.page.snapshot().ok().and_then(|snap| {
                    let doc = snap.session.document();
                    let state = snap.session.state();
                    let values = snap.session.values();
                    let mut fields_found: Vec<(SlotId, String, Vec<Val>)> = Vec::new();
                    for (i, &cur) in state.iter().enumerate() {
                        if let Value::Record(rid) = cur
                            && let Ok((keys, vals)) = values.record(rid)
                        {
                            for (&k, &v) in keys.iter().zip(vals) {
                                if matches!(v, Value::List(_))
                                    && let Ok(fname) = values.string(k)
                                    && let Some(Val::List(items)) = val_from_runtime(values, v, 0)
                                {
                                    fields_found.push((SlotId(i as u32), fname.to_owned(), items));
                                }
                            }
                        }
                    }
                    let _ = doc;
                    if fields_found.is_empty() {
                        None
                    } else {
                        Some(fields_found[*slot_pick % fields_found.len()].clone())
                    }
                });
                if let Some((sid, field_name, items)) = candidate {
                    let sample = items.first().cloned();
                    match kind {
                        RowMutKind::Insert => {
                            if items.len() < 40 {
                                self.next_row_id += 1;
                                let row = make_fresh_row(sample.as_ref(), self.next_row_id);
                                let at = rng.usize(items.len() + 1) as i64;
                                step_result = with_inputs(&[row], |inp| {
                                    let ops = [ListOp::Insert { at, record: inp[0] }];
                                    self.page
                                        .step(
                                            &[Event::ListOps {
                                                slot: sid,
                                                field: Some(&field_name),
                                                generation: None,
                                                ops: &ops,
                                            }],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                        }
                        RowMutKind::Remove => {
                            if !items.is_empty() {
                                let idx = rng.usize(items.len());
                                let key = row_key_of(&items[idx]);
                                step_result = with_inputs(&[key], |inp| {
                                    let ops = [ListOp::Remove {
                                        key: inp[0],
                                        at: Some(idx),
                                    }];
                                    self.page
                                        .step(
                                            &[Event::ListOps {
                                                slot: sid,
                                                field: Some(&field_name),
                                                generation: None,
                                                ops: &ops,
                                            }],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                        }
                        RowMutKind::Move => {
                            if items.len() >= 2 {
                                let from = rng.usize(items.len());
                                let to = rng.usize(items.len()) as i64;
                                let key = row_key_of(&items[from]);
                                step_result = with_inputs(&[key], |inp| {
                                    let ops = [ListOp::Move {
                                        key: inp[0],
                                        to,
                                        from: Some(from),
                                    }];
                                    self.page
                                        .step(
                                            &[Event::ListOps {
                                                slot: sid,
                                                field: Some(&field_name),
                                                generation: None,
                                                ops: &ops,
                                            }],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                        }
                        RowMutKind::Patch => {
                            if !items.is_empty() {
                                let idx = rng.usize(items.len());
                                let key = row_key_of(&items[idx]);
                                let mut updated = items[idx].clone();
                                if let Val::Record(ref mut fields) = updated {
                                    for (k, v) in fields.iter_mut() {
                                        if k != "id" && k != "key" {
                                            match v {
                                                Val::Bool(b) => *b = !*b,
                                                Val::Int(n) => *n = n.saturating_add(1),
                                                Val::Text(s) => {
                                                    if s.len() < 40 {
                                                        s.push('!');
                                                    } else {
                                                        s.truncate(8);
                                                    }
                                                }
                                                _ => {}
                                            }
                                            break;
                                        }
                                    }
                                }
                                step_result = with_inputs(&[key, updated], |inp| {
                                    let ops = [ListOp::Update {
                                        key: inp[0],
                                        record: inp[1],
                                        at: Some(idx),
                                    }];
                                    self.page
                                        .step(
                                            &[Event::ListOps {
                                                slot: sid,
                                                field: Some(&field_name),
                                                generation: None,
                                                ops: &ops,
                                            }],
                                            &[],
                                            self.surface,
                                            &mut self.host,
                                        )
                                        .map(|_| ())
                                });
                            }
                        }
                        _ => {
                            if !items.is_empty() {
                                let ops = [ListOp::Splice {
                                    at: 0,
                                    count: items.len(),
                                    records: &[],
                                }];
                                step_result = self
                                    .page
                                    .step(
                                        &[Event::ListOps {
                                            slot: sid,
                                            field: Some(&field_name),
                                            generation: None,
                                            ops: &ops,
                                        }],
                                        &[],
                                        self.surface,
                                        &mut self.host,
                                    )
                                    .map(|_| ());
                            }
                        }
                    }
                }
            }
            Action::RowBurst { slot_pick, salt } => {
                let mut rng = Rng::new(*salt);
                let burst = [
                    Action::RowMut {
                        slot_pick: *slot_pick,
                        kind: RowMutKind::Insert,
                        salt: rng.next(),
                    },
                    Action::Tick { dt: 1.0 / 120.0 },
                    Action::Scroll {
                        pick: *slot_pick,
                        delta: if rng.bool() { 180.0 } else { -180.0 },
                    },
                    Action::RowMut {
                        slot_pick: *slot_pick,
                        kind: RowMutKind::Move,
                        salt: rng.next(),
                    },
                    Action::Tick { dt: 1.0 / 120.0 },
                    Action::RowMut {
                        slot_pick: *slot_pick,
                        kind: RowMutKind::Remove,
                        salt: rng.next(),
                    },
                    Action::Tick { dt: 1.0 / 120.0 },
                ];
                for sub in &burst {
                    self.execute(sub, step_index)?;
                }
                return Ok(());
            }
            Action::CallHandler { pick, arg_kind } => {
                let target = self.page.snapshot().ok().and_then(|snap| {
                    let doc = snap.session.document();
                    if doc.handlers.is_empty() {
                        return None;
                    }
                    let h = &doc.handlers[*pick % doc.handlers.len()];
                    let name = doc.constants.string(h.name)?.to_owned();
                    Some((name, h.parameters as usize))
                });
                if let Some((name, arity)) = target {
                    let dummy = match arg_kind % 5 {
                        0 => Val::Null,
                        1 => Val::Bool(true),
                        2 => Val::Int(0),
                        3 => Val::Int(1),
                        _ => Val::Text("x".into()),
                    };
                    let args = vec![dummy; arity.min(8)];
                    step_result = with_inputs(&args, |inp| {
                        self.page
                            .step(
                                &[Event::Handler(&name, inp)],
                                &[],
                                self.surface,
                                &mut self.host,
                            )
                            .map(|_| ())
                    });
                }
            }
            Action::SurfaceMut { kind } => {
                match kind % 7 {
                    0 => {
                        step_result = self.page.set_host_insets(Some([48.0, 32.0]));
                    }
                    1 => {
                        step_result = self.page.set_host_insets(None);
                    }
                    2 => {
                        self.page.set_wallpaper(HostWallpaper::Plain, 0);
                        step_result = self
                            .page
                            .step(&[], &[], self.surface, &mut self.host)
                            .map(|_| ());
                    }
                    3 => {
                        self.page
                            .set_wallpaper(HostWallpaper::Color([0.1, 0.2, 0.3, 1.0]), 1);
                        step_result = self
                            .page
                            .step(&[], &[], self.surface, &mut self.host)
                            .map(|_| ());
                    }
                    4 => {
                        self.page.set_wallpaper(
                            HostWallpaper::Gradient {
                                colors: vec![[0.2, 0.4, 0.8, 1.0], [0.8, 0.3, 0.5, 1.0]],
                                rotation: 45.0,
                            },
                            2,
                        );
                        step_result = self
                            .page
                            .step(&[], &[], self.surface, &mut self.host)
                            .map(|_| ());
                    }
                    5 => {
                        self.page.set_wallpaper(
                            HostWallpaper::Pattern {
                                size: [64.0, 64.0],
                                colors: vec![[0.1, 0.5, 0.4, 1.0], [0.3, 0.6, 0.5, 1.0]],
                                intensity: 0.4,
                                rotation: 0.0,
                            },
                            3,
                        );
                        step_result = self
                            .page
                            .step(&[], &[], self.surface, &mut self.host)
                            .map(|_| ());
                    }
                    _ => {
                        self.page.set_native_loops();
                        step_result = self
                            .page
                            .step(&[], &[], self.surface, &mut self.host)
                            .map(|_| ());
                    }
                }
            }
        }

        if let Err(err) = step_result {
            if let Some(p) = take_panic() {
                let (loc, rest) = p.split_once(' ').unwrap_or(("", &p));
                return Err(Fault {
                    kind: "panic",
                    step_index,
                    message: format!("{}: {rest} ({err:?})", action.short()),
                    location: loc.to_owned(),
                });
            }
            if matches!(err, loom_runtime::values::Error::PageFault) || self.page.snapshot().is_err() {
                return Err(Fault {
                    kind: "error",
                    step_index,
                    message: format!("{} ended page: {err:?}", action.short()),
                    location: String::new(),
                });
            }
            let ignore = matches!(
                action,
                Action::RowMut { .. }
                    | Action::NestedRowMut { .. }
                    | Action::Recorded(_)
                    | Action::AccessAct { .. }
                    | Action::CallHandler { .. }
            ) && matches!(
                err,
                loom_runtime::values::Error::InvalidReference
                    | loom_runtime::values::Error::AccessDenied
            );
            if !ignore {
                return Err(Fault {
                    kind: "error",
                    step_index,
                    message: format!("{}: {err:?}", action.short()),
                    location: String::new(),
                });
            }
        }
        let snap = self.page.snapshot().map_err(|e| Fault {
            kind: "error",
            step_index,
            message: format!("snapshot after {}: {e:?}", action.short()),
            location: String::new(),
        })?;
        self.sched.collect(snap.session, self.scenario());
        check_snapshot(&snap).map_err(|e| Fault {
            kind: "nan_or_invariant",
            step_index,
            message: format!("{}: {e}", action.short()),
            location: String::new(),
        })?;
        self.drain_due(step_index)?;
        Ok(())
    }

    fn check_quiet_settle(&mut self, step_index: usize) -> Result<(), Fault> {
        for dt in [
            0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 5.0, 5.0,
        ] {
            self.surface.now += dt;
            self.lib.set_clock(self.surface.now);
            self.sched.now = self.surface.now;
            let snap = self
                .page
                .step(
                    &[Event::Clock(self.surface.now)],
                    &[],
                    self.surface,
                    &mut self.host,
                )
                .map_err(|e| {
                    let p = take_panic();
                    let (kind, loc, msg) = if let Some(p) = p {
                        let (l, r) = p.split_once(' ').unwrap_or(("", &p));
                        ("panic", l.to_owned(), format!("settle: {r} ({e:?})"))
                    } else {
                        ("error", String::new(), format!("settle: {e:?}"))
                    };
                    Fault {
                        kind,
                        step_index,
                        message: msg,
                        location: loc,
                    }
                })?;
            check_snapshot(&snap).map_err(|e| Fault {
                kind: "nan_or_invariant",
                step_index,
                message: format!("settle: {e}"),
                location: String::new(),
            })?;
        }
        let base = self.page.snapshot().map_err(|e| Fault {
            kind: "error",
            step_index,
            message: format!("settle snapshot: {e:?}"),
            location: String::new(),
        })?;
        if !base.moves_on {
            return Ok(());
        }
        if base.session.next_deadline().is_some() {
            return Ok(());
        }
        let fp0 = visual_fingerprint(&base);
        let reason0 = moves_on_reason(&base);
        let mut probes = vec![
            0.05, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1,
            0.1, 0.1, 0.1, 0.1, 0.33, 5.0,
        ];
        if let Some(w) = base.display.drawing().and_then(|s| s.next_wake())
            && w.is_finite()
            && w > 0.05
            && w <= 3600.0
        {
            probes.insert(0, w + 0.02);
        }
        let mut all_same = true;
        let mut still_moving = true;
        for dt in probes {
            self.surface.now += dt;
            self.lib.set_clock(self.surface.now);
            self.sched.now = self.surface.now;
            let snap = self
                .page
                .step(
                    &[Event::Clock(self.surface.now)],
                    &[],
                    self.surface,
                    &mut self.host,
                )
                .map_err(|e| Fault {
                    kind: "error",
                    step_index,
                    message: format!("quiet probe: {e:?}"),
                    location: String::new(),
                })?;
            if !snap.moves_on {
                still_moving = false;
                break;
            }
            if visual_fingerprint(&snap) != fp0 {
                all_same = false;
                break;
            }
        }
        if still_moving && all_same {
            return Err(Fault {
                kind: "moves_forever",
                step_index,
                message: format!("moves_on stayed true with identical frames: {reason0}"),
                location: String::new(),
            });
        }
        Ok(())
    }
}

pub fn run_sequence(
    page_data: &LoadedPage,
    shared: &SharedResources,
    scenario_idx: usize,
    actions: &[Action],
    opts: &RunOptions,
) -> Result<(), Fault> {
    let mut live = open_live(page_data, shared, scenario_idx)?;
    for (i, action) in actions.iter().enumerate() {
        let start = Instant::now();
        live.execute(action, i + 1)?;
        let elapsed = start.elapsed();
        if let Some(limit_ms) = opts.check_timing_ms
            && !matches!(action, Action::CloseReopen { .. })
            && elapsed > Duration::from_millis(limit_ms)
        {
            return Err(Fault {
                kind: "slow",
                step_index: i + 1,
                message: format!(
                    "{} took {:.1} ms (> {limit_ms} ms)",
                    action.short(),
                    elapsed.as_secs_f64() * 1000.0
                ),
                location: String::new(),
            });
        }
    }
    if opts.check_quiet {
        live.check_quiet_settle(actions.len() + 1)?;
    }
    Ok(())
}

pub fn minimize_sequence(
    page_data: &LoadedPage,
    shared: &SharedResources,
    scenario_idx: usize,
    actions: &[Action],
    opts: &RunOptions,
    want_kind: &str,
) -> (Vec<Action>, Option<Fault>) {
    let reproduces = |seq: &[Action]| -> Option<Fault> {
        match run_sequence(page_data, shared, scenario_idx, seq, opts) {
            Err(f) if f.kind == want_kind => Some(f),
            _ => None,
        }
    };
    let mut current: Vec<Action> = actions.to_vec();
    let mut last_fault = reproduces(&current);
    if last_fault.is_none() {
        return (current, None);
    }
    if let Some(ref f) = last_fault
        && f.step_index > 0
        && f.step_index < current.len()
        && want_kind != "moves_forever"
    {
        let prefix = current[..f.step_index].to_vec();
        if let Some(pf) = reproduces(&prefix) {
            current = prefix;
            last_fault = Some(pf);
        }
    }
    let mut chunk = (current.len() / 2).max(1);
    while chunk >= 1 && !current.is_empty() {
        let mut i = 0;
        let mut improved = false;
        while i < current.len() {
            let end = (i + chunk).min(current.len());
            let mut trial = Vec::with_capacity(current.len() - (end - i));
            trial.extend_from_slice(&current[..i]);
            trial.extend_from_slice(&current[end..]);
            if let Some(f) = reproduces(&trial) {
                current = trial;
                last_fault = Some(f);
                improved = true;
            } else {
                i += chunk;
            }
        }
        if !improved {
            if chunk == 1 {
                break;
            }
            chunk /= 2;
        }
    }
    (current, last_fault)
}

fn rss_kb() -> Option<u64> {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    std::str::from_utf8(&out.stdout).ok()?.trim().parse().ok()
}

pub fn check_memory_growth(
    page_data: &LoadedPage,
    shared: &SharedResources,
    seed: u64,
) -> Result<(), Fault> {
    let (scenario_idx, mut cycle) = generate_actions(page_data, seed, 200);
    cycle.retain(|a| {
        !matches!(
            a,
            Action::CloseReopen { .. }
                | Action::RowMut { kind: RowMutKind::Insert, .. }
                | Action::NestedRowMut { kind: RowMutKind::Insert, .. }
        )
    });
    let mut live = open_live(page_data, shared, scenario_idx)?;
    let mut rss_samples = Vec::new();
    let mut inst_samples = Vec::new();
    let mut exit_samples = Vec::new();
    for round in 0..5 {
        for (i, act) in cycle.iter().enumerate() {
            live.execute(act, round * cycle.len() + i + 1)?;
        }
        if let Ok(snap) = live.page.snapshot() {
            inst_samples.push(snap.session.instances().len());
            exit_samples.push(
                snap.display
                    .drawing()
                    .map_or(0, |s| s.exits.sources.len() + s.exits.samples.len()),
            );
        }
        if let Some(kb) = rss_kb() {
            rss_samples.push(kb);
        }
    }
    if rss_samples.len() == 5 {
        let d1 = rss_samples[2].saturating_sub(rss_samples[1]);
        let d2 = rss_samples[3].saturating_sub(rss_samples[2]);
        let d3 = rss_samples[4].saturating_sub(rss_samples[3]);
        let total = rss_samples[4].saturating_sub(rss_samples[1]);
        if d1 > 2048 && d2 > 2048 && d3 > 2048 && total > 16_384 {
            return Err(Fault {
                kind: "memory",
                step_index: 1000,
                message: format!(
                    "RSS grew monotonically across 5x200 repeated steps: {:?} KB",
                    rss_samples
                ),
                location: String::new(),
            });
        }
    }
    if inst_samples.len() == 5
        && inst_samples[2] > inst_samples[1]
        && inst_samples[3] > inst_samples[2]
        && inst_samples[4] > inst_samples[3]
        && inst_samples[4] - inst_samples[1] > 500
    {
        return Err(Fault {
            kind: "memory",
            step_index: 1000,
            message: format!("instances grew monotonically: {:?}", inst_samples),
            location: String::new(),
        });
    }
    if exit_samples.len() == 5
        && exit_samples[2] > exit_samples[1]
        && exit_samples[3] > exit_samples[2]
        && exit_samples[4] > exit_samples[3]
        && exit_samples[4] - exit_samples[1] > 100
    {
        return Err(Fault {
            kind: "memory",
            step_index: 1000,
            message: format!("exit groups grew monotonically: {:?}", exit_samples),
            location: String::new(),
        });
    }
    Ok(())
}
