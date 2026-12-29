use super::{numbers, rgba};
use crate::{
    Record, Value,
    protocol::{Fields, printed},
};
use loom_compiler::double_description;
use loom_runtime::number::parse_double;
use loom_strings::{canonical, equal, splits_between};
use std::{borrow::Cow, collections::HashMap};

const SIDES: [&str; 4] = ["x", "y", "width", "height"];
const SHOWN: [&str; 11] = [
    "id",
    "kind",
    "role",
    "path",
    "frame",
    "text",
    "source",
    "components",
    "skin",
    "clippedBy",
    "measurement",
];

#[derive(Clone, Copy, PartialEq)]
enum Comparison {
    Unlike,
    AtMost,
    AtLeast,
    Equal,
    Holds,
    Below,
    Above,
}

impl Comparison {
    const ALL: [(&str, Self); 7] = [
        ("!=", Self::Unlike),
        ("<=", Self::AtMost),
        (">=", Self::AtLeast),
        ("=", Self::Equal),
        ("~", Self::Holds),
        ("<", Self::Below),
        (">", Self::Above),
    ];
    fn split(text: &str) -> Option<(&str, &'static str, Self, &str)> {
        text.char_indices().find_map(|(at, _)| {
            let (key, rest) = text.split_at(at);
            Self::ALL.iter().find_map(|&(sign, comparison)| {
                let value = rest.strip_prefix(sign)?;
                let next = value.chars().next();
                let whole = next.is_none_or(|next| splits_between('=', next));
                whole.then_some((key, sign, comparison, value))
            })
        })
    }
    fn of(self, a: f64, b: f64) -> bool {
        match self {
            Self::Unlike => a != b,
            Self::AtMost => a <= b,
            Self::AtLeast => a >= b,
            Self::Equal | Self::Holds => a == b,
            Self::Below => a < b,
            Self::Above => a > b,
        }
    }
}

enum Subject<'a> {
    Flag(&'a str),
    Clipped,
    Truncated,
    Style(&'a str),
    Field(&'a str),
    Component,
    Ancestor,
    Parent,
    Overlaps,
}

impl<'a> Subject<'a> {
    fn read(key: &'a str) -> Option<Self> {
        Some(match key.strip_prefix("state.").unwrap_or(key) {
            name @ ("visible" | "selected" | "focused" | "disabled" | "tappable" | "hoverable"
            | "hovered" | "pressed" | "offscreen" | "secure") => Self::Flag(name),
            "clipped" => Self::Clipped,
            "truncated" => Self::Truncated,
            _ => match key {
                name @ ("id" | "path" | "role" | "text" | "label" | "kind") => Self::Field(name),
                "component" => Self::Component,
                "ancestor" => Self::Ancestor,
                "parent" => Self::Parent,
                "overlaps" => Self::Overlaps,
                "color" => Self::Style("foreground"),
                _ => Self::Style(key.strip_prefix("style.")?),
            },
        })
    }
}

enum Filter<'a> {
    Side(usize, Comparison, f64),
    Row(Subject<'a>, Comparison, &'a str),
}

impl<'a> Filter<'a> {
    fn read(clause: &'a str) -> Result<Self, String> {
        let expression = trim(clause);
        let (key, comparison, target) = match Comparison::split(expression) {
            Some((key, sign, comparison, value)) => {
                let value = trim(value);
                if !value.starts_with('"') && value.contains(sign) {
                    return Err(format!("Invalid comparison {clause}"));
                }
                (trim(key), comparison, value.trim_matches('"'))
            }
            None => (expression, Comparison::Equal, "true"),
        };
        if let Some(side) = SIDES.iter().position(|side| *side == key) {
            let number = parse_double(target).filter(|number| number.is_finite());
            return match (comparison, number) {
                (Comparison::Holds, _) | (_, None) => Err(format!("Expected a number after {key}")),
                (_, Some(number)) => Ok(Self::Side(side, comparison, number)),
            };
        }
        match comparison {
            Comparison::Equal | Comparison::Unlike | Comparison::Holds => {
                let subject = Subject::read(key);
                let subject = subject.ok_or_else(|| format!("Unknown selector {clause}"))?;
                Ok(Self::Row(subject, comparison, target))
            }
            _ => Err(format!("Unsupported comparison {clause}")),
        }
    }
}

fn clauses(selector: &str) -> Vec<&str> {
    const AND: &str = " and ";
    let mut found = Vec::<&str>::new();
    let mut start = 0;
    for piece in selector.split(AND) {
        let end = start + piece.len();
        let open = found.last().copied().filter(|last| {
            Comparison::split(last).is_some_and(|(_, _, _, value)| {
                let value = trim(value).strip_prefix('"');
                value.is_some_and(|value| !value.ends_with('"'))
            })
        });
        match (open, found.last_mut()) {
            (Some(open), Some(last)) => *last = &selector[start - AND.len() - open.len()..end],
            _ => found.push(piece),
        }
        start = end + AND.len()
    }
    found
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| {
        matches!(c, '\t' | '\u{200b}')
            || c.is_whitespace() && !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}')
    })
}

