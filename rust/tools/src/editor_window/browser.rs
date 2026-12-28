//! `LibraryBrowserState` of `LibraryBrowser.swift` and the values of `LibraryBrowserDocument.swift`.
//!
//! The sections of the browser (the search of the library and of the document) and the page of an entry (`DocDetail`) are made elsewhere;
//! the state takes them as the closures `reload` and `document_values` are given.
use super::ink::{
    Badge, BadgeStyle, DocPage, Tint, badge, hex_color, record, spans, tint_of_access, tint_of_kind,
};
use super::palette;
use crate::Value;
use loom_code_editor::{DocEntry, EditorEntryRow};

/// An entry of the library as the browser reads it: the documentation the editor's popup has and the names of the insertion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserEntry {
    pub doc: DocEntry,
    pub qualified_name: String,
    pub insert_template: Option<String>,
}

impl BrowserEntry {
    pub fn is_modifier(&self) -> bool {
        self.doc.kind == "modifier"
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub library_name: Option<String>,
    pub imported: bool,
    pub items: Vec<BrowserEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Libraries,
    Prelude,
    Stdlib,
    Views,
    Modifiers,
    Timers,
}

pub const FILTER_TABS: [(&str, Filter); 6] = [
    ("All", Filter::All),
    ("Libs", Filter::Libraries),
    ("Prelude", Filter::Prelude),
    ("Stdlib", Filter::Stdlib),
    ("Views", Filter::Views),
    ("Mods", Filter::Modifiers),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Header {
        title: String,
        count: i64,
        imported: bool,
        library_name: Option<String>,
    },
    Entry {
        entry: BrowserEntry,
        library_name: Option<String>,
        imported: bool,
    },
}

impl Row {
    pub fn is_header(&self) -> bool {
        matches!(self, Row::Header { .. })
    }

