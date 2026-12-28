use loom_compiler::{Options, Trust as Allowed, compile, libraries::Libraries};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    environment::Environment,
    host::PureHost,
    identity::InstanceId,
    model::{SlotId, Trust, Value},
    session::{Event, Input, ListOp, Session},
    values::{Result, Values},
};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[derive(Default)]
struct Letters {
    calls: AtomicUsize,
    height: AtomicUsize,
}

impl PureHost for Letters {
    fn text_size(&self, text: &str, _: f64, _: i64) -> Option<([f64; 2], i64)> {
        self.calls.fetch_add(1, Relaxed);
        Some(([text.len() as f64, self.height.load(Relaxed) as f64], 1))
    }

    fn reply(&self, _: &str, _: Values<'_>, _: &[Value]) -> Result<Option<Input<'_>>> {
        Ok(None)
    }
}

const ROWS: usize = 20;

const PAGE: &str = r#"import text
state items = []
state other = 1
func size(item, more) = text.measure(item.name + str(more), 13)
on change(id) { items = map(items, i => i.id == id ? ["id": id, "name": "changed"] : i) }
on cut(id) { items = filter(items, i => i.id != id) }
on count() { other = other + 1 }
VStack {
    Text(str(other))
    LIST {
        for item in items key item.id {
            BODY
        }
    }
}
"#;

const LISTS: [&str; 3] = ["VStack", "List(spacing: 0)", "LazyVStack(spacing: 0)"];

const BODIES: [&str; 4] = [
    "Rect().height(text.measure(item.name, 13)[1])",
    "Rect().height(size(item, 0)[1])",
    "let both = size(item, 0)\n Rect().height(both[1])",
    "if item.name != \"\" { Rect().height(text.measure(item.name, 13)[1]) }",
];

fn document(list: &str, body: &str) -> Vec<u8> {
    let page = PAGE.replace("LIST", list).replace("BODY", body);
    let options = Options {
        trust: Allowed::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let compiled = compile(&page, &options).map_err(|e| e.to_string()).unwrap();
    compiled.document.encoded().unwrap()
}

fn each_page(mut check: impl FnMut(&str, &mut Session<'_>, &Letters)) {
    let ids: Vec<_> = (0..ROWS).map(|i| i.to_string()).collect();
    let rows: Vec<_> = ids
        .iter()
        .map(|id| [("id", Input::Text(id)), ("name", Input::Text(id))])
        .collect();
    let rows: Vec<_> = rows.iter().map(|row| Input::Record(row)).collect();
    for (list, body) in LISTS
        .iter()
        .flat_map(|list| BODIES.map(|body| (list, body)))
    {
        let bytes = document(list, body);
        let letters = Letters::default();
        letters.height.store(16, Relaxed);
        let environment = Environment::default().with_pure_host(&letters);
        let document = decode(&bytes, DecodeProfile::Bundled).unwrap();
        let mut page =
            Session::open_with_environment(document, Trust::App, &[], &[], environment).unwrap();
        page.step(&[Event::Set(SlotId(0), Input::List(&rows))])
            .unwrap();
        if let Some(list) = lazy_list(&page) {
            page.step(&[Event::Rows(list, 0..ROWS as u32)]).unwrap();
        }
        check(&format!("{list}: {body}"), &mut page, &letters);
    }
}

fn lazy_list(page: &Session<'_>) -> Option<InstanceId> {
    let mut ids = page.instances().iter().map(|i| i.identity);
    ids.find(|&id| page.lazy_rows(id).is_some())
}

fn heights(page: &Session<'_>, height: f64) -> usize {
    let same = |value| page.values().double(value) == Some(height);
    page.properties()
        .iter()
        .filter(|p| p.key == 11 && same(p.value))
        .count()
}

#[test]
fn a_change_asks_the_app_only_for_the_rows_it_changes() {
    let changed = [("name", Input::Text("patched"))];
    let patch = [ListOp::Patch {
        key: Input::Text("7"),
        fields: &changed,
        at: None,
    }];
    let remove = [ListOp::Remove {
        key: Input::Text("8"),
        at: None,
    }];
    let edit = |ops| Event::ListOps {
        slot: SlotId(0),
        field: None,
        generation: None,
        ops,
    };
    each_page(|name, page, letters| {
        for (what, event, calls) in [
            ("another value", Event::Handler("count", &[]), 0),
            (
                "one row changes",
                Event::Handler("change", &[Input::Text("5")]),
                1,
            ),
            (
                "one row goes",
                Event::Handler("cut", &[Input::Text("6")]),
                0,
            ),
            ("the app changes one row", edit(&patch), 1),
            ("the app takes one row away", edit(&remove), 0),
        ] {
            letters.calls.store(0, Relaxed);
            page.step(&[event]).unwrap();
            assert_eq!(letters.calls.load(Relaxed), calls, "{name}, {what}");
        }
    });
}

#[test]
fn a_refresh_asks_the_app_again_for_every_row() {
    each_page(|name, page, letters| {
        assert_eq!(heights(page, 16.), ROWS, "{name}");
        letters.height.store(20, Relaxed);
        page.step(&[Event::Refresh]).unwrap();
        assert_eq!(
            (heights(page, 16.), heights(page, 20.)),
            (0, ROWS),
            "{name}"
        );
        letters.height.store(24, Relaxed);
        page.step(&[Event::Handler("count", &[]), Event::Refresh])
            .unwrap();
        assert_eq!(heights(page, 24.), ROWS, "{name}");
    });
}

#[test]
fn a_new_environment_asks_the_app_again_for_every_row() {
    static LARGER: Letters = Letters {
        calls: AtomicUsize::new(0),
        height: AtomicUsize::new(20),
    };
    each_page(|name, page, _| {
        assert_eq!(heights(page, 16.), ROWS, "{name}");
        let environment = Environment::default().with_pure_host(&LARGER);
        page.refresh_environment(environment).unwrap();
        assert_eq!(
            (heights(page, 16.), heights(page, 20.)),
            (0, ROWS),
            "{name}"
        );
    });
}

#[test]
fn a_row_that_comes_back_after_a_refresh_has_the_new_answer() {
    static LARGER: Letters = Letters {
        calls: AtomicUsize::new(0),
        height: AtomicUsize::new(24),
    };
    let half = ROWS as u32 / 2;
    let mut lazy = 0;
    each_page(|name, page, letters| {
        let Some(list) = lazy_list(page) else { return };
        lazy += 1;
        page.step(&[Event::Rows(list, 0..half)]).unwrap();
        assert_eq!(heights(page, 16.), ROWS / 2, "{name}");
        letters.height.store(20, Relaxed);
        page.step(&[Event::Refresh]).unwrap();
        page.step(&[Event::Rows(list, half..2 * half)]).unwrap();
        assert_eq!(heights(page, 20.), ROWS / 2, "{name}");
        let environment = Environment::default().with_pure_host(&LARGER);
        page.refresh_environment(environment).unwrap();
        page.step(&[Event::Rows(list, 0..half)]).unwrap();
        assert_eq!(heights(page, 24.), ROWS / 2, "{name}");
    });
    assert_eq!(lazy, 2 * BODIES.len());
}