fn joins(letter: char) -> bool {
    let joins = matches!(letter, '\u{1160}'..='\u{11ff}') || !splits_between('x', letter);
    joins && letter != '\u{200d}'
}

fn fold(letter: char, letters: &mut String) {
    match letter {
        'ı' | '\u{10000}'.. => letters.push(letter),
        _ => letters.extend(
            letter
                .to_lowercase()
                .flat_map(char::to_uppercase)
                .flat_map(char::to_lowercase),
        ),
    }
}

fn folded(text: &str) -> (String, Vec<usize>) {
    let mut all = String::with_capacity(text.len());
    let mut edges = vec![0];
    let mut group = String::new();
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        fold(letter, &mut group);
        if letters.peek().is_none_or(|&next| !joins(next)) {
            all.push_str(&canonical(&group));
            edges.push(all.len());
            group.clear()
        }
    }
    (all, edges)
}

pub(crate) fn contains_case_insensitive(text: &str, part: &str) -> bool {
    let ((text, edges), (part, _)) = (folded(text), folded(part));
    let ends = |end: usize| edges.binary_search(&end).is_ok();
    let mut starts = edges.iter();
    !part.is_empty()
        && starts.any(|&start| text[start..].starts_with(&part) && ends(start + part.len()))
}

fn printable(value: &Value) -> Cow<'_, str> {
    match value {
        Value::String(text) => Cow::Borrowed(text),
        Value::Double(number) => double_description(*number).into(),
        value => value.text().into(),
    }
}

fn is_component(row: &Value, name: &str) -> bool {
    let Some(components) = row.field("components").as_list() else {
        return false;
    };
    let name = canonical(name);
    components.iter().filter_map(Value::as_str).any(|call| {
        canonical(call)
            .strip_prefix(name.as_ref())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('@'))
    })
}

fn is_named(row: &Value, name: &str) -> bool {
    let mut names = ["id", "path", "kind"].iter();
    names.any(|key| row.string(key).is_some_and(|own| equal(own, name))) || is_component(row, name)
}

struct Index<'a> {
    rows: &'a [Value],
    frames: Vec<[f64; 4]>,
    parents: Vec<Option<usize>>,
    children: HashMap<Option<usize>, Vec<usize>>,
}

