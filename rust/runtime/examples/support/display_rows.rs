use loom_runtime::access::{Unattended, offered_actions};
use loom_runtime::display::{Display, Grid, Op, Pose, Rgba};
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::page::{PageLayout, TextHost};
use loom_runtime::layout::tree::bit;
use loom_runtime::model::{Frame, Value};
use loom_runtime::page::AccessAction;
use loom_runtime::session::Session;
use loom_runtime::values::Values;
use std::collections::HashMap;

pub type Shown = Vec<[String; 3]>;

const IMAGE: u16 = 29;
const VALUE: u16 = 30;
const BINDING: u16 = 37;
const CORNERS: u16 = 109;
const CHECKMARK: u16 = 140;
const CARRIED: [(&str, u16); 7] = [
    ("matrix", 84),
    ("rotation3d", 78),
    ("scene", 162),
    ("game", 219),
    ("series", 207),
    ("shader", 135),
    ("particles", 82),
];

fn encoded(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut word = 0u32;
        for at in 0..3 {
            word = word << 8 | *chunk.get(at).unwrap_or(&0) as u32;
        }
        for at in 0..4 {
            let shown = at <= chunk.len();
            let letter = LETTERS[(word >> (18 - at * 6)) as usize & 63] as char;
            out.push(if shown { letter } else { '=' });
        }
    }
    out
}

