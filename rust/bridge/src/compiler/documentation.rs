use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_compiler::documentation::{
    self as docs, index_sources,
    search::{self, Index, Section},
};
use loom_runtime::session::{Input, packet};

#[derive(Default)]
pub(super) struct Output(pub(super) Vec<u8>);

impl Output {
    pub(super) fn count(&mut self, n: usize) {
        self.0.extend((n as u32).to_le_bytes());
    }

    pub(super) fn text(&mut self, text: &str) {
        self.count(text.len());
        self.0.extend(text.as_bytes());
    }

    pub(super) fn list<T>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        mut put: impl FnMut(&mut Self, T),
    ) {
        let start = self.0.len();
        self.count(0);
        let mut n = 0u32;
        for item in items {
            put(self, item);
            n += 1;
        }
        self.0[start..start + 4].copy_from_slice(&n.to_le_bytes());
    }

    fn inspect(&mut self, index: &Index) {
        self.list(index.headings(), |out, row| out.list(row, Self::text));
        self.list(index.postings(), |out, (word, rarity, weights)| {
            out.text(word);
            out.0.extend(rarity.to_le_bytes());
            out.list(weights, |out, &(section, weight)| {
                out.count(section);
                out.0.extend(weight.to_le_bytes());
            });
        });
        self.list(index.vocabulary(), Self::text);
        self.list(index.spellings(), |out, (raw, word)| {
            out.text(raw);
            out.text(word);
        });
    }

    fn value(input: Input<'_>) -> Option<loom_compiler::Value> {
        let mut budget = loom_compiler::json::BYTE_LIMIT;
        super::fixture_value(input, 8, &mut budget)
    }

    fn section(&mut self, s: Section) {
        for value in [&s.id, &s.title, &s.kind, &s.names, &s.keywords, &s.text] {
            self.text(value);
        }
        self.0.extend(s.prior.to_le_bytes());
    }

    fn run(&mut self, id: u64, input: Input<'_>) -> Option<()> {
        use Input::{Int, List, Text};
        match input {
            List([Text("librariesReference"), List(items)]) => {
                let mut libraries = items.iter().copied().map(Self::value).collect::<Option<Vec<_>>>()?;
                libraries.sort_by(|a, b| {
                    let name = |v| loom_strings::canonical(index_sources::get(v, "name"));
                    name(a).cmp(&name(b))
                });
                self.text(&index_sources::libraries_reference(&libraries));
            }
            List([Text("reference"), Text(prelude), Text(components), List(fields)]) => {
                use docs::reference::{Vocabulary, render};
                let mut groups = fields.iter().map(|field| {
                    let List(values) = *field else { return None };
                    values.iter().map(|v| match *v {
                        Text(s) => Some(s),
                        _ => None,
                    }).collect::<Option<Vec<_>>>()
                });
                let views = groups.next()??;
                let properties = groups.next()??;
                let aliases = groups.next()??.chunks_exact(2).map(|pair| format!("{} → {}", pair[0], pair[1])).collect();
                let vocabulary = Vocabulary {
                    views,
                    properties,
                    aliases,
                    functions: groups.next()??,
                    lambdas: groups.next()??,
                    keywords: groups.next()??,
                    colors: groups.next()??,
                    fonts: groups.next()??,
                    images: groups.next()??,
                    capabilities: groups.next()??,
                };
                self.text(&render(vocabulary, prelude, components, loom_text_tools::is_word_scalar));
            }
            List([Text("tokens"), Text(text)]) => {
                search::scan(text, |word| {
                    self.text(word);
                    self.text(&search::stem(word));
                });
            }
            List([Text("stem"), Text(word)]) => self.text(&search::stem(word)),
            List([Text("symbols"), Text(text)]) => {
                self.list(search::symbols(text), |out, name| out.text(&name))
            }
            List([Text("terms"), Text(text)]) => self.list(search::terms(text), |out, term| {
                out.text(&term.text);
                out.0.extend(term.weight.to_le_bytes());
                out.0.push(u8::from(term.phrase));
            }),
            List([Text("slug"), Text(text)]) => self.text(&index_sources::slug(text)),
            List([Text("names"), Text(text)]) => self.list(docs::names(text), Self::text),
            List([Text("sections"), Text(text)]) => {
                self.list(docs::sections(text), |out, section| {
                    out.count(section.level);
                    out.text(section.heading);
                    out.list(docs::names(section.heading), Self::text);
                    out.list(section.body, Self::text);
                })
            }
            List([Text("languagePages"), List(pages), List(names)]) => {
                let names = names.iter().filter_map(|name| match name {
                    Text(name) => Some(*name),
                    _ => None,
                });
                let pages = pages.iter().filter_map(|page| match page {
                    List([Text(topic), Text(text)]) => Some((*topic, *text)),
                    _ => None,
                });
                self.list(index_sources::language_pages(pages, names), Self::section);
            }
            List([Text("entryText"), entry, Int(limit)]) => self.text(&index_sources::entry_text(
                &Self::value(*entry)?,
                (*limit).try_into().ok()?,
            )),
            List([Text("catalog"), List(entries)]) => {
                let items = entries
                    .iter()
                    .map(|entry| Some(index_sources::catalog_entry(&Self::value(*entry)?)))
                    .collect::<Option<Vec<_>>>()?;
                self.list(items, Self::section);
            }
            List([Text("library"), Text(kind), library]) => {
                self.list(
                    index_sources::library(&Self::value(*library)?, kind),
                    Self::section,
                );
            }
            List([Text("section"), Text(source), Text(query), Int(limit)]) => self.text(
                &docs::section_with_limit(source, query, (*limit).try_into().ok()?)?,
            ),
            List([Text("shorten"), Text(text), Int(limit)]) => {
                self.text(&docs::clip(text, (*limit).try_into().ok()?))
            }
            List([Text("queryWords"), Text(text)]) => self.list(
                docs::lookup::query_words(&text.replace("\r\n", "\n")),
                |out, word| out.text(word),
            ),
            List([Text("descriptions"), List(names), List(pages)]) => {
                let views = names
                    .iter()
                    .filter_map(|name| match name {
                        Text(n) => Some(*n),
                        _ => None,
                    })
                    .collect();
                let sources = pages.iter().filter_map(|p| match p {
                    List([Text(topic), Text(markdown)]) => Some((*topic, *markdown)),
                    _ => None,
                });
                self.list(
                    docs::descriptions(&views, sources),
                    |out, (name, symbol)| {
                        out.text(name);
                        out.text(symbol.topic);
                        out.text(symbol.heading);
                        out.text(&symbol.body);
                        out.0.push(u8::from(symbol.view));
                    },
                )
            }
            List([Text("definitions"), Text(term), List(topics), Int(limit)]) => {
                let sources = topics.iter().filter_map(|row| match row {
                    List([Text(name), Text(body)]) => Some((*name, *body)),
                    _ => None,
                });
                self.list(
                    docs::lookup::definitions(term, sources, (*limit).try_into().ok()?),
                    |out, text| out.text(&text),
                );
            }
            List(
                [
                    Text("grep"),
                    Text(query),
                    List(names),
                    List(rows),
                    Int(limit),
                    Int(max_hits),
                    Int(mode),
                ],
            ) => {
                use docs::lookup::Miss;
                let topics = names
                    .iter()
                    .filter_map(|n| match n {
                        Text(name) => Some(*name),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let sources = rows
                    .iter()
                    .filter_map(|row| match row {
                        List([Text(name), Text(body)]) => Some((*name, *body)),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let miss = match mode {
                    0 => Miss::Silent,
                    1 => Miss::Explain,
                    _ => Miss::Only,
                };
                self.text(&docs::lookup::grep(
                    query,
                    &topics,
                    &sources,
                    (*limit).try_into().ok()?,
                    (*max_hits).try_into().ok()?,
                    miss,
                )?);
            }
            List([Text("clip"), Text(text), Int(limit)]) => {
                self.text(&index_sources::clipped(text, (*limit).try_into().ok()?))
            }
            List([Text("pages"), Text(text), Int(limit)]) => self
                .list(docs::pages(text, (*limit).try_into().ok()?), |out, page| {
                    out.text(&page)
                }),
            List([Text("chunks"), Text(text), Int(limit)]) => self.list(
                index_sources::chunks(text, (*limit).try_into().ok()?),
                |out, page| out.text(&page),
            ),
            List(
                [
                    Text("markdown"),
                    Text(text),
                    Text(base),
                    Text(topic),
                    Text(kind),
                    Int(limit),
                    Input::Double(prior),
                ],
            ) => {
                self.list(
                    index_sources::markdown(
                        text,
                        base,
                        topic,
                        kind,
                        (*limit).try_into().ok()?,
                        *prior,
                    ),
                    Self::section,
                );
            }
            List([Text("inspect")]) => self.inspect(&*find::<Index>(id)?),
            List([Text("expand"), Text(word)]) => self.list(
                find::<Index>(id)?.expansions(word),
                |out, (word, weight)| {
                    out.text(word);
                    out.0.extend(weight.to_le_bytes());
                },
            ),
            List([Text("size"), Int(bytes)]) => self.text(&search::size(*bytes)),
            List([Text("excerpt"), Text(text), List(words), Int(width)]) => {
                let matched = words.iter().filter_map(|word| match word {
                    Text(text) => Some(*text),
                    _ => None,
                }).collect();
                self.text(&search::excerpt(text, &matched, (*width).try_into().ok()?));
            }
            List([Text("page"), Text(text), Text(id), Text(title), Int(part), Int(limit)]) => {
                let (body, next) = search::page(text, id, title, (*part).try_into().ok()?, (*limit).try_into().ok()?);
                self.text(&body);
                self.count(next);
            }
            List([Text("contents"), Text(text), Text(title), Int(part), Int(limit)]) => {
                let (body, next) = search::contents(text, title, (*part).try_into().ok()?, (*limit).try_into().ok()?);
                self.text(&body);
                self.count(next);
            }
            List([Text("preview"), Int(position), Int(used), Int(budget), Input::Bool(shown)]) => {
                let index = find::<Index>(id)?;
                let section = index.sections.get(usize::try_from(*position).ok()?)?;
                if let Some((text, more)) = search::preview(section, (*used).try_into().ok()?, (*budget).try_into().ok()?, *shown) {
                    self.text(&text);
                    if more {
                        self.text(&section.id);
                    }
                }
            }
            List([Text(command @ ("rank" | "search")), Text(query), kinds, Int(limit)]) => {
                let index = find::<Index>(id)?;
                let hits = index.rank_where(query, (*limit).try_into().ok()?, |kind| match kinds {
                    Input::Null => true,
                    List(names) => names
                        .iter()
                        .any(|n| matches!(n, Text(name) if *name == kind)),
                    _ => false,
                });
                if *command == "search" {
                    let summary = search::summary(query, &hits)?;
                    self.text(&summary.prefix);
                    self.text(&summary.suffix);
                    self.list(summary.previews, Self::count);
                    return Some(());
                }
                self.list(hits, |out, hit| {
                    out.count(hit.position);
                    out.0.extend(hit.score.to_le_bytes());
                    out.list(hit.parts, |out, n| out.0.extend(n.to_le_bytes()));
                    out.list(hit.matched, Self::text);
                });
            }
            _ => return None,
        }
        Some(())
    }
}

pub(crate) fn query(id: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let mut output = Output::default();
        packet::page(input, |value| output.run(id, value))??;
        Some(output.0)
    })
}

pub(crate) fn index(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    use Input::{Double, List, Text};
    keep(
        |index: &Index| index.sections.len(),
        || {
            let sections = packet::page(input, |value| {
                let List(rows) = value else { return None };
                rows.iter()
                    .map(|row| {
                        let List(
                            [
                                Text(id),
                                Text(title),
                                Text(kind),
                                Text(names),
                                Text(keywords),
                                Text(text),
                                Double(prior),
                            ],
                        ) = *row
                        else {
                            return None;
                        };
                        Some(Section {
                            id: (*id).into(),
                            title: (*title).into(),
                            kind: (*kind).into(),
                            names: (*names).into(),
                            keywords: (*keywords).into(),
                            text: (*text).into(),
                            prior: *prior,
                        })
                    })
                    .collect::<Option<Vec<_>>>()
            })??;
            Some(Index::new(sections))
        },
    )
}
