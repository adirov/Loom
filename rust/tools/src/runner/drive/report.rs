use super::{Fields, Row, Value};
use std::collections::HashMap;

pub fn quote(s: &str) -> String {
    let mut text = String::new();
    for c in crate::docs::quote(s).replace("\\/", "/").chars() {
        if matches!(c,'\u{85}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
            text.push_str(&format!("\\u{:04x}", c as u32))
        } else {
            text.push(c)
        }
    }
    text
}

pub fn json(v: &Value) -> String {
    match v {
        Value::String(s) => quote(s),
        Value::List(list) => list_string(list.iter().map(json)),
        Value::Record(r) => format!(
            "{{{}}}",
            r.iter()
                .map(|(k, v)| format!("{}: {}", quote(k), json(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => crate::protocol::encode(v),
    }
}
pub fn list_string(values: impl Iterator<Item = String>) -> String {
    format!("[{}]", values.collect::<Vec<_>>().join(", "))
}

#[derive(Default, Clone)]
pub struct Control {
    pub path: String,
    id: Option<String>,
    pub role: String,
    title: String,
    label: Option<String>,
    pub actions: Vec<&'static str>,
    pub disabled: bool,
    pub visible: bool,
    offscreen: bool,
    duplicate: bool,
    attrs: Vec<(&'static str, Value)>,
}
impl Control {
    pub fn id(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.path)
    }
    pub fn shown(&self) -> bool {
        self.visible
            && !self.duplicate
            && (!self.actions.is_empty() || !self.title.is_empty() || self.id.is_some())
    }
    pub fn content(&self) -> bool {
        !self.title.is_empty() || self.actions.iter().any(|a| *a != "scroll")
    }
    pub fn json(&self) -> String {
        let mut out = format!(
            "{{\"id\": {}, \"role\": {}, \"enabled\": {}",
            quote(self.id()),
            quote(&self.role),
            !self.disabled
        );
        if !self.title.is_empty() {
            out.push_str(&format!(", \"text\": {}", quote(&self.title)))
        }
        if let Some(label) = &self.label
            && label != &self.title
        {
            out.push_str(&format!(", \"label\": {}", quote(label)))
        }
        if !self.actions.is_empty() && !self.disabled {
            out.push_str(&format!(
                ", \"actions\": {}",
                list_string(self.actions.iter().map(|v| quote(v)))
            ))
        }
        for (k, v) in &self.attrs {
            out.push_str(&format!(", \"{k}\": {}", json(v)))
        }
        out.push('}');
        out
    }
    pub fn describe(&self) -> String {
        let role = if self
            .role
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && self
                .role
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.role.clone()
        } else {
            quote(&self.role)
        };
        let mut words = vec![
            quote(self.id()),
            role,
            quote(&self.title),
            if self.disabled { "disabled" } else { "enabled" }.into(),
        ];
        if !self.disabled && !self.actions.is_empty() {
            words.push(self.actions.join("/"))
        }
        if let Some(label) = &self.label
            && label != &self.title
        {
            words.push(format!("label={}", quote(label)))
        }
        for key in ["selected", "value", "focused", "frame"] {
            if let Some((_, v)) = self.attrs.iter().find(|(k, _)| *k == key) {
                words.push(format!("{key}={}", json(v)))
            }
        }
        words.join(" ")
    }
}

pub fn controls(rows: &[Row], frames: bool) -> Vec<Control> {
    let mut stack: Vec<usize> = Vec::new();
    let mut result: Vec<Control> = Vec::with_capacity(rows.len());
    for row in rows {
        let v = &row.fields;
        stack.truncate(v.integer("depth").unwrap_or_default().max(0) as usize);
        let kind = v.string("kind").unwrap_or_default();
        let tappable = v.field("tappable").is_truthy();
        let disabled =
            v.field("disabled").is_truthy() || stack.last().is_some_and(|&p| result[p].disabled);
        let role = v.string("role").unwrap_or_else(|| {
            if tappable && !matches!(kind, "toggle" | "segments" | "textField" | "searchField") {
                "button"
            } else {
                kind
            }
        });
        let label = v.string("label");
        let title = v
            .string("text")
            .filter(|s| !s.is_empty())
            .or(label)
            .unwrap_or_default();
        let actions = match kind {
            "textField" | "searchField" | "codeField" => vec!["type", "focus"],
            "segments" => vec!["choose"],
            "scroll" | "hscroll" => vec!["scroll"],
            _ if tappable || matches!(kind, "toggle" | "button") => {
                vec![if matches!(role, "toggle" | "switch" | "checkBox") {
                    "toggle"
                } else {
                    "press"
                }]
            }
            _ => vec![],
        };
        let mut attrs = Vec::new();
        for key in ["focused", "value", "selected", "frame"] {
            if v.contains(key)
                && !(key == "value" && actions.contains(&"type"))
                && (key != "frame" || frames)
            {
                attrs.push((key, v.field(key).clone()))
            }
        }
        let visible = v.field("visible").is_truthy();
        let mut duplicate = false;
        if kind == "toggle"
            && visible
            && let Some(&p) = stack.iter().rev().find(|&&p| !result[p].actions.is_empty())
            && result[p].actions == ["press"]
        {
            let parent = &mut result[p];
            parent.actions.push("toggle");
            parent.attrs.retain(|(k, _)| *k != "value");
            let pos = parent
                .attrs
                .iter()
                .take_while(|(k, _)| *k == "focused")
                .count();
            parent
                .attrs
                .insert(pos, ("value", v.field("value").clone()));
            duplicate = !v.contains("id");
        }
        if visible
            && !title.is_empty()
            && let Some(&p) = stack
                .iter()
                .rev()
                .find(|&&p| !result[p].actions.is_empty() && !result[p].actions.contains(&"scroll"))
        {
            if result[p].title.is_empty() {
                result[p].title = title.to_owned()
            }
            duplicate |= result[p].title == title && actions.is_empty() && !v.contains("id");
        }
        stack.push(result.len());
        result.push(Control {
            path: v.string("path").unwrap_or_default().to_owned(),
            id: v.string("id").map(str::to_owned),
            role: role.to_owned(),
            title: title.to_owned(),
            label: label.map(str::to_owned),
            actions,
            visible,
            disabled,
            duplicate,
            attrs,
            offscreen: v.field("offscreen").is_truthy(),
        });
    }
    result
}

pub fn resolve<'a>(
    items: &'a [Control],
    selector: &Value,
    optional: bool,
) -> Result<Option<&'a Control>, String> {
    let id = selector.as_str().filter(|s| !s.is_empty());
    let pair = selector
        .as_record()
        .is_some_and(|r| r.len() == 2 && selector.contains("role") && selector.contains("text"));
    if id.is_none() && !pair {
        return Err(r#"use an id or {"role":"button","text":"Save"}"#.into());
    }
    let mut reason = "no such element";
    let mut found = None;
    let mut count = 0;
    for item in items {
        let matches = if let Some(id) = id {
            item.path == id || item.id.as_deref() == Some(id)
        } else {
            selector.string("role") == Some(item.role.as_str())
                && selector
                    .string("text")
                    .is_some_and(|s| item.title == s || item.label.as_deref() == Some(s))
        };
        if !matches {
            continue;
        }
        if reason == "no such element" {
            reason = if item.offscreen {
                "outside the window"
            } else {
                "hidden or clipped"
            }
        }
        if item.visible {
            count += 1;
            found = Some(item)
        }
    }
    if count > 1 {
        return Err(format!(
            "ambiguous {} matches {count} visible elements",
            json(selector)
        ));
    }
    if found.is_none() && !optional {
        return Err(format!("{} is {reason}", json(selector)));
    }
    Ok(found)
}

pub fn difference(before: &[Control], after: &[Control]) -> (Vec<String>, Vec<usize>) {
    let mut counts = HashMap::new();
    let mut old = HashMap::new();
    for item in before.iter().filter(|c| c.shown()) {
        *counts.entry(item.id()).or_insert(0usize) += 1;
        *old.entry(item.json()).or_insert(0usize) += 1;
    }
    let mut shown = Vec::new();
    for (i, item) in after.iter().enumerate().filter(|(_, c)| c.shown()) {
        if let Some(n) = counts.get_mut(item.id()) {
            *n = n.saturating_sub(1)
        }
        if let Some(n) = old.get_mut(&item.json())
            && *n != 0
        {
            *n -= 1
        } else {
            shown.push(i)
        }
    }
    let mut removed = Vec::new();
    for item in before.iter().filter(|c| c.shown()) {
        if let Some(n) = counts.remove(item.id()) {
            removed.extend(std::iter::repeat_n(item.id().to_owned(), n))
        }
    }
    (removed, shown)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Finding {
    pub rule: &'static str,
    pub element: String,
    pub source: Option<String>,
    pub detail: String,
}
impl Finding {
    pub fn value(&self) -> Value {
        let mut result = crate::Record::empty();
        result.set("detail", Value::string(&self.detail));
        if let Some(source) = &self.source {
            result.set("source", Value::string(source))
        }
        result.set("rule", Value::string(self.rule));
        result.set("element", Value::string(&self.element));
        Value::Record(result)
    }
    pub fn json(&self) -> String {
        if self.rule != "rowInsets" {
            let source = self
                .source
                .as_deref()
                .map(|s| format!(r#", "source": {}"#, quote(s)))
                .unwrap_or_default();
            return format!(
                r#"{{"detail": {}{}, "rule": {}, "element": {}}}"#,
                quote(&self.detail),
                source,
                quote(self.rule),
                quote(&self.element)
            );
        }
        format!(
            "{{\"rule\": {}, \"element\": {}, \"source\": {}, \"detail\": {}}}",
            quote(self.rule),
            quote(&self.element),
            self.source
                .as_deref()
                .map(quote)
                .unwrap_or_else(|| "null".into()),
            quote(&self.detail)
        )
    }
}
pub fn insets(rows: &[Row]) -> Vec<Finding> {
    let mut parents: Vec<usize> = vec![];
    let mut group = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    let mut edges = HashMap::<usize, std::collections::BTreeSet<i64>>::new();
    let at = |i: usize, k: usize| {
        rows[i]
            .fields
            .field("frame")
            .as_list()
            .and_then(|s| s.get(k))
            .and_then(Value::as_double)
            .unwrap_or_default() as i64
    };
    for (i, row) in rows.iter().enumerate() {
        let v = &row.fields;
        parents.truncate(v.integer("depth").unwrap_or_default().max(0) as usize);
        if v.field("visible").is_truthy() {
            if let Some(&p) = parents.last()
                && rows[p].fields.string("kind") == Some("vstack")
                && v.contains("id")
            {
                group.entry(p).or_default().push(i);
                edges.entry(i).or_default();
            }
            if v.string("kind") == Some("text")
                && v.field("text").is_truthy()
                && let Some(&parent) = parents.iter().rev().find(|p| edges.contains_key(*p))
            {
                edges
                    .get_mut(&parent)
                    .unwrap()
                    .insert(at(i, 0) - at(parent, 0));
            }
        }
        parents.push(i);
    }
    let mut findings = Vec::new();
    for siblings in group.values() {
        if siblings.len() < 3
            || siblings.iter().any(|p| edges[p].len() != 1)
            || siblings.windows(2).any(|w| {
                at(w[0], 0) != at(w[1], 0)
                    || at(w[0], 2) != at(w[1], 2)
                    || (at(w[0], 1) + at(w[0], 3) - at(w[1], 1)).abs() > 1
            })
        {
            continue;
        }
        let offset = |i: usize| *edges[&i].first().unwrap();
        if siblings.iter().any(|p| !(0..=32).contains(&offset(*p))) {
            continue;
        }
        let first = siblings[0];
        for &p in &siblings[1..] {
            let diff = offset(p) - offset(first);
            if diff.abs() >= 4 {
                let row = &rows[p].fields;
                let id = rows[first].fields.string("id").unwrap_or_default();
                findings.push(Finding {
                    rule: "rowInsets",
                    element: row.string("id").unwrap_or_default().to_owned(),
                    source: row.string("source").map(str::to_owned),
                    detail: format!(
                        "Text starts {} pt {} of {id}",
                        diff.abs(),
                        if diff < 0 { "left" } else { "right" }
                    ),
                });
                break;
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rows(text: &str) -> Vec<Row> {
        crate::json::parse(text)
            .unwrap()
            .as_list()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(index, fields)| Row {
                index,
                fields: fields.clone(),
            })
            .collect()
    }
    #[test]
    fn role_inherits_disabled_and_label() {
        let r = rows(
            r#"[{"depth":0,"kind":"vstack","disabled":true,"visible":true,"path":"@0"},{"depth":1,"kind":"button","tappable":true,"visible":true,"path":"@0.0"},{"depth":2,"kind":"text","text":"Save\n\"test\"","visible":true,"path":"@0.0.0"}]"#,
        );
        let shown = controls(&r, false);
        let button = resolve(
            &shown,
            &crate::json::parse(r#"{"role":"button","text":"Save\n\"test\""}"#).unwrap(),
            false,
        )
        .unwrap()
        .unwrap();
        assert!(button.disabled);
        assert_eq!(shown.iter().filter(|c| c.shown()).count(), 1);
        assert!(!button.json().contains("frame") && !button.json().contains("actions"));
        assert_eq!(button.describe().lines().count(), 1);
        let malicious = Control {
            role: "button\nOther".into(),
            title: "one\u{2028}two".into(),
            ..Default::default()
        };
        assert_eq!(malicious.describe().lines().count(), 1);
    }
    #[test]
    fn optional_geometry_and_ambiguity() {
        let mut r = rows(
            r#"[{"depth":0,"kind":"button","visible":true,"path":"@0","id":"save","text":"Go","frame":[1,2,3,4]}]"#,
        );
        assert!(controls(&r, true)[0].json().contains("[1, 2, 3, 4]"));
        assert!(!controls(&r, false)[0].json().contains("frame"));
        r.push(Row {
            index: 1,
            fields: r[0].fields.clone(),
        });
        assert!(
            resolve(&controls(&r, false), &Value::string("save"), false)
                .err()
                .unwrap()
                .contains("ambiguous")
        );
        let r = rows(
            r#"[{"depth":0,"kind":"button","visible":false,"path":"@0","id":"save","offscreen":true}]"#,
        );
        assert!(
            resolve(&controls(&r, false), &Value::string("save"), false)
                .err()
                .unwrap()
                .contains("outside")
        );
    }
    #[test]
    fn stacked_row_insets() {
        let sample = |x| {
            rows(&format!(
                r#"[{{"depth":0,"kind":"vstack"}},{{"depth":1,"kind":"zstack","id":"a","visible":true,"frame":[0,0,400,40]}},{{"depth":2,"kind":"text","text":"Title","visible":true,"frame":[{x},0,90,20]}},{{"depth":1,"kind":"zstack","id":"b","visible":true,"frame":[0,40,400,40]}},{{"depth":2,"kind":"text","text":"Title","visible":true,"frame":[14,40,90,20]}},{{"depth":1,"kind":"zstack","id":"c","visible":true,"frame":[0,80,400,40]}},{{"depth":2,"kind":"text","text":"Title","visible":true,"frame":[14,80,90,20]}}]"#
            ))
        };
        assert!(insets(&sample(25))[0].detail.contains("11 pt left"));
        assert!(insets(&sample(14)).is_empty());
    }
}
