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

    fn run(&mut self, id: u64, input: Input<'_>) -> Option<()> {
        use Input::{Int, List, Text};
        match input {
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
            List([Text("secondary")]) => {
                self.list(docs::lookup::SECONDARY.iter().copied(), Self::text)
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
                    |out, s| {
                        for value in [&s.id, &s.title, &s.kind, &s.names, &s.keywords, &s.text] {
                            out.text(value);
                        }
                        out.0.extend(s.prior.to_le_bytes());
                    },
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
            List([Text("rank"), Text(query), kinds, Int(limit)]) => {
                let index = find::<Index>(id)?;
                let hits = index.rank_where(query, (*limit).try_into().ok()?, |kind| match kinds {
                    Input::Null => true,
                    List(names) => names
                        .iter()
                        .any(|n| matches!(n, Text(name) if *name == kind)),
                    _ => false,
                });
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
