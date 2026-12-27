use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

use loom_runtime::controls::{menu::MenuEntry, search, submenu::Entry};
use loom_tools::{Value, protocol::Fields};

pub fn key(text: &str) -> Option<u64> {
    (!text.is_empty()).then(|| {
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        hasher.finish()
    })
}

#[derive(Clone)]
pub struct Row {
    pub data: Value,
    pub title: String,
    searchable: String,
    pub items: Vec<Row>,
    pub late: bool,
}

impl Row {
    fn read(data: &Value) -> Self {
        let title = data.string("title").unwrap_or_default().to_owned();
        Self {
            searchable: search::query(&title).to_lowercase(),
            title,
            items: Self::list(data.field("items")),
            late: data.field("late").is_truthy(),
            data: data.clone(),
        }
    }

    pub fn list(items: &Value) -> Vec<Self> {
        let items = items.as_list().unwrap_or_default();
        let mut rows: Vec<_> = items.iter().map(Self::read).collect();
        rows.dedup_by(|a, b| a.is_separator() && b.is_separator());
        if rows.first().is_some_and(Self::is_separator) {
            rows.remove(0);
        }
        if rows.last().is_some_and(Self::is_separator) {
            rows.pop();
        }
        rows
    }

    fn is(&self, flag: &str) -> bool {
        self.data.field(flag).is_truthy()
    }

    pub fn is_separator(&self) -> bool {
        self.is("separator")
    }

    pub fn is_enabled(&self) -> bool {
        !matches!(self.data.field("enabled"), Value::Bool(false))
    }

    pub fn source(&self) -> Option<u64> {
        key(self.data.string("source").unwrap_or_default())
    }

    pub fn entry(&self) -> Entry {
        Entry {
            id: key(self.data.string("id").unwrap_or_default()),
            source: self.source(),
            title: key(&self.title).unwrap_or(0),
            selectable: !self.is_separator() && !self.is("header"),
            enabled: self.is_enabled(),
            submenu: !self.items.is_empty() || self.late,
            picks_with_submenu: self.is("picks"),
            hovers: self.is("hover"),
        }
    }

    fn key_entry(&self) -> MenuEntry<'_> {
        MenuEntry {
            searchable: &self.searchable,
            equivalent: self.data.string("key").unwrap_or_default(),
            enabled: self.is_enabled(),
            separator: self.is_separator(),
            inert: self.is("header"),
            submenu: !self.items.is_empty() || self.late,
        }
    }
}

pub fn shown(rows: &[Row]) -> Value {
    Value::list(rows.iter().map(|row| row.data.clone()).collect())
}

pub fn entries(rows: &[Row]) -> Vec<Entry> {
    rows.iter().map(Row::entry).collect()
}

pub fn key_entries(rows: &[Row]) -> Vec<MenuEntry<'_>> {
    rows.iter().map(Row::key_entry).collect()
}
