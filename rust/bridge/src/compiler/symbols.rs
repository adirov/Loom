use super::documentation::Output;
use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_compiler::language::{cursor, entries};
use loom_compiler::language::{
    entries::Parameter,
    physics,
    symbols::{self, Local, Symbols},
    units::Units,
};
use loom_runtime::session::{Input, packet};
use std::{ops::Range, sync::Mutex};

pub(crate) struct Document {
    pub units: Units,
    pub symbols: Symbols,
}

pub(crate) fn scan(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    keep(
        |_| 0,
        || {
            let source = str::from_utf8(input).ok()?;
            let units = Units::new(source);
            let symbols = Symbols::new(source, &units);
            Some(Mutex::new(Document { units, symbols }))
        },
    )
}

impl Output {
    fn range(&mut self, range: &Range<usize>) {
        self.count(range.start);
        self.count(range.len());
    }

    fn optional(&mut self, value: Option<&str>) {
        self.0.push(u8::from(value.is_some()));
        if let Some(value) = value {
            self.text(value);
        }
    }

    fn parameter(&mut self, parameter: &Parameter) {
        self.text(&parameter.name);
        self.optional(parameter.ty.as_deref());
        self.optional(parameter.default.as_deref());
        self.0.push(u8::from(parameter.is_optional));
        self.optional(parameter.summary.as_deref());
    }

    fn local(&mut self, local: &Local) {
        self.text(&local.name);
        self.optional(local.ty.as_deref());
        self.range(&local.range);
        self.range(&local.scope);
    }

    fn fields(&mut self, fields: &[(String, String)]) {
        self.list(fields, |out, (name, ty)| {
            out.text(name);
            out.text(ty);
        });
    }

    fn declarations(&mut self, symbols: &Symbols) {
        self.list(&symbols.libraries, |out, name| out.text(name));
        self.list(&symbols.aliases, |out, (name, path)| {
            out.text(name);
            out.text(path);
        });
        self.list(&symbols.states, |out, s| {
            out.text(&s.name);
            out.optional(s.ty.as_deref());
            out.optional(s.call.as_deref());
            out.range(&s.range);
        });
        self.list(&symbols.functions, |out, f| {
            out.text(&f.name);
            out.list(&f.parameters, Self::parameter);
            out.optional(f.returns.as_deref());
            out.0.push(u8::from(f.is_async));
            out.range(&f.range);
        });
        self.list(&symbols.components, |out, c| {
            out.text(&c.name);
            out.list(&c.parameters, Self::parameter);
            out.range(&c.range);
        });
        self.list(&symbols.handlers, |out, h| {
            out.text(&h.name);
            out.list(&h.parameters, |out, p| out.text(p));
            out.range(&h.range);
        });
        self.list(&symbols.types, |out, (name, fields)| {
            out.text(name);
            out.fields(fields);
            out.range(&symbols.type_ranges[name]);
        });
        self.list(&symbols.enums, |out, (name, cases)| {
            out.text(name);
            out.list(cases, |out, p| out.text(p));
            out.range(&symbols.enum_ranges[name]);
        });
        self.list(&symbols.locals, Self::local);
    }
}

pub(crate) fn query(id: u64, input: &[u8]) -> LoomBridgeAnswer {
    use Input::{Bool, Int, List, Text};
    bytes(|| {
        packet::page(input, |input| {
            let mut out = Output::default();
            if id == 0 {
                match input {
                    List([Text("prelude"), Text(source), Text(host), Text(docs)]) => {
                        let units = Units::new(source);
                        out.list(
                            entries::prelude_locations(source, host, docs),
                            |out, (entry, range)| {
                                out.text(&entry.name);
                                out.text(&entry.signature);
                                out.list(&entry.parameters, Output::parameter);
                                out.text(&entry.summary);
                                out.text(&entry.detail);
                                out.optional(entry.example.as_deref());
                                out.optional(entry.insert.as_deref());
                                out.range(&range);
                                let snippet = units.text(range);
                                let lines = loom_compiler::documentation::lines(&snippet)
                                    .take(13)
                                    .collect::<Vec<_>>();
                                if lines.len() > 12 {
                                    out.text(&format!("{}\n    …", lines[..12].join("\n")));
                                } else {
                                    out.text(&snippet);
                                }
                            },
                        );
                    }
                    List([Text("cells"), Text(line)]) => {
                        out.list(entries::cells(line), |out, s| out.text(&s))
                    }
                    List([Text("table"), Text(source)]) => {
                        out.list(entries::table(source), |out, (name, body)| {
                            out.text(&name);
                            out.text(&body);
                        })
                    }
                    List([Text(command), Text(source), Int(offset)]) => {
                        let units = Units::new(source);
                        let at = usize::try_from(*offset).ok()?.min(units.len());
                        match *command {
                            "context" => out.0.push(match cursor::context(&units, at) {
                                cursor::Context::Code => 0,
                                cursor::Context::Text(_) => 1,
                                cursor::Context::Comment => 2,
                            }),
                            "string" => out.count(cursor::string_start(&units, at)),
                            "receiver" => out.text(&cursor::receiver_call(&units, at)?),
                            "call" | "outer" | "signature" => {
                                let call = if *command == "signature" {
                                    cursor::signature_call(&units, at)
                                } else {
                                    cursor::enclosing_call(&units, at, *command == "outer")
                                }?;
                                out.text(&call.callee);
                                out.count(call.start);
                                out.0.push(call.is_modifier.into());
                                out.count(call.argument);
                                out.optional(call.label.as_deref());
                            }
                            _ => return None,
                        }
                    }
                    List([Text("labels"), Text(call)]) => {
                        out.list(physics::labels(call).iter().copied(), Output::text)
                    }
                    List([Text("parameters"), Text(call)]) => {
                        out.list(&physics::parameters(call), Output::parameter)
                    }
                    List([Text("field"), Text(call), Text(label)]) => {
                        let doc = physics::label(call, label)?;
                        out.text(&doc.signature);
                        out.text(&doc.summary);
                        out.0.push(u8::from(physics::game_label(call, label)));
                    }
                    List([Text("kind"), Text(call), Text(label), Text(name)]) => {
                        let doc = physics::kind(call, Some(label), name)?;
                        out.text(&doc.summary);
                    }
                    _ => return None,
                }
            } else {
                let held = find::<Mutex<Document>>(id)?;
                let doc = held.lock().ok()?;
                let Document { symbols, units, .. } = &*doc;
                let List([Text(command), Int(offset), rest @ ..]) = input else {
                    return None;
                };
                let at = usize::try_from(*offset).ok()?.min(units.len());
                match (*command, rest) {
                    ("declarations", []) => out.declarations(symbols),
                    ("scope", []) => out.0.push(symbols.scope(at, units) as u8),
                    ("await", [Bool(dotted)]) => out
                        .0
                        .push(symbols.is_after_await(at, *dotted, units).into()),
                    ("locals", []) => out.list(symbols.locals_at(at), Output::local),
                    ("documented", [Text(name)]) => out.local(symbols.documented_local(name, at)?),
                    ("value", [Text(name)]) => out.0.push(symbols.has_value(name, at).into()),
                    ("type", [Text(name)]) => out.text(symbols.variable_type(name, at)?),
                    ("fields", [Text(name)]) => out.fields(symbols.record_fields(name)?),
                    ("enum", []) => out.text(symbols.expected_enum(at, units)?),
                    ("comparison", []) => out.0.push(symbols::is_comparison(at, units).into()),
                    _ => return None,
                }
            }
            Some(out.0)
        })?
    })
}
