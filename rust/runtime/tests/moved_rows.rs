#![forbid(unsafe_code)]
use loom_runtime::binary::DecodeProfile;
use loom_runtime::document::decode;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{PageLayout, TextHost, TextItem};
use loom_runtime::layout::tree::{Kind, NIL};
use loom_runtime::model::{SlotId, Trust, Value};
use loom_runtime::session::{Event, Input, ListOp, Session};

const SWIFT: &str = include_str!("fixtures/moved-rows.txt");
const VIEWPORT: Size = Size {
    width: 300.0,
    height: 400.0,
};

struct Cells;

impl TextHost for Cells {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        let width = item.text.len() as f64 * 8.0;
        TextAnswer {
            size: Size { width, height: 16.0 },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

type Row = [(&'static str, Input<'static>); 2];

fn bytes(hex: &str) -> Vec<u8> {
    let digits = (0..hex.len()).step_by(2);
    digits.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn row(id: &str) -> Row {
    let id: i64 = id.parse().unwrap();
    [("h", Input::Int(24 + id * 7 % 30)), ("id", Input::Int(id))]
}

fn scroll(page: &PageLayout) -> u32 {
    let mut e = page.root();
    while page.layout.tree.n(e).kind != Kind::Scroll {
        e = page.layout.tree.children(e)[0];
    }
    e
}

fn act(session: &mut Session<'_>, page: &mut PageLayout, field: Option<&str>, scale: i64, word: &str) {
    if let Some(distance) = word.strip_prefix("scroll:") {
        page.scroll_by(scroll(page), distance.parse().unwrap());
        return;
    }
    if let Some(ids) = word.strip_prefix("set:") {
        let rows: Vec<_> = ids.split('.').map(row).collect();
        let rows: Vec<_> = rows.iter().map(|row| Input::Record(row)).collect();
        let record = field.map(|name| [(name, Input::List(&rows))]);
        let value = record.as_ref().map_or(Input::List(&rows), |record| Input::Record(record));
        session.step(&[Event::Set(SlotId(0), value)]).unwrap();
        return;
    }
    let words: Vec<Vec<_>> = word.split('+').map(|op| op.split(':').collect()).collect();
    let rows: Vec<_> = words.iter().map(|w| row(w[w.len() - 1])).collect();
    let ops: Vec<_> = words
        .iter()
        .zip(&rows)
        .map(|(w, row)| {
            let first: i64 = w[1].parse().unwrap();
            let key = Input::Int(first * scale);
            match w[0] {
                "move" => ListOp::Move { key, to: w[2].parse().unwrap(), from: None },
                "remove" => ListOp::Remove { key, at: None },
                _ => ListOp::Insert { at: first, record: Input::Record(row) },
            }
        })
        .collect();
    session.apply_list_ops(SlotId(0), field, &ops).unwrap();
}

fn seen(page: &PageLayout, session: &Session<'_>) -> String {
    let tree = &page.layout.tree;
    let instances = session.instances();
    let scroll = scroll(page);
    let mut out = Vec::new();
    for (at, instance) in instances.iter().enumerate() {
        if instance.row_index.is_none() {
            continue;
        }
        let mut leaf = page.element(at).unwrap();
        while tree.n(leaf).kind.transparent() {
            leaf = tree.children(leaf)[0];
        }
        let (mut top, mut e) = (-tree.offset(scroll).y, leaf);
        while e != NIL {
            top += tree.n(e).frame.y;
            e = tree.n(e).parent;
        }
        if top + tree.n(leaf).frame.height <= 0.0 || top >= VIEWPORT.height {
            continue;
        }
        let text = instances[at..].iter().find_map(|i| {
            let props = i.properties.slice(session.properties()).unwrap();
            let text = props.iter().find(|p| p.key == 0 && matches!(p.value, Value::String(_)))?;
            session.values().text(text.value).ok()
        });
        out.push(format!("{}@{top:?}", text.unwrap()));
    }
    out.join(" ")
}

#[test]
fn a_scrolled_list_stays_in_place_and_keeps_its_heights_when_rows_move() {
    let mut wrong = Vec::new();
    let mut steps = 0;
    for part in SWIFT.split("page ").skip(1) {
        let mut lines = part.lines();
        let (name, code) = lines.next().unwrap().split_once(": ").unwrap();
        let data = bytes(code);
        let document = decode(&data, DecodeProfile::Bundled).unwrap();
        let mut session = Session::open(document, Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.layout.scale = 2.0;
        page.row_keep = Some(4.0);
        let field = (name == "field").then_some("rest");
        let scale = if name == "key with the place" { 100 } else { 1 };
        for line in lines {
            let (step, want) = line.split_once(" = ").unwrap();
            step.split(' ').for_each(|word| act(&mut session, &mut page, field, scale, word));
            page.show(&mut session, &mut Cells, VIEWPORT).unwrap();
            let seen = seen(&page, &session);
            steps += 1;
            if seen != want {
                wrong.push(format!("{name}, {step}\n swift {want}\n rust  {seen}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} differ\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(steps, 320);
}