    pub fn badge(&self) -> Option<Badge> {
        matches!(
            self,
            Row::Header {
                imported: true,
                library_name: Some(_),
                ..
            }
        )
        .then(|| Badge {
            text: "imported".into(),
            tint: Tint::Green,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    Changed,
    Close,
    Insert {
        entry: BrowserEntry,
        missing_import: Option<String>,
    },
}

pub struct LibraryBrowserState {
    pub source: String,
    /// Whether the completion data has a module resolver: rows of a search are then never reused.
    pub has_module_resolver: bool,
    pub query: String,
    pub filter: Filter,
    rows: Vec<Row>,
    revision: i64,
    selected_row: i64,
}

impl Default for LibraryBrowserState {
    fn default() -> Self {
        Self {
            source: String::new(),
            has_module_resolver: false,
            query: String::new(),
            filter: Filter::All,
            rows: vec![],
            revision: 0,
            selected_row: -1,
        }
    }
}

pub fn insert_title(missing_import: Option<&str>) -> String {
    missing_import.map_or("Insert".into(), |library| {
        format!("Insert + import {library}")
    })
}

/// The text inserted for an entry at `location` (a UTF-16 offset) of `source`: a modifier gets its dot unless one precedes.
pub fn snippet(entry: &BrowserEntry, source: &str, location: usize) -> String {
    let text = entry
        .insert_template
        .clone()
        .unwrap_or_else(|| entry.qualified_name.clone());
    let follows_dot = location > 0
        && source
            .encode_utf16()
            .nth(location - 1)
            .expect("the location is in the source")
            == 46;
    if entry.is_modifier() && !follows_dot {
        format!(".{text}")
    } else {
        text
    }
}

impl LibraryBrowserState {
    pub fn with_source(source: &str) -> Self {
        Self {
            source: source.into(),
            ..Self::default()
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn revision(&self) -> i64 {
        self.revision
    }

    pub fn selected_row(&self) -> i64 {
        self.selected_row
    }

    pub fn filter_tab(&self) -> Option<usize> {
        FILTER_TABS.iter().position(|tab| tab.1 == self.filter)
    }

    pub fn select_filter(&mut self, tab: i64) -> bool {
        let Some(&(_, filter)) = usize::try_from(tab)
            .ok()
            .and_then(|tab| FILTER_TABS.get(tab))
        else {
            return false;
        };
        self.filter = filter;
        true
    }

    pub fn clear_search(&mut self) -> bool {
        if self.query.is_empty() && self.filter == Filter::All {
            return false;
        }
        self.query.clear();
        self.filter = Filter::All;
        true
    }

    /// Rebuilds the rows from the sections `sections(source, query, filter)` gives; whether they changed.
    pub fn reload(
        &mut self,
        search_changed: bool,
        source_pending: bool,
        previous_entry: Option<&BrowserEntry>,
        sections: impl FnOnce(&str, &str, Filter) -> Vec<Section>,
    ) -> bool {
        let can_reuse_rows = search_changed && !source_pending && !self.has_module_resolver;
        let mut built = vec![];
        for section in sections(&self.source, &self.query, self.filter) {
            built.push(Row::Header {
                title: section.title.clone(),
                count: section.items.len() as i64,
                imported: section.imported,
                library_name: section.library_name.clone(),
            });
            built.extend(section.items.into_iter().map(|entry| Row::Entry {
                entry,
                library_name: section.library_name.clone(),
                imported: section.imported,
            }));
        }
        let changed = !can_reuse_rows || self.rows != built;
        if changed {
            self.rows = built;
            self.revision += 1;
        }
        let kept = previous_entry
            .and_then(|entry| self.find_row(&entry.qualified_name, Some(&entry.doc.kind)));
        self.selected_row = kept
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| !row.is_header())
                    .map(|row| row as i64)
            })
            .unwrap_or(-1);
        changed
    }

    pub fn select(&mut self, row: i64) -> bool {
        if row < 0 || row >= self.rows.len() as i64 || self.rows[row as usize].is_header() {
            return false;
        }
        self.selected_row = row;
        true
    }

    pub fn selected(&self) -> Option<(BrowserEntry, Option<String>)> {
        self.selection_at(self.selected_row)
    }

    pub fn find_row(&self, name: &str, kind: Option<&str>) -> Option<i64> {
        self.rows
            .iter()
            .position(|row| match row {
                Row::Entry { entry, .. } => {
                    kind.is_none_or(|kind| entry.doc.kind == kind)
                        && (entry.qualified_name == name
                            || entry.doc.name == name
                            || format!(".{}", entry.doc.name) == name)
                }
                Row::Header { .. } => false,
            })
            .map(|row| row as i64)
    }

    pub fn visible_entry_names(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter_map(|row| {
                if let Row::Entry { entry, .. } = row {
                    Some(entry.qualified_name.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn selection_at(&self, row: i64) -> Option<(BrowserEntry, Option<String>)> {
        if row < 0 || row >= self.rows.len() as i64 {
            return None;
        }
        let Row::Entry {
            entry,
            library_name,
            imported,
        } = &self.rows[row as usize]
        else {
            return None;
        };
        Some((
            entry.clone(),
            if *imported {
                None
            } else {
                library_name.clone()
            },
        ))
    }

    pub fn insertion(
        &self,
        requested: &BrowserEntry,
        selected_row: i64,
    ) -> Option<(BrowserEntry, Option<String>)> {
        let selected = self.selection_at(selected_row)?;
        (requested.qualified_name == selected.0.qualified_name
            && requested.doc.kind == selected.0.doc.kind)
            .then_some(selected)
    }

    /// What an event of the browser's document does to the state.
    pub fn handle(
        &mut self,
        event: &str,
        args: &[Value],
        source_pending: bool,
        sections: impl FnOnce(&str, &str, Filter) -> Vec<Section>,
    ) -> Outcome {
        let previous = self.selected().map(|selected| selected.0);
        match (event, args.first()) {
            ("query", Some(Value::String(text))) => {
                self.query = text.to_string();
                self.reload(true, source_pending, previous.as_ref(), sections);
            }
            ("filter", Some(tab)) => {
                let Some(tab) = tab.as_int() else {
                    return Outcome::None;
                };
                if !self.select_filter(tab) {
                    return Outcome::None;
                }
                self.reload(false, source_pending, previous.as_ref(), sections);
            }
            ("select", Some(row)) => {
                let Some(row) = row.as_int() else {
                    return Outcome::None;
                };
                if !self.select(row) {
                    return Outcome::None;
                }
            }
            ("insert", _) => {
                let Some(requested) = previous else {
                    return Outcome::None;
                };
                let Some((entry, missing_import)) = self.insertion(&requested, self.selected_row)
                else {
                    return Outcome::None;
                };
                return Outcome::Insert {
                    entry,
                    missing_import,
                };
            }
            ("close", _) => return Outcome::Close,
            _ => return Outcome::None,
        }
        Outcome::Changed
    }

    /// The values `rows`, `order` and `countText` of the document.
    pub fn list_values(&self, dark: bool) -> Vec<(&'static str, Value)> {
        let mut order = vec![];
        let list: Vec<Value> = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| match row {
                Row::Header { title, count, .. } => record(vec![
                    ("id", Value::string(&format!("h{index}"))),
                    ("header", Value::Bool(true)),
                    ("title", Value::string(&title.to_uppercase())),
                    ("count", Value::Int(*count)),
                    (
                        "imported",
                        row.badge().map_or(Value::Null, |b| {
                            badge(dark, &b.text, b.tint, BadgeStyle::SUBTLE)
                        }),
                    ),
                ]),
                Row::Entry { entry, .. } => {
                    order.push(Value::Int(index as i64));
                    let line = EditorEntryRow::for_entry(&entry.doc);
                    record(vec![
                        ("id", Value::string(&format!("e{index}"))),
                        ("header", Value::Bool(false)),
                        (
                            "kind",
                            badge(
                                dark,
                                &line.badge,
                                tint_of_kind(&entry.doc.kind),
                                BadgeStyle::SOLID,
                            ),
                        ),
                        ("name", Value::string(&entry.doc.name)),
                        ("summary", Value::string(&line.summary)),
                        (
                            "trust",
                            line.trust_label().map_or(Value::Null, |text| {
                                badge(
                                    dark,
                                    &text,
                                    tint_of_access(line.access, line.permission.as_deref()),
                                    BadgeStyle::SUBTLE,
                                )
                            }),
                        ),
                    ])
                }
            })
            .collect();
        let count = order.len();
        vec![
            ("rows", Value::list(list)),
            ("order", Value::list(order)),
            ("countText", Value::string(&format!("{count} items"))),
        ]
    }

    /// The values of the rest of the document: the plate, the search, the selection and the page of the selected entry,
    /// which `page` makes of the entry.
    pub fn document_values(
        &self,
        dark: bool,
        page: impl Fn(&BrowserEntry) -> DocPage,
    ) -> Vec<(&'static str, Value)> {
        let selected = self.selected();
        let detail = selected.as_ref().map_or(Value::Null, |(entry, _)| {
            let page = page(entry);
            record(vec![
                ("title", Value::string(&page.title)),
                (
                    "kind",
                    badge(dark, &page.kind.text, page.kind.tint, BadgeStyle::SOLID),
                ),
                (
                    "trust",
                    page.trust.as_ref().map_or(Value::Null, |t| {
                        badge(dark, &t.text, t.tint, BadgeStyle::SUBTLE)
                    }),
                ),
                ("category", Value::string(&page.category)),
                ("signature", Value::string(&page.signature)),
                ("body", Value::string(&page.body)),
                (
                    "parameters",
                    page.parameters
                        .as_ref()
                        .map_or(Value::Null, |runs| spans(dark, runs, 11.0, false)),
                ),
                (
                    "returns",
                    page.returns
                        .as_ref()
                        .map_or(Value::Null, |runs| spans(dark, runs, 11.0, false)),
                ),
                (
                    "example",
                    Value::string(page.example.as_deref().unwrap_or("")),
                ),
                (
                    "snippet",
                    Value::string(page.snippet.as_deref().unwrap_or("")),
                ),
            ])
        });
        vec![
            (
                "plate",
                Value::string(&hex_color(palette::sidebar_background(dark), 1.0)),
            ),
            ("query", Value::string(&self.query)),
            (
                "filters",
                Value::list(FILTER_TABS.iter().map(|tab| Value::string(tab.0)).collect()),
            ),
            ("filter", Value::Int(self.filter_tab().unwrap_or(0) as i64)),
            ("selected", Value::Int(self.selected_row)),
            ("detail", detail),
            (
                "insertTitle",
                Value::string(&insert_title(
                    selected.as_ref().and_then(|s| s.1.as_deref()),
                )),
            ),
            ("insertEnabled", Value::Bool(selected.is_some())),
        ]
    }
}
