#![forbid(unsafe_code)]

use loom_runtime::{
    binary::DecodeProfile,
    document::{Instruction, decode},
    environment::Environment,
    host::{Binding, Effect, Kind, PureHost},
    identity::InstanceId,
    model::{SlotId, Trust, Value},
    session::{Event, Input, ListOp, Session},
    values::{Error, Values},
};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

const PAGE: &str = include_str!("fixtures/narrow-updates.txt");
const LISTS: &str = include_str!("fixtures/kept-elements.txt");
const PROPERTIES: &str = include_str!("fixtures/kept-properties.txt");

const HANDLERS: [&str; 13] = [
    "marks", "pair", "opens", "keys", "counts", "sees", "closes", "tells", "glides", "later",
    "renames", "chooses", "same",
];

const LIST_HANDLERS: [&str; 21] = [
    "chooses", "turns", "paints", "widens", "keys", "orders", "renames", "levels", "moves",
    "drops", "adds", "edits", "titles", "grows", "swaps", "ticks", "copies", "after", "limits",
    "signs", "joins",
];

fn data(page: &str) -> Vec<u8> {
    let hex = page.trim();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn describe(values: Values<'_>, value: Value) -> String {
    match value {
        Value::String(id) => format!("{:?}", values.string(id).unwrap()),
        Value::List(id) => {
            let items = values.list(id).unwrap();
            let items: Vec<_> = items.iter().map(|&v| describe(values, v)).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Record(id) => {
            let (keys, fields) = values.record(id).unwrap();
            let fields: Vec<_> = keys
                .iter()
                .zip(fields)
                .map(|(&k, &v)| format!("{}: {}", values.string(k).unwrap(), describe(values, v)))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        other => format!("{other:?}"),
    }
}

fn state(page: &Session<'_>) -> Vec<String> {
    let describe = |v: &Value| describe(page.values(), *v);
    let mut all: Vec<_> = page.state().iter().map(describe).collect();
    all.push(format!(
        "{} {:?}",
        page.animation_ms(),
        page.next_deadline()
    ));
    all.extend(page.effects().iter().map(|effect| match effect {
        Effect::Emit { name, args, .. } => {
            let args: Vec<_> = args.iter().map(describe).collect();
            format!("{name:?} {args:?}")
        }
        other => panic!("{other:?}"),
    }));
    all
}

fn tree(page: &Session<'_>) -> Vec<String> {
    let elements = page.instances().iter().map(|i| {
        let properties = i.properties.slice(page.properties()).unwrap().iter();
        let properties: Vec<_> = properties
            .map(|p| {
                let value = describe(page.values(), p.value);
                format!("{}: {value} {:?} {:?}", p.key, p.action, p.binding)
            })
            .collect();
        let key = i.row_key.map(|key| describe(page.values(), key));
        let (id, kind, parent) = (i.identity, i.kind, i.parent);
        format!(
            "{id:?} {kind} {parent:?} {:?} {key:?} {:?} {properties:?}",
            i.row_index,
            page.lazy_rows(id).map(|(count, rows)| (count, rows.len()))
        )
    });
    elements.collect()
}

const TAP: u16 = 35;
const HOVER: u16 = 160;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % sides
    }
}

fn holders(page: &Session<'_>, property: u16) -> Vec<u32> {
    let holds = |i: &loom_runtime::session::Instance| {
        let mut properties = i.properties.slice(page.properties()).unwrap().iter();
        properties.any(|p| p.key == property && p.action.is_some())
    };
    let instances = page.instances().iter().enumerate();
    instances
        .filter(|(_, i)| holds(i))
        .map(|(at, _)| at as u32)
        .collect()
}

fn rows(page: &Session<'_>) -> (InstanceId, u32) {
    let mut lists = page.instances().iter();
    lists
        .find_map(|i| Some((i.identity, page.lazy_rows(i.identity)?.0)))
        .unwrap()
}

#[test]
fn random_actions_leave_what_a_full_rebuild_leaves() {
    let data = data(PAGE);
    let open = || {
        let document = decode(&data, DecodeProfile::Bundled).unwrap();
        let mut page = Session::open(document, Trust::App).unwrap();
        let (list, count) = rows(&page);
        page.step(&[Event::Rows(list, 0..count)]).unwrap();
        page
    };
    let mut narrow = 0;
    for seed in 0..40 {
        let mut dice = Dice(seed);
        let (mut page, mut full) = (open(), open());
        let mut clock = 0.0;
        for step in 0..100 {
            let arguments = [Input::Int(dice.roll(9) as i64)];
            let hovering = [Input::Bool(dice.roll(3) > 0)];
            let mut events = Vec::new();
            for _ in 0..1 + dice.roll(8) / 7 {
                let tapped = holders(&page, TAP);
                let instance = tapped.get(dice.roll(5) as usize).copied();
                events.push(match (dice.roll(13), instance) {
                    (0, Some(instance)) => Event::Activate {
                        instance,
                        property: TAP,
                    },
                    (1..=3, Some(instance)) => Event::ActivateWith {
                        instance,
                        property: HOVER,
                        arguments: &hovering,
                    },
                    (4, _) => Event::Set(SlotId(1), arguments[0]),
                    (5 | 6, _) => {
                        clock += 0.1;
                        Event::Clock(clock)
                    }
                    (0..=3 | 7, _) => {
                        let (list, count) = rows(&page);
                        Event::Rows(list, 0..count)
                    }
                    _ => Event::Handler(HANDLERS[dice.roll(13) as usize], &arguments),
                });
            }
            let before = tree(&page);
            let (place, revision) = (page.instances().as_ptr(), page.revision());
            page.step(&events).unwrap();
            let named = format!("seed {seed}, step {step}");
            events.push(Event::Refresh);
            full.step(&events).unwrap();
            assert_eq!(state(&page), state(&full), "{named}");
            let after = tree(&page);
            assert_eq!(after, tree(&full), "{named}");
            narrow += u32::from(page.instances().as_ptr() == place && page.revision() > revision);
            if let Some(changed) = page.changed() {
                assert_eq!(before.len(), after.len(), "{named}");
                for (at, _) in before
                    .iter()
                    .zip(&after)
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                {
                    let known = changed.contains(&(at as u32)) || page.instances()[at].kind == 15;
                    assert!(known, "{named}, element {at}");
                }
            }
        }
    }
    assert!(narrow > 1000, "{narrow}");
}

struct Pictures(AtomicBool);

impl PureHost for Pictures {
    fn image_size(&self, name: &str) -> Option<[f64; 2]> {
        let ready = name != "two" || self.0.load(Ordering::Relaxed);
        ready.then_some([8.0, 6.0])
    }

    fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>, Error> {
        Ok(None)
    }
}

fn person<'a>(id: u64, name: &'a str, dice: &mut Dice) -> [(&'a str, Input<'a>); 5] {
    const ABOUT: Input<'_> = Input::Record(&[("city", Input::Text("Oslo"))]);
    const TAGS: [Input<'_>; 3] = [Input::Text("a"), Input::Text("b"), Input::Text("c")];
    let sign = if dice.roll(3) == 0 { -0.75 } else { 0.75 };
    [
        ("about", if dice.roll(3) == 0 { Input::Null } else { ABOUT }),
        ("id", Input::Int(id as i64)),
        ("level", Input::Double(dice.roll(5) as f64 * sign)),
        ("name", Input::Text(name)),
        ("tags", Input::List(&TAGS[..dice.roll(4) as usize])),
    ]
}

#[test]
fn random_list_changes_leave_what_a_full_rebuild_leaves() {
    const PEOPLE: SlotId = SlotId(0);
    let data = data(LISTS);
    let open = || {
        let document = decode(&data, DecodeProfile::Bundled).unwrap();
        Session::open(document, Trust::App).unwrap()
    };
    let mut kept = 0;
    for seed in 0..60 {
        let mut dice = Dice(seed);
        let (mut page, mut full) = (open(), open());
        let mut clock = 0.0;
        for step in 0..100 {
            let named = format!("seed {seed}, step {step}");
            let number = [Input::Int(dice.roll(9) as i64)];
            let people = page.values().list(match page.state()[0] {
                Value::List(id) => id,
                other => panic!("{other:?}"),
            });
            let count = people.unwrap().len() as u64;
            let new = [0, 1].map(|at| person(dice.roll(12), ["Al", "Bea"][at], &mut dice));
            let new = [Input::Record(&new[0]), Input::Record(&new[1])];
            let at = dice.roll(count + 1) as usize;
            let removed = dice.roll(3).min(count - at as u64) as usize;
            let ops = [ListOp::Splice {
                at,
                count: removed,
                records: &new[..dice.roll(3) as usize],
            }];
            let mut events = Vec::new();
            for _ in 0..1 + dice.roll(8) / 7 {
                let tapped = holders(&page, TAP);
                events.push(match dice.roll(30) / 2 {
                    0 => Event::Activate {
                        instance: tapped[dice.roll(tapped.len() as u64) as usize],
                        property: TAP,
                    },
                    1 => {
                        clock += 0.1;
                        Event::Clock(clock)
                    }
                    2 => {
                        let (list, count) = rows(&page);
                        let start = dice.roll(3).min(count.into()) as u32;
                        Event::Rows(list, start..count)
                    }
                    14 if dice.roll(3) == 0 => Event::Refresh,
                    3 if events.is_empty() => Event::Set(PEOPLE, Input::List(&new)),
                    4..=6 if events.is_empty() => Event::ListOps {
                        slot: PEOPLE,
                        field: None,
                        generation: None,
                        ops: &ops,
                    },
                    7 if events.is_empty() && count > 1 => {
                        let (list, _) = rows(&page);
                        let mut lists = page.instances().iter();
                        let from = dice.roll(count);
                        Event::Move {
                            instance: lists.position(|i| i.identity == list).unwrap() as u32,
                            from: from as u32,
                            to: ((from + 1 + dice.roll(count - 1)) % count) as u32,
                        }
                    }
                    _ => Event::Handler(LIST_HANDLERS[dice.roll(LIST_HANDLERS.len() as u64) as usize], &number),
                });
            }
            let texts = |page: &Session<'_>| -> Vec<Value> {
                let numbered = |v: &Value| match v {
                    Value::String(id) => page.values().string(*id).unwrap().contains(": "),
                    _ => false,
                };
                let values = page.properties().iter().map(|p| p.value);
                values.filter(numbered).collect()
            };
            let (before, place) = (texts(&page), page.instances().as_ptr());
            page.step(&events).unwrap();
            if !matches!(events[..], [Event::Rows(..)]) {
                events.push(Event::Refresh);
            }
            full.step(&events).unwrap();
            assert_eq!(state(&page), state(&full), "{named}");
            let (new, right) = (tree(&page), tree(&full));
            assert_eq!(new.len(), right.len(), "{named}");
            for (new, right) in new.iter().zip(&right) {
                assert_eq!(new, right, "{named}");
            }
            if page.instances().as_ptr() != place {
                kept += texts(&page).iter().filter(|&v| before.contains(v)).count();
            }
        }
    }
    assert!(kept > 1000, "{kept}");
}