pub fn text(s: &str) -> String {
    format!("s{}", encoded(s.as_bytes()))
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

fn bits(v: f64) -> String {
    format!("d{:016x}", v.to_bits())
}

fn numbers(items: &[f64]) -> String {
    list(&items.iter().map(|&v| bits(v)).collect::<Vec<_>>())
}

fn rect(f: Frame) -> String {
    numbers(&[f.x, f.y, f.width, f.height])
}

fn color(c: Rgba) -> String {
    numbers(&c)
}

fn record(mut pairs: Vec<(String, String)>) -> String {
    pairs.sort();
    let items: Vec<_> = pairs.iter().map(|(k, v)| list(&[text(k), v.clone()])).collect();
    format!("r{}", list(&items))
}

pub fn value(values: Values<'_>, v: Value) -> String {
    match v {
        Value::Null => "n".into(),
        Value::Bool(true) => "t".into(),
        Value::Bool(false) => "f".into(),
        Value::Int(i) => format!("i{i}"),
        Value::Double(d) => bits(d),
        Value::String(id) => text(values.string(id).unwrap()),
        Value::List(range) => {
            let items = values.list(range).unwrap();
            list(&items.iter().map(|&v| value(values, v)).collect::<Vec<_>>())
        }
        Value::Record(id) => record(fields(values, id)),
        Value::Spans(id) => {
            let spans = values.spans(id).unwrap();
            let whole = values.string(spans.text).unwrap();
            let units: Vec<u16> = whole.encode_utf16().collect();
            let mut runs = Vec::new();
            for run in spans.runs {
                let (from, count) = (run.location as usize, run.length as usize);
                let part = String::from_utf16_lossy(&units[from..from + count]);
                let mut pairs = match run.attributes {
                    Value::Record(id) => fields(values, id),
                    _ => Vec::new(),
                };
                pairs.push(("text".into(), text(&part)));
                runs.push(record(pairs));
            }
            if spans.runs.is_empty() && !units.is_empty() {
                runs.push(record(vec![("text".into(), text(whole))]));
            }
            format!("p{}", list(&runs))
        }
    }
}

fn fields(values: Values<'_>, id: u32) -> Vec<(String, String)> {
    let (keys, items) = values.record(id).unwrap();
    keys.iter()
        .zip(items)
        .map(|(&key, &item)| (values.string(key).unwrap().to_owned(), value(values, item)))
        .collect()
}

fn corners_value(values: Values<'_>, v: Value, mirror: bool) -> String {
    if !mirror {
        return value(values, v);
    }
    let Value::Record(id) = v else {
        return value(values, v);
    };
    let pairs = fields(values, id)
        .into_iter()
        .map(|(k, v)| {
            let k = match k.as_str() {
                "topLeading" => "topTrailing".into(),
                "topTrailing" => "topLeading".into(),
                "bottomLeading" => "bottomTrailing".into(),
                "bottomTrailing" => "bottomLeading".into(),
                _ => k,
            };
            (k, v)
        })
        .collect();
    record(pairs)
}

fn paths(page: &PageLayout, e: u32, path: String, into: &mut HashMap<u32, String>) {
    for (i, &child) in page.layout.children(e).iter().enumerate() {
        paths(page, child, format!("{path}.{i}"), into);
    }
    into.insert(e, path);
}

pub fn rows(
    page: &mut PageLayout,
    session: &Session<'_>,
    viewport: Size,
    display: &mut Display,
    host: &mut impl TextHost,
) -> Shown {
    page.display(viewport, Grid::default(), display);
    let values = session.values();
    let mut found = HashMap::new();
    paths(page, page.root(), "@0".into(), &mut found);
    let (mut rows, mut ordinal) = (Shown::new(), 0);
    for (at, layer) in display.layers.iter().enumerate() {
        let path = &found[&layer.element];
        let mut row = |property: String, payload: String| {
            rows.push([path.clone(), property, payload]);
        };
        let instance = &session.instances()[layer.instance as usize];
        let props = instance.properties.slice(session.properties()).unwrap();
        let last = |keys: &[u16]| {
            let found = props.iter().rev().find(|p| p.action.is_none() && keys.contains(&p.key));
            found.map_or(Value::Null, |p| p.value)
        };
        let kind = format!("{:?}", page.layout.n(layer.element).kind);
        row(
            format!("display.{ordinal}"),
            list(&[kind.to_lowercase(), rect(layer.frame), rect(layer.clip), bits(layer.opacity)]),
        );
        ordinal += 1;
        let (shown, spans) = page.content(session, layer.instance).unwrap();
        for op in display.ops(at) {
            let payload = match *op {
                Op::Fill { frame, color: c, radius, ellipse } => list(&[
                    if ellipse { "ellipse" } else { "fill" }.into(),
                    rect(frame),
                    color(c),
                    bits(radius),
                ]),
                Op::Corners { frame, color: c } => {
                    let mirror = page.layout.tree.n(layer.element).has(bit::RTL)
                        && !page.pose(layer.element).flips;
                    list(&[
                        "corners".into(),
                        rect(frame),
                        color(c),
                        corners_value(values, last(&[CORNERS]), mirror),
                    ])
                }
                Op::Stroke { frame, color: c, width, radius } => {
                    list(&["stroke".into(), rect(frame), color(c), bits(width), bits(radius)])
                }
                Op::Text { frame, color: c, align } => {
                    let size = page.text_size(session, host, layer.element, frame.width).unwrap();
                    let by = page.insets(layer.element);
                    list(&[
                        "text".into(),
                        rect(frame),
                        color(c),
                        text(&shown),
                        value(values, spans),
                        bits(size.width),
                        bits(size.height),
                        bits(by.top),
                        bits(by.leading),
                        bits(by.bottom),
                        bits(by.trailing),
                        text(&format!("{align:?}").to_lowercase()),
                    ])
                }
                Op::Picture { .. } => continue,
                Op::Vector { frame, picture, color: c, tint } => list(&[
                    "vector".into(),
                    rect(frame),
                    format!("b{}", encoded(&session.document().vectors()[picture as usize].encode())),
                    color(c),
                    tint.map_or("n".into(), color),
                ]),
            };
            row(format!("display.{ordinal}"), payload);
            ordinal += 1;
        }
        let Pose { offset: [x, y], scale: [all, across, down], rotation, .. } = page.pose(layer.element);
        row("paint.transform".into(), numbers(&[x, y, all, across, down, rotation]));
        if let Value::String(id) = last(&[CHECKMARK])
            && let Ok(mark) = values.string(id)
            && !mark.is_empty()
        {
            row("paint.checkmark".into(), text(mark));
        }
        let image = values.text(last(&[IMAGE])).unwrap();
        row("paint.image".into(), text(&image));
        row("paint.text".into(), text(&shown));
        for (name, key) in &CARRIED[..2] {
            carried(&mut row, values, name, last(&[*key]));
        }
        let number = values.double(last(&[VALUE, BINDING])).filter(|v| !v.is_nan());
        row("paint.value".into(), bits(number.unwrap_or(0.0)));
        for (name, key) in &CARRIED[2..] {
            carried(&mut row, values, name, last(&[*key]));
        }
    }
    rows
}

pub fn spoken(page: &mut PageLayout, session: &Session<'_>) -> Shown {
    let mut found = HashMap::new();
    paths(page, page.root(), "@0".into(), &mut found);
    let nodes = page.access(session, &Unattended, None).unwrap();
    let mut rows = Shown::new();
    for node in &nodes {
        let parent = node.parent.map_or("-", |at| found[&nodes[at as usize].element].as_str());
        let role = format!("{:?}", node.role);
        let role = format!("{}{}", role[..1].to_lowercase(), &role[1..]);
        let truth = |v: bool| if v { "t" } else { "f" }.to_owned();
        let none = || "n".to_owned();
        let offered = offered_actions(session, page, node.instance).unwrap();
        let names: Vec<_> = offered.iter().map(|offered| text(&offered.name)).collect();
        let actions = offered.iter().filter_map(|offered| match offered.action {
            AccessAction::Named(index) => Some(format!("[i{index},{}]", text(&offered.name))),
            _ => None,
        });
        let actions: Vec<_> = actions.collect();
        for (name, payload) in [
            ("parent", parent.to_owned()),
            ("role", text(&role)),
            ("label", text(&node.label)),
            ("value", node.value.as_deref().map_or_else(none, text)),
            ("number", node.number.map_or_else(none, bits)),
            ("on", node.on.map_or_else(none, truth)),
            ("help", text(&node.help)),
            ("enabled", truth(node.enabled)),
            ("actions", format!("[{}]", actions.join(","))),
            ("offered", format!("[{}]", names.join(","))),
        ] {
            rows.push([found[&node.element].clone(), format!("access.{name}"), payload]);
        }
    }
    rows
}

fn carried(row: &mut impl FnMut(String, String), values: Values<'_>, name: &str, v: Value) {
    if !matches!(v, Value::Null) {
        row(format!("paint.{name}"), value(values, v));
    }
}

fn readable(payload: &str) -> String {
    let mut out = String::new();
    for part in payload.split(',') {
        let at = part.find(|c| c != '[').unwrap_or(0);
        let (open, body) = part.split_at(at);
        let end = body.trim_end_matches(']');
        let number = end.strip_prefix('d').and_then(|h| u64::from_str_radix(h, 16).ok());
        let words = end.strip_prefix('s').filter(|_| payload.starts_with('s')).map(super::plain);
        let shown = number.map_or(words.unwrap_or(end.to_owned()), |n| f64::from_bits(n).to_string());
        out += &format!("{open}{shown}{} ", &body[end.len()..]);
    }
    out
}

pub fn difference(want: &Shown, got: &Shown) -> Option<String> {
    for at in 0..want.len().max(got.len()) {
        let (Some(w), Some(g)) = (want.get(at), got.get(at)) else {
            let (side, row) = if at < want.len() { ("swift", &want[at]) } else { ("rust", &got[at]) };
            return Some(format!("{} {} only in {side}", row[0], row[1]));
        };
        let first = |payload: &str| payload.replacen("[s", "[", 1);
        let layer = |payload: &str| {
            let (head, rest) = payload.split_once(',').unwrap_or((payload, ""));
            format!("[{},{rest}", super::plain(head.trim_start_matches('[')))
        };
        let same = w == g
            || w[..2] == g[..2] && w[1].starts_with("display.") && layer(&w[2]) == g[2];
        if !same {
            let cut = |s: String| s.chars().take(260).collect::<String>();
            return Some(format!(
                "{} {} {} against {} {} {}",
                w[0],
                w[1],
                cut(readable(&first(&w[2]))),
                g[0],
                g[1],
                cut(readable(&g[2]))
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_runtime::binary::DecodeProfile;
    use loom_runtime::document::decode;
    use loom_runtime::layout::engine::TextAnswer;
    use loom_runtime::layout::page::TextItem;
    use loom_runtime::model::Trust;

    struct Fixed;

    impl TextHost for Fixed {
        fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
            TextAnswer {
                size: Size { width: item.text.len() as f64 * 8.0, height: 16.0 },
                reusable: true,
            }
        }

        fn image(&mut self, _: &str) -> Size {
            Size { width: 16.0, height: 16.0 }
        }
    }

    #[test]
    fn rtl_corners_swap_leading_and_trailing_unless_element_flips() {
        let raw: Vec<u8> = "4c4f4f4d09000700016107233131323233330d626f74746f6d4c656164696e670e626f74746f6d547261696c696e6701620a746f704c656164696e6702020304010600000000000503000100000501000000040a0003500b000350110005026d00080003240308010003000100000505000000050a0003500b000350110005026d00080103200204020102000000020103040000070000"
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        let document = decode(&raw, DecodeProfile::Bundled).unwrap();
        let mut session = Session::open(document, Trust::App).unwrap();
        let mut page = PageLayout::default();
        page.layout.right_to_left = true;
        let viewport = Size { width: 200.0, height: 200.0 };
        page.show(&mut session, &mut Fixed, viewport).unwrap();
        let mut display = Display::default();
        let shown = rows(&mut page, &session, viewport, &mut display, &mut Fixed);
        let corner_rows: Vec<&String> = shown
            .iter()
            .filter(|[_, _, payload]| payload.starts_with("[corners,"))
            .map(|[_, _, payload]| payload)
            .collect();
        assert_eq!(corner_rows.len(), 2);
        let swapped = record(vec![
            ("bottomLeading".into(), "i4".into()),
            ("bottomTrailing".into(), "i18".into()),
        ]);
        let kept = record(vec![("topLeading".into(), "i16".into())]);
        assert!(corner_rows[0].ends_with(&format!("{swapped}]")), "{}", corner_rows[0]);
        assert!(corner_rows[1].ends_with(&format!("{kept}]")), "{}", corner_rows[1]);
    }
}
