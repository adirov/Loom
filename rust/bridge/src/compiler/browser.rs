use super::documentation::Output;
use crate::{LoomBridgeAnswer, bytes, find, keep};
use Input::{Int, List, Text};
use loom_runtime::session::{Input, packet};
use std::collections::{BTreeMap, HashSet};

struct Entry {
    index: usize,
    access: i64,
    fields: Vec<String>,
}

fn folded(text: &str) -> String {
    loom_strings::canonical(text).to_lowercase()
}

impl Entry {
    fn read(index: usize, item: Input<'_>) -> Option<Self> {
        let List([Int(access), fields @ ..]) = item else {
            return None;
        };
        let fields = fields
            .iter()
            .map(|input| match input {
                Text(text) => Some(folded(text)),
                _ => None,
            })
            .collect::<Option<_>>()?;
        Some(Self {
            index,
            access: *access,
            fields,
        })
    }
    fn matches(&self, search: &str, trust: i64) -> bool {
        self.access <= trust
            && (search.is_empty() || self.fields.iter().any(|s| s.contains(search)))
    }
}

struct Group {
    category: &'static str,
    title: String,
    library: Option<String>,
    rank: i64,
    rows: Vec<Entry>,
}

impl Group {
    fn section(
        category: &'static str,
        title: &str,
        rows: &[Input<'_>],
        offset: usize,
    ) -> Option<Self> {
        let rows = rows
            .iter()
            .enumerate()
            .map(|(i, r)| Entry::read(i + offset, *r))
            .collect::<Option<_>>()?;
        Some(Self {
            category,
            title: title.to_owned(),
            library: None,
            rank: 0,
            rows,
        })
    }
}

struct Browser {
    groups: Vec<Group>,
    total: usize,
}

impl Browser {
    fn new(input: Input<'_>) -> Option<Self> {
        let List(
            [
                List(language),
                List(points),
                List(libraries),
                List(prelude),
                List(standard),
                List(timers),
                List(views),
                List(modifiers),
            ],
        ) = input
        else {
            return None;
        };
        let mut groups = vec![
            Group::section("all", "Language", language, 0)?,
            Group::section(
                "libraries",
                "Plugin Extension Points",
                points,
                language.len(),
            )?,
        ];
        let mut total = language.len() + points.len();
        for &lib in *libraries {
            let List([Text(name), Int(rank), List(entries)]) = lib else {
                return None;
            };
            let mut sections = BTreeMap::new();
            for &entry in *entries {
                let List([_, _, _, Text(category), ..]) = entry else {
                    return None;
                };
                let key = (*category == *name, *category);
                let group = sections.entry(key).or_insert_with(|| Group {
                    category: "libraries",
                    title: (*category).into(),
                    library: Some((*name).into()),
                    rank: *rank,
                    rows: Vec::new(),
                });
                group.rows.push(Entry::read(total, entry)?);
                total += 1;
            }
            groups.extend(sections.into_values());
        }
        for (filter, title, entries) in [
            ("prelude", "Prelude Components", prelude),
            ("stdlib", "Standard Library", standard),
            ("timers", "Timers", timers),
            ("views", "Views", views),
            ("modifiers", "Modifiers", modifiers),
        ] {
            groups.push(Group::section(filter, title, entries, total)?);
            total += entries.len();
        }
        Some(Self { groups, total })
    }

    fn sections(&self, input: Input<'_>) -> Option<Vec<u8>> {
        let List(
            [
                Int(trust),
                Text(filter),
                Text(query),
                List(imports),
                List(document),
                List(modules),
            ],
        ) = input
        else {
            return None;
        };
        let query = folded(query.trim());
        let imports: HashSet<_> = imports
            .iter()
            .filter_map(|value| match value {
                Text(name) => Some(loom_strings::canonical(name)),
                _ => None,
            })
            .collect();
        let imported = |g: &Group| {
            g.library
                .as_ref()
                .is_some_and(|name| imports.contains(&loom_strings::canonical(name)))
        };
        let mut selected = Vec::new();
        let mut collect = |g: &Group| {
            let access = if g.library.is_some() || g.category == "libraries" {
                *trust
            } else {
                i64::MAX
            };
            let items: Vec<_> = g
                .rows
                .iter()
                .filter(|entry| entry.matches(&query, access))
                .map(|entry| entry.index)
                .collect();
            if !items.is_empty() {
                selected.push((g.title.clone(), g.library.clone(), imported(g), items));
            }
        };
        if *filter == "all" {
            collect(&Group::section(
                "all",
                "This Document",
                document,
                self.total,
            )?);
            collect(&Group::section(
                "all",
                "Imported Modules",
                modules,
                self.total + document.len(),
            )?);
        }
        let mut libraries: Vec<_> = self
            .groups
            .iter()
            .filter(|group| group.library.is_some())
            .collect();
        libraries.sort_by_key(|group| (!imported(group), group.rank, group.library.as_deref()));
        let mut libs = libraries.into_iter();
        for group in &self.groups {
            if *filter != "all" && *filter != group.category {
                continue;
            }
            collect(if group.library.is_some() {
                libs.next()?
            } else {
                group
            });
        }
        let mut out = Output::default();
        out.list(selected, |out, (title, library, imported, items)| {
            out.text(&title);
            out.optional(library.as_deref());
            out.0.push(u8::from(imported));
            out.list(items, Output::count);
        });
        Some(out.0)
    }
}

pub(crate) fn browser(id: u64, input: &[u8]) -> LoomBridgeAnswer {
    if id == 0 {
        keep(|_| 0, || packet::page(input, Browser::new)?)
    } else {
        bytes(|| packet::page(input, |data| find::<Browser>(id)?.sections(data))?)
    }
}