#[test]
fn a_kept_element_shows_a_picture_that_was_loaded_later() {
    let data = data(LISTS);
    let pictures = Pictures(AtomicBool::new(false));
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let environment = Environment::default().with_pure_host(&pictures);
    let mut page =
        Session::open_with_environment(document, Trust::App, &[], &[], environment).unwrap();
    let shown = |page: &Session<'_>| tree(page).iter().any(|e| e.contains("two [8, 6]"));
    assert!(!shown(&page));
    pictures.0.store(true, Ordering::Relaxed);
    page.step(&[Event::Handler("signs", &[Input::Int(1)])]).unwrap();
    assert!(shown(&page));
}

#[test]
fn a_change_after_the_values_were_moved_reaches_every_element() {
    let data = data(LISTS);
    let open = || Session::open(decode(&data, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
    let (mut page, mut whole) = (open(), open());
    page.step(&[Event::Handler("orders", &[Input::Int(2)])]).unwrap();
    whole.step(&[Event::Handler("orders", &[Input::Int(2)])]).unwrap();
    for n in 0..30 {
        let count = [Input::Int(n)];
        let fills = Event::Handler("fills", &count);
        page.step(std::slice::from_ref(&fills)).unwrap();
        whole.step(&[fills, Event::Refresh]).unwrap();
        assert_eq!(tree(&page), tree(&whole), "{n}");
    }
}

const PROPERTY_HANDLERS: [&str; 12] = [
    "first", "second", "chooses", "opens", "renames", "copies", "turns", "grows", "drops", "both",
    "marks", "ends",
];

fn strings(page: &Session<'_>) -> Vec<Value> {
    let values = page.properties().iter().map(|p| p.value);
    values.filter(|value| matches!(value, Value::String(_))).collect()
}

#[test]
fn properties_taken_over_by_a_rebuild_are_what_it_would_build() {
    let data = data(PROPERTIES);
    let open = || {
        let document = decode(&data, DecodeProfile::Bundled).unwrap();
        let mut page = Session::open(document, Trust::App).unwrap();
        let (list, count) = rows(&page);
        page.step(&[Event::Rows(list, 0..count)]).unwrap();
        page
    };
    let mut kept = 0;
    for seed in 0..60 {
        let mut dice = Dice(seed);
        let (mut page, mut full) = (open(), open());
        for step in 0..100 {
            let arguments = [Input::Int(dice.roll(9) as i64)];
            let mut events = Vec::new();
            for _ in 0..1 + dice.roll(3) / 2 {
                let tapped = holders(&page, TAP);
                events.push(match dice.roll(14) {
                    0 => Event::Activate {
                        instance: tapped[dice.roll(tapped.len() as u64) as usize],
                        property: TAP,
                    },
                    1 => {
                        let (list, count) = rows(&page);
                        Event::Rows(list, 0..count)
                    }
                    handler => Event::Handler(PROPERTY_HANDLERS[handler as usize - 2], &arguments),
                });
            }
            let (before, place) = (strings(&page), page.instances().as_ptr());
            page.step(&events).unwrap();
            events.push(Event::Refresh);
            full.step(&events).unwrap();
            let named = format!("seed {seed}, step {step}");
            assert_eq!(state(&page), state(&full), "{named}");
            for (new, right) in tree(&page).iter().zip(&tree(&full)) {
                assert_eq!(new, right, "{named}");
            }
            assert_eq!(page.instances().len(), full.instances().len(), "{named}");
            if page.instances().as_ptr() != place {
                kept += strings(&page).iter().filter(|value| before.contains(value)).count();
            }
        }
    }
    assert!(kept > 1000, "{kept}");
}

#[test]
fn an_element_built_again_takes_over_the_texts_that_stay() {
    let data = data(PROPERTIES);
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let mut page = Session::open(document, Trust::App).unwrap();
    let find = |page: &Session<'_>, text: &str| {
        let shown = |value: &Value| describe(page.values(), *value) == format!("{text:?}");
        strings(page).into_iter().find(shown).unwrap()
    };
    let texts = ["0 x1!", "0 x0 x"];
    let before = texts.map(|text| find(&page, text));
    let changes = ["second", "chooses", "opens"].map(|name| Event::Handler(name, &[Input::Int(3)]));
    page.step(&changes).unwrap();
    assert_eq!(texts.map(|text| find(&page, text)), before);
}

#[test]
fn a_property_asks_for_pictures_in_every_build_and_the_host_after_a_refresh() {
    struct Clock(AtomicI64);
    impl PureHost for Clock {
        fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>, Error> {
            Ok(Some(Input::Int(self.0.load(Ordering::Relaxed))))
        }
    }
    let data = data(PROPERTIES);
    let opens = Event::Handler("opens", &[Input::Int(1)]);

    let pictures = Pictures(AtomicBool::new(false));
    let document = decode(&data, DecodeProfile::Bundled).unwrap();
    let environment = Environment::default().with_pure_host(&pictures);
    let mut page =
        Session::open_with_environment(document, Trust::App, &[], &[], environment).unwrap();
    let sizes = |page: &Session<'_>| tree(page).iter().filter(|e| e.contains("[8, 6]")).count();
    assert_eq!(sizes(&page), 4);
    pictures.0.store(true, Ordering::Relaxed);
    page.step(std::slice::from_ref(&opens)).unwrap();
    assert_eq!(sizes(&page), 6);

    let mut document = decode(&data, DecodeProfile::Bundled).unwrap();
    document.functions = vec![document.handlers[0].name];
    let asks = document.program.instructions.iter_mut();
    for op in asks.filter(|op| matches!(op, Instruction::Call(107, 1))) {
        *op = Instruction::Host(0, 1);
    }
    let binding = Binding {
        name: "first",
        kind: Kind::Pure,
        access: Trust::App,
        min_arguments: 1,
        max_arguments: 1,
        replies: &[],
    };
    let clock = Clock(AtomicI64::new(7000));
    let environment = || Environment::default().with_pure_host(&clock);
    let mut page =
        Session::open_with_environment(document, Trust::App, &[], &[binding], environment()).unwrap();
    let times = |page: &Session<'_>, time: &str| tree(page).iter().filter(|e| e.contains(time)).count();
    assert_eq!(times(&page, "7000"), 6);
    clock.0.store(7100, Ordering::Relaxed);
    page.step(&[opens]).unwrap();
    assert_eq!((times(&page, "7000"), times(&page, "7100")), (6, 0));
    page.step(&[Event::Refresh]).unwrap();
    assert_eq!((times(&page, "7000"), times(&page, "7100")), (0, 6));
    clock.0.store(7200, Ordering::Relaxed);
    page.refresh_environment(environment()).unwrap();
    assert_eq!((times(&page, "7100"), times(&page, "7200")), (0, 6));
}