impl<'a> Index<'a> {
    fn new(rows: &'a [Value]) -> Self {
        let frame = |row: &Value| numbers(row.field("frame")).unwrap_or_default();
        let mut open = Vec::<usize>::new();
        let mut parents = Vec::with_capacity(rows.len());
        let mut children = HashMap::<_, Vec<usize>>::new();
        for (i, row) in rows.iter().enumerate() {
            open.truncate(row.integer("depth").unwrap_or_default().max(0) as usize);
            let parent = open.last().copied();
            parents.push(parent);
            children.entry(parent).or_default().push(i);
            open.push(i)
        }
        Self {
            rows,
            frames: rows.iter().map(frame).collect(),
            parents,
            children,
        }
    }
    fn overlaps(&self, i: usize, j: usize) -> bool {
        let shown = |i: usize| self.rows[i].field("visible") == &Value::Bool(true);
        let (a, b) = (self.frames[i], self.frames[j]);
        let meets = |side: usize| {
            let end = (a[side] + a[side + 2]).min(b[side] + b[side + 2]);
            end > a[side].max(b[side])
        };
        i != j && shown(i) && shown(j) && meets(0) && meets(1)
    }
    fn matches(&self, filter: &Filter<'_>, i: usize) -> bool {
        let (subject, comparison, target) = match filter {
            Filter::Side(side, comparison, number) => {
                return comparison.of(self.frames[i][*side], *number);
            }
            Filter::Row(subject, comparison, target) => (subject, *comparison, *target),
        };
        let row = &self.rows[i];
        let invert = comparison == Comparison::Unlike;
        let truth = |value: bool| Cow::Borrowed(if value { "true" } else { "false" });
        let actual = match *subject {
            Subject::Component => return is_component(row, target) != invert,
            Subject::Ancestor => {
                let mut above = std::iter::successors(self.parents[i], |&i| self.parents[i]);
                return above.any(|i| is_named(&self.rows[i], target)) != invert;
            }
            Subject::Parent => {
                let parent = self.parents[i];
                return parent.is_some_and(|i| is_named(&self.rows[i], target)) != invert;
            }
            Subject::Overlaps => {
                let mut beside = self.children[&self.parents[i]].iter();
                let named = |j: usize| target == "true" || is_named(&self.rows[j], target);
                return beside.any(|&j| named(j) && self.overlaps(i, j)) != invert;
            }
            Subject::Flag(name) => truth(row.field(name) == &Value::Bool(true)),
            Subject::Clipped => truth(row.contains("clippedBy")),
            Subject::Truncated => {
                let measured = row.field("measurement").field("truncated");
                truth(measured == &Value::Bool(true))
            }
            Subject::Style(name) => printable(row.field("style").field(name)),
            Subject::Field(name) => printable(row.field(name)),
        };
        if comparison == Comparison::Holds {
            return contains_case_insensitive(&actual, target);
        }
        if matches!(subject, Subject::Style(_)) && target.starts_with('#') {
            let color = rgba(target);
            return (color.is_some() && rgba(&actual) == color) != invert;
        }
        equal(&actual, target) != invert
    }
}

pub fn find(rows: &[Value], selector: &str, tokens: i64) -> Result<Record, String> {
    let clauses = clauses(selector);
    if clauses.len() > 16 || selector.len() > 2048 {
        return Err("Selector too long".into());
    }
    let filters = clauses.into_iter().map(Filter::read);
    let filters = filters.collect::<Result<Vec<_>, _>>()?;
    let index = Index::new(rows);
    let mut budget = tokens.clamp(256, 64000) * 3 - 80;
    let mut matches = vec![];
    let mut count = 0;
    for (i, row) in rows.iter().enumerate() {
        if !filters.iter().all(|filter| index.matches(filter, i)) {
            continue;
        }
        count += 1;
        if budget <= 0 {
            continue;
        }
        let shown = SHOWN.iter().filter(|name| row.contains(name));
        let entry = Value::Record(Record::from_pairs(
            shown.map(|&name| (name.into(), row.field(name).clone())),
        ));
        budget -= printed(&entry).len() as i64 + 1;
        if budget >= 0 {
            matches.push(entry)
        }
    }
    let cut = rows.last().map(|row| row.field("more")) == Some(&Value::Bool(true));
    let more = count > matches.len() || cut;
    Ok(Record::from_pairs([
        ("count".into(), Value::Int(count as i64)),
        ("matches".into(), Value::list(matches)),
        ("more".into(), Value::Bool(more)),
    ]))
}
