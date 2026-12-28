use super::*;
use std::string::String as Text;

fn parts(body: &str) -> Vec<&str> {
    let mut depth = 0;
    let mut start = 0;
    let mut parts = Vec::new();
    for (i, b) in body.bytes().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&body[start..i]);
                start = i + 1;
            }
            _ => (),
        }
    }
    if start < body.len() {
        parts.push(&body[start..])
    }
    parts
}
fn unhex(tail: &str) -> Text {
    let bytes = (0..tail.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&tail[i..i + 2], 16).unwrap())
        .collect();
    Text::from_utf8(bytes).unwrap()
}
fn decode(input: &str, arena: &mut Arena) -> Value {
    let (tag, tail) = input.split_at(1);
    match tag {
        "i" => Int(tail.parse().unwrap()),
        "d" => Double(f64::from_bits(u64::from_str_radix(tail, 16).unwrap())),
        "s" => arena.string(unhex(tail)).unwrap(),
        "[" => {
            let text = tail.strip_suffix(']').unwrap();
            let values: Vec<_> = parts(text)
                .into_iter()
                .filter(|s| !s.is_empty())
                .map(|item| decode(item, arena))
                .collect();
            arena.list(&values).unwrap()
        }
        "r" => {
            let body = tail.strip_prefix('[').unwrap().strip_suffix(']').unwrap();
            let fields = parts(body);
            let mut keys = Vec::new();
            let mut values = Vec::new();
            for pair in fields.chunks_exact(2) {
                let String(id) = decode(pair[0], arena) else {
                    panic!()
                };
                keys.push(id);
                values.push(decode(pair[1], arena));
            }
            let c = Constants::default();
            let v = Values {
                constants: &c,
                arena,
            };
            if keys.iter().any(|&key| !v.string(key).unwrap().is_ascii()) {
                arena.record_ordered(&c, &keys, &values).unwrap()
            } else {
                arena.record(&c, &keys, &values).unwrap()
            }
        }
        "t" => Bool(true),
        "f" => Bool(false),
        "n" => Null,
        _ => panic!("invalid input {input}"),
    }
}
fn encode(value: Value, v: Values<'_>) -> Text {
    match value {
        Int(i) => format!("i{i}"),
        Double(d) => format!("d{:x}", d.to_bits()),
        Bool(b) => if b { "t" } else { "f" }.into(),
        Null => "n".into(),
        String(id) => {
            use std::fmt::Write;
            let s = v.string(id).unwrap();
            let mut out = Text::with_capacity(1 + 2 * s.len());
            out.push('s');
            for b in s.bytes() {
                write!(out, "{b:02x}").unwrap()
            }
            out
        }
        List(range) => format!(
            "[{}]",
            v.list(range)
                .unwrap()
                .iter()
                .map(|&x| encode(x, v))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Record(id) => {
            let (keys, items) = v.record(id).unwrap();
            let fields = keys
                .iter()
                .zip(items)
                .flat_map(|(&k, &x)| [encode(String(k), v), encode(x, v)])
                .collect::<Vec<_>>();
            format!("r[{}]", fields.join(","))
        }
        _ => panic!("unsupported result {value:?}"),
    }
}
fn clusters(s: &str) -> Vec<super::graphemes::Cluster> {
    s.split(',')
        .filter(|c| !c.is_empty())
        .map(|c| {
            let mut parts = c.split('.');
            super::graphemes::Cluster {
                end: parts.next().unwrap().parse().unwrap(),
                spelling: parts.next().unwrap().parse().unwrap(),
                whitespace: parts.next().unwrap() == "1",
            }
        })
        .collect()
}
fn recorded_runs(c: &Constants<'_>, a: &mut Arena, items: Value) -> Result<Value> {
    let List(range) = items else {
        return Err(Error::InvalidReference);
    };
    let mut text = Text::new();
    let mut runs = Vec::new();
    let mut location = 0;
    for i in 0..range.count as usize {
        let v = Values {
            constants: c,
            arena: a,
        };
        let Record(id) = v.list(range)?[i] else {
            return Err(Error::InvalidReference);
        };
        let (keys, values) = v.record(id)?;
        let mut names = Vec::new();
        let mut fields = Vec::new();
        let mut length = 0;
        for (&key, &value) in keys.iter().zip(values) {
            if v.string(key)? == "text" {
                let String(id) = value else {
                    return Err(Error::InvalidReference);
                };
                let piece = v.string(id)?;
                text.push_str(piece);
                length = piece.encode_utf16().count() as u32;
            } else {
                names.push(key);
                fields.push(value);
            }
        }
        let attributes = if fields.is_empty() {
            Null
        } else {
            a.record_ordered(c, &names, &fields)?
        };
        let attribute_bytes = spans::rich::attribute_bytes(
            Values {
                constants: c,
                arena: a,
            },
            attributes,
        )?;
        runs.push(crate::span_storage::SpanRun {
            location,
            length,
            attributes,
            attribute_bytes,
        });
        location += length;
    }
    let String(id) = a.string(text)? else {
        return Err(Error::InvalidReference);
    };
    a.store_spans(c, id, &runs, runs.is_empty())
}

struct Replay(Option<batch::Reply>);
impl batch::Host for Replay {
    fn provides_localization(&self) -> bool {
        true
    }
    fn observes_seeds(&self) -> bool {
        false
    }
    fn resolve(
        &mut self,
        _: &Constants<'_>,
        _: &mut Arena,
        requests: &[batch::Request<'_>],
        answers: &mut Vec<batch::Reply>,
    ) -> Result<()> {
        assert_eq!(requests.len(), 1);
        answers.push(self.0.take().ok_or(Error::InvalidReference)?);
        Ok(())
    }
}
fn replay(
    c: &Constants<'_>,
    arena: &mut Arena,
    opcode: u8,
    args: &[Value],
    reply: batch::Reply,
) -> Result<Value> {
    let mut output = Vec::new();
    batch::evaluate(
        c,
        arena,
        &[batch::Request {
            opcode,
            arguments: args,
        }],
        &mut Replay(Some(reply)),
        &mut output,
    )?;
    Ok(output[0])
}
fn near(actual: &str, expected: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<u64>> {
        text.split(['[', ',', ']'])
            .filter(|part| !part.is_empty())
            .map(|part| u64::from_str_radix(part.strip_prefix('d')?, 16).ok())
            .collect()
    };
    numbers(actual)
        .zip(numbers(expected))
        .is_some_and(|(a, b)| {
            a.len() == b.len() && a.iter().zip(&b).all(|(&a, &b)| a.abs_diff(b) <= 8)
        })
}
fn compare(corpus: &str, overrides: &str) {
    let mut variants = overrides
        .lines()
        .map(|row| {
            let (index, line) = row.split_once('\t').unwrap();
            (index.parse::<usize>().unwrap(), line)
        })
        .peekable();
    assert!(!corpus.is_empty());
    let constants = Constants::default();
    let mut mismatch = 0;
    for (i, line) in corpus.lines().enumerate() {
        let mut arena = Arena::default();
        let (input, mut expected) = line.rsplit_once('\t').unwrap();
        if let Some((_, native)) = variants.next_if(|(n, _)| *n == i + 1) {
            let (source, result) = native.rsplit_once('\t').unwrap();
            assert_eq!(input, source);
            expected = result;
        }
        let mut fields = input.split('\t');
        let op = fields.next().unwrap().parse().unwrap();
        let oversized = if matches!(op, 2 | 3 | 24) {
            fields
                .clone()
                .next()
                .and_then(|arg| arg.strip_prefix('s'))
                .filter(|s| s.len() > 2 * STRING_BYTES)
        } else {
            None
        };
        let args: Vec<_> = if oversized.is_some() {
            Vec::new()
        } else {
            fields.map(|arg| decode(arg, &mut arena)).collect()
        };
        let mut facts = expected.split('|');
        let expected = facts.next().unwrap();
        let result = if let Some(large) = oversized {
            text::transform(op, &unhex(large)).and_then(|out| arena.string(out.into_owned()))
        } else if op == 215 {
            let String(id) = args[0] else { panic!() };
            let source = Values {
                constants: &constants,
                arena: &arena,
            }
            .string(id)
            .unwrap();
            use numeric::FloatSyntax::*;
            let answers = [Darwin, Linux, Windows].map(|syntax| {
                numeric::parse_with_syntax(source, syntax).map_or(Null, |d| Double(d.abs()))
            });
            arena.list(&answers)
        } else if op == 214 {
            let mut inputs = args[2..].to_vec();
            if args[1] == Bool(true) {
                for arg in &mut inputs {
                    *arg = spans::rich::parse(&constants, &mut arena, *arg).unwrap();
                }
            }
            let v = Values {
                constants: &constants,
                arena: &arena,
            };
            let charge = |arg: Value| {
                let Int(function) = arg else { panic!() };
                Int(cost(v, function.try_into().unwrap(), &inputs).unwrap() as i64)
            };
            if let List(range) = args[0] {
                let charges: Vec<_> = v.list(range).unwrap().iter().copied().map(charge).collect();
                arena.list(&charges)
            } else {
                Ok(charge(args[0]))
            }
        } else if op == 213 {
            color::canonical(&constants, &mut arena, args[0], false)
        } else if op == 212 {
            let String(id) = args[0] else { panic!() };
            match spans::emphasis::parse(&constants, &mut arena, id) {
                Ok(Spans(id)) => spans::rich::as_list(&constants, &mut arena, id),
                result => result,
            }
        } else if op == 210 {
            let v = Values {
                constants: &constants,
                arena: &arena,
            };
            let text = spans::rich::plain_text(v, args[0]).unwrap().into_owned();
            let units = spans::rich::plain_utf16_count(v, args[0]).unwrap();
            let [emoji, spoiler, underline] = spans::rich::flags(v, args[0]).unwrap();
            let output = arena.string(text).unwrap();
            arena.list(&[
                output,
                Int(units as i64),
                Bool(emoji),
                Bool(spoiler),
                Bool(underline),
            ])
        } else if op == 209 {
            let ends: Vec<u32> = facts
                .next()
                .unwrap()
                .split(',')
                .map(|n| n.parse().unwrap())
                .collect();
            let Spans(id) =
                spans::rich::parse_with_headers(&constants, &mut arena, args[0], &[&ends]).unwrap()
            else {
                panic!()
            };
            spans::rich::as_list(&constants, &mut arena, id)
        } else if op == 208 {
            let facts: Vec<_> = facts.map(|f| decode(f, &mut arena)).collect();
            let v = Values {
                constants: &constants,
                arena: &arena,
            };
            let input = v.double(args[1]).unwrap();
            format_host::temperature(&constants, &mut arena, input, &facts)
        } else if op == 207 {
            let name = Values {
                constants: &constants,
                arena: &arena,
            }
            .text(args[0])
            .unwrap();
            if facts.next() == Some("S") {
                let facts: Vec<_> = facts.map(|f| decode(f, &mut arena)).collect();
                standard::resolve(&constants, &mut arena, &name, &args[1..], &facts)
            } else {
                standard::call(&constants, &mut arena, &name, &args[1..])
            }
        } else if op == 206 {
            struct Recorded(Vec<Value>);
            impl spans::markdown::Provider for Recorded {
                fn parse(
                    &mut self,
                    c: &Constants<'_>,
                    a: &mut Arena,
                    inputs: &[Value],
                    mode: &str,
                    link_weight: &str,
                ) -> Result<Vec<Value>> {
                    if inputs.len() != self.0.len() {
                        return Err(Error::InvalidReference);
                    }
                    self.0
                        .iter()
                        .map(|&item| {
                            if !matches!(item, Record(_)) {
                                return recorded_runs(c, a, item);
                            }
                            let v = Values {
                                constants: c,
                                arena: a,
                            };
                            let String(text) = v.lookup(item, "string")? else {
                                panic!()
                            };
                            let List(b) = v.lookup(item, "bold")? else {
                                panic!()
                            };
                            let List(l) = v.lookup(item, "links")? else {
                                panic!()
                            };
                            let fields = |&r: &Value| match r {
                                List(r) => v.list(r).unwrap(),
                                _ => panic!(),
                            };
                            let range = |xs: &[Value]| {
                                let i = v.integer(xs[0]).unwrap() as usize;
                                i..i + v.integer(xs[1]).unwrap() as usize
                            };
                            let bold: Vec<_> = v.list(b)?.iter().map(fields).map(range).collect();
                            let links: Vec<_> = v
                                .list(l)?
                                .iter()
                                .map(fields)
                                .map(|xs| {
                                    let String(id) = xs[2] else { panic!() };
                                    (range(xs), id)
                                })
                                .collect();
                            spans::markdown::inline(
                                c,
                                a,
                                spans::markdown::Inline {
                                    text,
                                    bold: &bold,
                                    links: &links,
                                },
                                mode,
                                link_weight,
                            )
                        })
                        .collect()
                }
            }
            let List(r) = decode(facts.next().unwrap(), &mut arena) else {
                panic!()
            };
            let v = Values {
                constants: &constants,
                arena: &arena,
            };
            let mut provider = Recorded(v.list(r).unwrap().to_vec());
            let mode = v.text(args[1]).unwrap();
            let weight = v.text(args[3]).unwrap();
            let ink = color::canonical(&constants, &mut arena, args[2], true).unwrap();
            let mark = arena.mark();
            let recorded = spans::markdown::compose_with(
                &constants,
                &mut arena,
                args[0],
                &mode,
                ink,
                &weight,
                &mut provider,
            );
            let recorded = match recorded {
                Ok(Spans(id)) => spans::rich::as_list(&constants, &mut arena, id),
                answer => answer,
            };
            {
                let v = Values {
                    constants: &constants,
                    arena: &arena,
                };
                assert_eq!(
                    encode(recorded.unwrap(), v),
                    expected,
                    "Swift marker replay {}",
                    i + 1
                );
                arena.rewind(mark);
                match spans::markdown::compose(&constants, &mut arena, args[0], &mode, ink, &weight)
                {
                    Ok(Spans(id)) => spans::rich::as_list(&constants, &mut arena, id),
                    answer => answer,
                }
            }
        } else if facts.clone().next() == Some("F") {
            facts.next();
            let primitive: Vec<_> = facts.map(|f| decode(f, &mut arena)).collect();
            replay(
                &constants,
                &mut arena,
                op,
                &args,
                batch::Reply::Format(primitive),
            )
        } else if matches!(op, 204 | 205 | 211) || facts.clone().next() == Some("C") {
            let forms = if facts.next() == Some("C") {
                let values: Vec<_> = facts.map(|item| decode(item, &mut arena)).collect();
                let v = Values {
                    constants: &constants,
                    arena: &arena,
                };
                canonical::Forms::new(
                    values
                        .chunks_exact(2)
                        .map(|p| (v.text(p[0]).unwrap(), v.text(p[1]).unwrap())),
                )
                .unwrap()
            } else {
                canonical::Forms::default()
            };
            if op == 211 {
                let List(r) = args[0] else { panic!() };
                let v = Values {
                    constants: &constants,
                    arena: &arena,
                };
                let source: Vec<_> = v.list(r).unwrap().to_vec();
                let items: Vec<_> = source
                    .into_iter()
                    .map(|value| spans::rich::parse(&constants, &mut arena, value).unwrap())
                    .collect();
                let list = arena.list(&items).unwrap();
                let List(result) =
                    collection::with_forms(&constants, &mut arena, 41, &[list], &forms).unwrap()
                else {
                    panic!()
                };
                let v = Values {
                    constants: &constants,
                    arena: &arena,
                };
                let output: Vec<_> = v
                    .list(result)
                    .unwrap()
                    .to_vec()
                    .into_iter()
                    .map(|value| {
                        let Spans(id) = value else { panic!() };
                        spans::rich::as_list(&constants, &mut arena, id).unwrap()
                    })
                    .collect();
                arena.list(&output)
            } else if matches!(op, 204 | 205) {
                let List(r) = args[0] else { panic!() };
                let v = Values {
                    constants: &constants,
                    arena: &arena,
                };
                let keys: Vec<_> = v
                    .list(r)
                    .unwrap()
                    .iter()
                    .map(|&item| v.lookup(item, "k").unwrap())
                    .collect();
                let mark = arena.mark();
                let native = collection::finish_each(
                    &constants,
                    &mut arena,
                    if op == 204 { 3 } else { 12 },
                    args[0],
                    &keys,
                )
                .unwrap();
                assert_eq!(
                    encode(
                        native,
                        Values {
                            constants: &constants,
                            arena: &arena
                        }
                    ),
                    expected
                );
                arena.rewind(mark);
                collection::finish_each_with_forms(
                    &constants,
                    &mut arena,
                    if op == 204 { 3 } else { 12 },
                    args[0],
                    &keys,
                    &forms,
                )
            } else {
                let mark = arena.mark();
                let native = call(&constants, &mut arena, op, &args).unwrap();
                assert_eq!(
                    encode(
                        native,
                        Values {
                            constants: &constants,
                            arena: &arena
                        }
                    ),
                    expected
                );
                arena.rewind(mark);
                batch::finish(
                    &constants,
                    &mut arena,
                    batch::Request {
                        opcode: op,
                        arguments: &args,
                    },
                    batch::Reply::Canonical(forms),
                )
            }
        } else if matches!(op, 202 | 203) {
            let Spans(id) = spans::rich::parse(&constants, &mut arena, args[0]).unwrap() else {
                panic!()
            };
            if op == 202 {
                let (Int(start), Int(length)) = (args[1], args[2]) else {
                    panic!()
                };
                let data = facts.next().unwrap();
                let enclosing = if data == "R" {
                    let first = facts.next().unwrap().parse().unwrap();
                    let last = facts.next().unwrap().parse().unwrap();
                    first..last
                } else {
                    let ends: Vec<u32> = data
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(|i| i.parse().unwrap())
                        .collect();
                    let first = ends
                        .iter()
                        .copied()
                        .take_while(|&n| i64::from(n) <= start)
                        .last()
                        .unwrap_or(0);
                    let last = ends
                        .iter()
                        .copied()
                        .find(|&n| i64::from(n) >= start.saturating_add(length))
                        .unwrap_or(0);
                    first..last
                };
                match spans::ranges::slice(
                    &constants,
                    &mut arena,
                    id,
                    start,
                    length,
                    Some(enclosing),
                ) {
                    Ok(Spans(id)) => spans::rich::as_list(&constants, &mut arena, id),
                    result => result,
                }
            } else {
                use spans::ranges::Attribute::*;
                let mut groups = Vec::new();
                for attr in [Link, Emoji, Image, Quote, Spoiler] {
                    let v = Values {
                        constants: &constants,
                        arena: &arena,
                    };
                    let mut group = Vec::new();
                    for r in spans::ranges::regions(v, id, attr).unwrap() {
                        let val = if attr == Quote {
                            Values {
                                constants: &constants,
                                arena: &arena,
                            }
                            .lookup(r.value, "id")
                            .unwrap()
                        } else {
                            r.value
                        };
                        group.push(
                            arena
                                .list(&[
                                    Int(i64::from(r.units.start)),
                                    Int(i64::from(r.units.end - r.units.start)),
                                    val,
                                ])
                                .unwrap(),
                        );
                    }
                    groups.push(arena.list(&group).unwrap());
                }
                arena.list(&groups)
            }
        } else if op == 101 {
            let properties = facts
                .next()
                .map(|s| s.bytes().map(|b| b - b'0').collect::<Vec<_>>());
            replay(
                &constants,
                &mut arena,
                op,
                &args,
                batch::Reply::Emoji(properties.unwrap_or_default()),
            )
        } else if let Some(source) = facts.next() {
            let part = facts.next().unwrap();
            replay(
                &constants,
                &mut arena,
                op,
                &args,
                batch::Reply::Graphemes(clusters(source), clusters(part)),
            )
        } else if op == 201 {
            super::spans::highlight::paint_only(
                Values {
                    constants: &constants,
                    arena: &arena,
                },
                args[0],
                args[1],
            )
            .map(Bool)
        } else if op == 200 {
            let value = super::spans::rich::parse(&constants, &mut arena, args[0]).unwrap();
            let Spans(id) = value else { panic!() };
            let v = Values {
                constants: &constants,
                arena: &arena,
            };
            let p = v.spans(id).unwrap();
            let units = v.string(p.text).unwrap().encode_utf16().count();
            let count = if p.plain {
                usize::from(units != 0)
            } else {
                p.runs.len()
            };
            let [emoji, spoiler, underline] = super::spans::rich::flags(v, value).unwrap();
            let items = super::spans::rich::as_list(&constants, &mut arena, id).unwrap();
            arena.list(&[
                items,
                Bool(emoji),
                Bool(spoiler),
                Bool(underline),
                Int(count as i64),
                Int(units as i64),
            ])
        } else {
            call(&constants, &mut arena, op, &args)
        };
        let actual = match result {
            Ok(value) => encode(
                value,
                Values {
                    constants: &constants,
                    arena: &arena,
                },
            ),
            Err(e) => format!("{e:?}"),
        };
        let close = cfg!(target_os = "windows") && matches!(op, 36 | 75) && near(&actual, expected);
        if actual != expected && !close {
            if mismatch < 20 {
                eprintln!("line {}: {input}: Swift {expected}, Rust {actual}", i + 1)
            }
            mismatch += 1;
        }
    }
    assert!(variants.next().is_none());
    assert_eq!(mismatch, 0);
}
#[test]
fn swift_case_versions() {
    for row in include_str!("casing.tsv")
        .lines()
        .chain(include_str!("color-boundaries.tsv").lines())
    {
        let (input, portable) = row.rsplit_once('\t').unwrap();
        let (source, apple) = input.rsplit_once('\t').unwrap();
        let expected = if cfg!(target_vendor = "apple") {
            apple
        } else {
            portable
        };
        compare(&format!("{source}\t{expected}"), "");
    }
}

#[test]
fn only_the_last_bits_of_every_number_may_differ() {
    assert!(near("d3fe7e79b4e00bb14", "d3fe7e79b4e00bb1c"));
    assert!(!near("d3fe7e79b4e00bb14", "d3fe7e79b4e00bb1d"));
    assert!(near("[d10,d20]", "[d18,d18]"));
    assert!(!near("[d10,d20]", "[d18,d17]"));
    assert!(!near("[d10,d20]", "[d10]"));
    assert!(!near("d3fe7e79b4e00bb14", "dbfe7e79b4e00bb14"));
    assert!(!near("n", "n"));
}

#[test]
fn text_runs_swift_reference() {
    let reference = include_str!("reference.tsv")
        .lines()
        .filter(|line| line.starts_with("104\t"))
        .collect::<Vec<_>>()
        .join("\n");
    compare(&reference, "");

    let constants = Constants::default();
    let mut arena = Arena::default();
    let offset = arena.push_text("offset").unwrap();
    let length = arena.push_text("length").unwrap();
    let link = arena.push_text("link").unwrap();
    let replacement = arena.push_text("replacement").unwrap();
    let italic = arena.push_text("italic").unwrap();
    let spoiler = arena.push_text("spoiler").unwrap();
    let today = arena.push_text("Today").unwrap();
    let date = arena.push_text("date").unwrap();
    let other = arena.push_text("other").unwrap();
    let mut mark = |start, len, attributes: &[(Value, Value)]| {
        let fields: Vec<_> = [(offset, Value::Int(start)), (length, Value::Int(len))]
            .into_iter()
            .chain(attributes.iter().copied())
            .collect();
        let (keys, values): (Vec<_>, Vec<_>) = fields
            .into_iter()
            .map(|(key, value)| {
                let Value::String(key) = key else {
                    unreachable!()
                };
                (key, value)
            })
            .unzip();
        arena.record(&constants, &keys, &values).unwrap()
    };
    let mut marks: Vec<_> = (0..511).map(|at| mark(at, 1, &[(link, date)])).collect();
    marks.push(mark(511, 1, &[(replacement, today), (link, date)]));
    marks.push(mark(511, 6, &[(italic, Value::Bool(true))]));
    marks.push(mark(513, 4, &[(spoiler, Value::Bool(true))]));
    let overlapping = [
        mark(1, 3, &[(replacement, today), (link, date)]),
        mark(2, 2, &[(replacement, other), (link, other)]),
        mark(0, 1, &[(link, date)]),
        mark(0, 1, &[(link, other)]),
    ];
    let base = mark(0, 0, &[(link, date)]);
    let layers = [mark(1, 3, &[(link, other)]), mark(0, 2, &[(link, today)])];
    let full = [mark(0, 5, &[(link, other)]), mark(0, 5, &[(link, today)])];
    let text = arena.string("a".repeat(511) + "D next").unwrap();
    let marks = arena.list(&marks).unwrap();
    let out = call(&constants, &mut arena, 104, &[text, marks]).unwrap();
    let v = Values {
        constants: &constants,
        arena: &arena,
    };
    let Value::List(list) = out else {
        panic!("textRuns")
    };
    let runs = v.list(list).unwrap();
    assert_eq!(runs.len(), 512);
    let last = runs[511];
    assert_eq!(v.lookup(last, "link"), Ok(Value::Null));
    assert_eq!(v.lookup(last, "italic"), Ok(Value::Bool(true)));
    assert_eq!(v.lookup(last, "spoiler"), Ok(Value::Bool(true)));
    assert!(
        matches!(v.lookup(last, "text"), Ok(Value::String(id)) if v.string(id) == Ok("Today next"))
    );

    let text = arena.push_text("abcde").unwrap();
    let marks = arena.list(&overlapping).unwrap();
    let out = call(&constants, &mut arena, 104, &[text, marks]).unwrap();
    let v = Values {
        constants: &constants,
        arena: &arena,
    };
    let Value::List(list) = out else {
        panic!("textRuns")
    };
    let runs = v.list(list).unwrap();
    assert_eq!(runs.len(), 3);
    for (run, (text, link)) in
        runs.iter()
            .copied()
            .zip([("a", other), ("Today", date), ("e", Value::Null)])
    {
        assert_eq!(v.lookup(run, "link"), Ok(link));
        assert!(matches!(v.lookup(run, "text"), Ok(Value::String(id)) if v.string(id) == Ok(text)));
    }

    for (marks, expected) in [
        (layers, &[today, today, other, date][..]),
        (full, &[today][..]),
    ] {
        let marks = arena.list(&marks).unwrap();
        let Value::List(list) = call(&constants, &mut arena, 104, &[text, marks, base]).unwrap()
        else {
            panic!("textRuns")
        };
        let v = Values {
            constants: &constants,
            arena: &arena,
        };
        let links: Vec<_> = v
            .list(list)
            .unwrap()
            .iter()
            .map(|&run| v.lookup(run, "link").unwrap())
            .collect();
        assert_eq!(links, expected);
    }
}

#[test]
fn swift_reference() {
    let native = if cfg!(target_os = "linux") {
        include_str!("reference-linux.tsv")
    } else if cfg!(target_os = "windows") {
        include_str!("reference-windows.tsv")
    } else {
        ""
    };
    compare(include_str!("reference.tsv"), native);
    compare(include_str!("sorting.tsv"), "");
    compare(include_str!("formatting.tsv"), "");
    compare(include_str!("historical.tsv"), "");
    let (helpers, library) = if cfg!(target_os = "linux") {
        (
            include_str!("helpers-linux.tsv"),
            include_str!("library-linux.tsv"),
        )
    } else if cfg!(target_os = "windows") {
        (
            include_str!("helpers-windows.tsv"),
            include_str!("library-windows.tsv"),
        )
    } else {
        ("", "")
    };
    compare(include_str!("library.tsv"), library);
    compare(include_str!("helpers.tsv"), helpers);
    compare(include_str!("span-tests.tsv"), "");
    compare(include_str!("rich-tests.tsv"), "");
    compare(include_str!("unicode-records.tsv"), "");
    compare(include_str!("colors.tsv"), "");
    compare(include_str!("numbers.tsv"), "");
    if cfg!(target_os = "windows") {
        compare(include_str!("fixed-windows.tsv"), "");
    }
    compare(include_str!("work.tsv"), "");
    compare(include_str!("json-keys.tsv"), "");
    compare(include_str!("providers.tsv"), "");
    compare(include_str!("span-edges.tsv"), "");
    compare(include_str!("slice-bounds.tsv"), "");
    compare(include_str!("near-days.tsv"), "");
    if let Some(path) = std::env::var_os("LOOM_BUILTIN_CORPUS") {
        compare(&std::fs::read_to_string(path).unwrap(), "")
    }
}

#[test]
fn motion_curves_answer_as_in_swift() {
    let native = if cfg!(target_os = "linux") {
        include_str!("motion-linux.tsv")
    } else if cfg!(target_os = "windows") {
        include_str!("motion-windows.tsv")
    } else {
        ""
    };
    compare(include_str!("motion.tsv"), native);
}

#[test]
fn skin_tone_output_limit() {
    let constants = Constants::default();
    let mut arena = Arena::default();
    let joiners = arena.string("\u{200d}".repeat(64)).unwrap();
    let large = arena.string("a".repeat(STRING_BYTES)).unwrap();
    assert_eq!(
        call(&constants, &mut arena, 100, &[joiners, large]),
        Ok(Null)
    );
    let ab = arena.string("ab".into()).unwrap();
    let over = arena.string("a".repeat(STRING_BYTES - 1)).unwrap();
    assert_eq!(call(&constants, &mut arena, 100, &[ab, over]), Ok(Null));
    let exact = arena.string("a".repeat(STRING_BYTES - 2)).unwrap();
    let String(id) = call(&constants, &mut arena, 100, &[ab, exact]).unwrap() else {
        panic!()
    };
    assert_eq!(
        Values {
            constants: &constants,
            arena: &arena
        }
        .string(id)
        .unwrap()
        .len(),
        STRING_BYTES
    );
}

#[test]
#[ignore = "Release measurement"]
fn expression_benchmark() {
    use crate::document::*;
    use crate::model::*;
    use crate::vm::{Budget, Machine};
    let name = std::env::var("LOOM_BUILTIN_BENCH").unwrap();
    if matches!(name.as_str(), "units" | "marker" | "storage") {
        let c = Constants::default();
        let mut a = Arena::default();
        let source = "abc абв ".repeat(512);
        let String(id) = a.push_text(&source).unwrap() else {
            panic!()
        };
        let mut sum = 0;
        let start = std::time::Instant::now();
        let n = 5000;
        for _ in 0..n {
            let s = std::hint::black_box(&source);
            sum += match name.as_str() {
                "marker" => usize::from(spans::emphasis::has_marker(s)),
                "units" => super::text::utf16_count(s),
                _ => {
                    let mark = a.mark();
                    std::hint::black_box(a.store_spans(&c, id, &[], true).unwrap());
                    a.rewind(mark);
                    1
                }
            };
        }
        println!("{name} {n} {sum} {}", start.elapsed().as_nanos());
        return;
    }
    if matches!(name.as_str(), "rich" | "richlong" | "plain") {
        let source = if name == "plain" {
            "abc абв ".repeat(512)
        } else {
            "Hello **world** [link](tg://abc) ~~x~~ ||hide|| `code` 👩‍💻! "
                .repeat(if name == "rich" { 16 } else { 512 })
        };
        let count = if name == "richlong" { 15 } else { 500 };
        let c = Constants::default();
        let mut a = Arena::default();
        let String(id) = a.push_text(&source).unwrap() else {
            panic!()
        };
        let mut checksum = 0usize;
        let start = std::time::Instant::now();
        for _ in 0..count {
            let mark = a.mark();
            let Spans(p) = spans::emphasis::parse(&c, &mut a, id).unwrap() else {
                panic!()
            };
            let v = Values {
                constants: &c,
                arena: &a,
            };
            let parsed = v.spans(p).unwrap();
            let text = v.string(parsed.text).unwrap();
            checksum += text.len()
                + if parsed.plain {
                    1 + super::text::utf16_count(text)
                } else {
                    parsed.runs.len() + parsed.runs.last().unwrap().length as usize
                };
            a.rewind(mark);
        }
        println!("{name} {count} {checksum} {}", start.elapsed().as_nanos());
        return;
    }
    let (op, n, count) = match name.as_str() {
        "bits" => (95, 2, 200000),
        "same" => (45, 3, 10000),
        "changed" => (45, 3, 1000),
        "fixed" => (10, 2, 200000),
        "sorted" | "sort" => (19, 1, 200),
        "unique" => (41, 1, 200),
        _ => panic!(),
    };
    let mut arena = Arena::default();
    let mut raw = b"LOOM\x01\0\x03\x80\x20".to_vec();
    raw.extend_from_slice("abCd".repeat(1024).as_bytes());
    let needle = if name == "same" { "xyz" } else { "C" };
    raw.push(needle.len() as u8);
    raw.extend_from_slice(needle.as_bytes());
    raw.extend_from_slice(b"\x02xx");
    let constants = crate::binary::Reader::new(&raw, crate::binary::DecodeProfile::Standard)
        .unwrap()
        .constants;
    let mut args = if op == 95 {
        vec![Int(0), Int(47)]
    } else if op == 10 {
        vec![Double(0.0), Int(2)]
    } else if matches!(op, 19 | 41) {
        let values: Vec<_> = (0..2048)
            .map(|i| {
                Int(if name == "sorted" {
                    i
                } else {
                    (i * 571) % 1500
                })
            })
            .collect();
        vec![arena.list(&values).unwrap()]
    } else {
        vec![
            String(StringId(0)),
            String(StringId(1)),
            String(StringId(2)),
        ]
    };
    let mut mark = arena.mark();
    let discard = std::env::var_os("LOOM_BUILTIN_DISCARD").is_some();
    let mut program = Program::default();
    program.expressions.push(TableRange {
        start: 0,
        count: u32::from(n) + 1,
    });
    program
        .instructions
        .extend((0..n).map(|i| Instruction::Slot(SlotId(u32::from(i)))));
    program.instructions.push(Instruction::Call(op, n));
    let doc = Document {
        program,
        slots: vec![],
        functions: vec![],
        constants,
        tree: Default::default(),
        root: NodeId(0),
        title: StringId(0),
        meta: None,
        handlers: vec![],
        sources: vec![],
    };
    let mut stack = Vec::new();
    let mut reads = Vec::new();
    let hosts = crate::host::Hosts::resolve(&doc, &[]).unwrap();
    let mut sum = 0u64;
    let retain = std::env::var_os("LOOM_BUILTIN_RETAIN").is_some();
    let mut kept = Vec::with_capacity(if retain { count as usize } else { 0 });
    let start = std::time::Instant::now();
    for i in 0..count {
        if op == 95 {
            args[0] = Int(i)
        } else if op == 10 {
            args[0] = Double(i as f64 / 128.0)
        }

        if discard {
            arena.rewind(mark);
            mark = arena.mark();
        }
        reads.clear();
        let mut budget = Budget::frame();
        let mut machine = Machine {
            document: &doc,
            hosts: &hosts,
            arena: &mut arena,
            trust: Trust::App,
            slots: &args,
            budget: &mut budget,
            reads: &mut reads,
            stack: &mut stack,
        };
        let item = machine.eval(ExprId(0), &[]).unwrap();
        if retain {
            kept.push(item);
        }
        match item {
            Int(i) => sum += i as u64,
            String(id) => {
                sum += Values {
                    constants: &doc.constants,
                    arena: &arena,
                }
                .string(id)
                .unwrap()
                .len() as u64
            }
            List(range) => {
                let v = Values {
                    constants: &doc.constants,
                    arena: &arena,
                };
                let items = v.list(range).unwrap();
                sum += items.len() as u64
                    + v.integer(items[100]).unwrap() as u64
                    + v.integer(*items.last().unwrap()).unwrap() as u64;
            }
            v => panic!("unexpected {v:?}"),
        }
    }
    std::hint::black_box(&kept);
    println!("{name} {count} {sum} {}", start.elapsed().as_nanos());
}

#[test]
fn reverse_copies_only_the_selected_slice_and_leaves_the_source_intact() {
    let c = Constants::default();
    let mut a = Arena::default();
    let original = [Int(0), Int(1), Null, Bool(true), Int(4)];
    let source = a.list(&original).unwrap();
    let slice = call(&c, &mut a, 21, &[source, Int(1), Int(4)]).unwrap();
    let mark = a.mark();
    let before = a.used_bytes();
    let List(reversed) = call(&c, &mut a, 20, &[slice]).unwrap() else {
        panic!()
    };
    assert_eq!(a.used_bytes() - before, 3 * size_of::<Value>());
    let v = Values {
        constants: &c,
        arena: &a,
    };
    let List(range) = source else { panic!() };
    assert_eq!(v.list(reversed).unwrap(), &[Bool(true), Null, Int(1)]);
    assert_eq!(v.list(range).unwrap(), &original);
    a.rewind(mark);
    assert_eq!(a.used_bytes(), before);
    assert_eq!(call(&c, &mut a, 20, &[Null]), Ok(a.empty_list()));
}

#[test]
fn range_charges_only_the_clamped_items() {
    let c = Constants::default();
    let mut a = Arena::default();
    let args = [Int(i64::MIN), Int(i64::MAX)];
    let bytes = COLLECTION_LIMIT * size_of::<Value>();
    a.charge(a.limit() - bytes).unwrap();
    let List(range) = call(&c, &mut a, 15, &args).unwrap() else {
        panic!()
    };
    let v = Values {
        constants: &c,
        arena: &a,
    };
    let items = v.list(range).unwrap();
    assert_eq!(items.len(), COLLECTION_LIMIT);
    assert_eq!(items[0], Int(i64::MIN));
    assert_eq!(
        items[COLLECTION_LIMIT - 1],
        Int(i64::MIN + COLLECTION_LIMIT as i64 - 1)
    );
    assert_eq!(a.used_bytes(), a.limit());
    assert_eq!(
        call(&c, &mut a, 15, &[Int(1)]),
        Err(Error::Limit("value arena"))
    );
    assert_eq!(call(&c, &mut a, 15, &[Int(3), Int(2)]), Ok(a.empty_list()));
}

#[test]
fn value_and_work_limits() {
    let c = Constants::default();
    let mut a = Arena::default();
    let text = a.string("x".repeat(STRING_BYTES)).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    assert_eq!(cost(v, 0, &[text]), Ok(STRING_BYTES >> 5));
    assert_eq!(
        cost(v, 15, &[Int(i64::MIN), Int(i64::MAX)]),
        Ok(COLLECTION_LIMIT >> 4)
    );
    assert_eq!(cost(v, 65, &[text]), Ok(256));
    let mut value = Null;
    for _ in 0..32 {
        value = a.list(&[value]).unwrap();
    }
    assert_eq!(
        collection::admit(
            Values {
                constants: &c,
                arena: &a
            },
            value
        ),
        Ok(value)
    );
    value = a.list(&[value]).unwrap();
    assert_eq!(
        collection::admit(
            Values {
                constants: &c,
                arena: &a
            },
            value
        ),
        Ok(Null)
    );
    let values = a.list(&[Int(1); 128]).unwrap();
    assert_eq!(
        cost(
            Values {
                constants: &c,
                arena: &a
            },
            19,
            &[values]
        ),
        Ok(64)
    );
    let values = a.list(&vec![values; 8192]).unwrap();
    assert_eq!(
        collection::admit(
            Values {
                constants: &c,
                arena: &a
            },
            values
        ),
        Ok(Null)
    );
    let key = a.string("x".into()).unwrap();
    let expansion = a.string("xx".into()).unwrap();
    assert_eq!(call(&c, &mut a, 45, &[text, key, expansion]), Ok(Null));
    for op in [44, 97] {
        assert_eq!(call(&c, &mut a, op, &[text, key]), Ok(Null));
    }
    let items = a.list(&[text, key]).unwrap();
    assert_eq!(call(&c, &mut a, 12, &[items]), Ok(Null));
    for op in [50, 53, 62, 64, 69, 70] {
        assert_eq!(call(&c, &mut a, op, &[text, key]), Ok(Null));
    }
}

#[test]
fn literal_replacement_respects_exact_byte_capacity() {
    let c = Constants::default();
    for needle in ["ab", "π", "🙂"] {
        let mut a = Arena::default();
        let replacement = a.push_text("more!").unwrap();
        let pattern = a.push_text(needle).unwrap();
        let exact = "x".repeat(STRING_BYTES - 10);
        let source = a.string(format!("{needle}{exact}{needle}")).unwrap();
        let too_big = a.string(format!("{needle}{exact}{needle}x")).unwrap();
        let before = a.used_bytes();
        assert_eq!(
            call(&c, &mut a, 45, &[too_big, pattern, replacement]),
            Ok(Null)
        );
        assert_eq!(a.used_bytes(), before);
        let String(id) = call(&c, &mut a, 45, &[source, pattern, replacement]).unwrap() else {
            panic!()
        };
        let result = Values {
            constants: &c,
            arena: &a,
        }
        .string(id)
        .unwrap();
        assert_eq!(result.len(), STRING_BYTES);
        assert_eq!(result, format!("more!{exact}more!"));
    }
}

#[test]
fn words_are_capitalized_without_the_host() {
    let c = Constants::default();
    let mut a = Arena::default();
    let words = a.push_text("it's привет МИР").unwrap();
    let words = call(&c, &mut a, 105, &[words]).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    assert_eq!(v.text(words).unwrap(), "It's Привет Мир");
    let growing = a.push_text(&"ŉ ".repeat(STRING_BYTES / 3)).unwrap();
    assert_eq!(call(&c, &mut a, 105, &[growing]), Ok(Null));
}

#[test]
fn unchanged_results_keep_their_indices() {
    let c = Constants::default();
    let mut a = Arena::default();
    let original = a.string("unchanged".into()).unwrap();
    let other = a.string("other".into()).unwrap();
    let items = a.list(&[Int(0), Int(1)]).unwrap();
    let bytes = a.used_bytes();
    for op in [1, 3, 24, 31, 45, 99, 101, 108] {
        let args = if op == 45 {
            vec![original, other, original]
        } else {
            vec![original]
        };
        assert_eq!(call(&c, &mut a, op, &args), Ok(original), "{op}");
    }
    for op in [19, 41] {
        assert_eq!(call(&c, &mut a, op, &[items]), Ok(items));
    }
    assert_eq!(a.used_bytes(), bytes);
    let one = a.list(&[original]).unwrap();
    let single = a.push_text("A").unwrap();
    let title = a.push_text("Hello World!").unwrap();
    let crlf = a.push_text("\r\n").unwrap();
    let before = a.used_bytes();
    assert_eq!(call(&c, &mut a, 12, &[one]), Ok(original));
    assert_eq!(
        call(&c, &mut a, 14, &[Int(1), original, other]),
        Ok(original)
    );
    assert_eq!(call(&c, &mut a, 20, &[one]), Ok(one));
    assert_eq!(call(&c, &mut a, 20, &[single]), Ok(single));
    assert_eq!(call(&c, &mut a, 20, &[crlf]), Ok(crlf));
    assert_eq!(call(&c, &mut a, 105, &[title]), Ok(title));
    assert_eq!(a.used_bytes(), before);
    let rich = spans::rich::parse(&c, &mut a, one).unwrap();
    let before = a.used_bytes();
    assert_eq!(call(&c, &mut a, 1, &[rich]), Ok(original));
    assert_eq!(a.used_bytes(), before);
    for (op, source) in [(2, "😀ΑΒÉ"), (3, "aβωé"), (2, "日本語"), (3, "中文")] {
        let item = a.push_text(source).unwrap();
        let before = a.used_bytes();
        assert!(matches!(
            text::transform(op, source),
            Ok(std::borrow::Cow::Borrowed(_))
        ));
        assert_eq!(call(&c, &mut a, op, &[item]), Ok(item));
        assert_eq!(a.used_bytes(), before);
    }
}

#[test]
fn regex_charges_expansion_before_evaluation() {
    let constants = Constants::default();
    let mut arena = Arena::default();
    let text = arena.string("x".repeat(256)).unwrap();
    let pattern = arena.string("x{32}".into()).unwrap();
    let values = Values {
        constants: &constants,
        arena: &arena,
    };
    for op in [50, 69, 70] {
        let charge = cost(values, op, &[text, pattern]).unwrap();
        assert_eq!(charge, loom_regex::evaluation_cost(256, "x{32}"));
        assert!(charge > 257 * 6);
    }
    let all = call(&constants, &mut arena, 70, &[text, pattern]).unwrap();
    let List(range) = all else { panic!() };
    assert_eq!(
        Values {
            constants: &constants,
            arena: &arena
        }
        .list(range)
        .unwrap()
        .len(),
        8
    );
    let rejected = arena
        .string("x".repeat(loom_regex::INPUT_LIMIT + 1))
        .unwrap();
    for op in [50, 69, 70] {
        assert_eq!(
            call(&constants, &mut arena, op, &[rejected, pattern]),
            Ok(Null)
        );
    }
}

#[test]
fn string_limit_applies_after_transforming_the_input() {
    let mut arena = Arena::default();
    let letters = "a".repeat(STRING_BYTES + 1);
    for op in [2, 3, 24] {
        assert_eq!(
            arena.string(text::transform(op, &letters).unwrap().into_owned()),
            Ok(Null)
        );
    }
    let constants = Constants::default();
    let mut check = |op, source: &str, expected: &str| {
        assert!(source.len() > STRING_BYTES);
        let result = text::transform(op, source).unwrap();
        let String(id) = arena.push_text(&result).unwrap() else { panic!() };
        assert_eq!((Values { constants: &constants, arena: &arena }).string(id).unwrap(), expected);
    };
    let plain = &letters[..STRING_BYTES];
    check(24, &format!(" {plain} "), plain);
    let count = STRING_BYTES / 3 + 1;
    check(3, &"K".repeat(count), &"k".repeat(count));
}

#[test]
fn malformed_helper_facts_are_rejected() {
    let c = Constants::default();
    let mut a = Arena::default();
    let text = a.push_text("é🙂").unwrap();
    let target = a.push_text("é").unwrap();
    let replacement = a.push_text("x").unwrap();
    let list = a.list(&[text]).unwrap();
    let Spans(span) = spans::rich::parse(&c, &mut a, list).unwrap() else {
        panic!()
    };
    for range in [1..1, 0..0, 0..4] {
        assert_eq!(
            spans::ranges::slice(&c, &mut a, span, 0, 1, Some(range)),
            Err(Error::InvalidReference)
        );
    }
    assert_eq!(
        spans::ranges::slice(&c, &mut a, span, 0, 2, Some(0..2)),
        Err(Error::InvalidReference)
    );
    assert_eq!(
        spans::ranges::slice(&c, &mut a, span, 0, 2, Some(0..3)),
        Ok(Null)
    );
    for (offset, from, to) in [
        (64801, 0, 2),
        (i64::MIN, 0, 2),
        (0, 1, 2),
        (0, 2, 5),
        (0, 2, 1),
        (0, -1, 0),
        (0, 2, 7),
    ] {
        assert_eq!(
            standard::resolve(
                &c,
                &mut a,
                "format.dateTime",
                &[Int(0)],
                &[
                    text,
                    Int(0),
                    Int(offset),
                    Int(0),
                    replacement,
                    Bool(false),
                    Int(from),
                    Int(to)
                ]
            ),
            Err(Error::InvalidReference)
        );
    }
    for bounds in [
        &[Int(1), Int(2)][..],
        &[Int(0), Int(4)],
        &[Int(0), Int(2), Int(1), Int(6)],
        &[Int(0), Int(7)],
        &[Int(-1), Int(2)],
        &[Int(2)],
    ] {
        let facts = a.list(bounds).unwrap();
        assert_eq!(
            standard::resolve(
                &c,
                &mut a,
                "text.replacing",
                &[text, target, replacement],
                &[facts]
            ),
            Err(Error::InvalidReference)
        );
    }
    assert_eq!(
        format_host::temperature(&c, &mut a, 20.0, &[Bool(true), Double(20.0), text]),
        Err(Error::InvalidReference)
    );
    let String(id) = text else { panic!() };
    for ranges in [vec![0..4, 4..5], vec![0..2, 1..3]] {
        let input = spans::markdown::Inline {
            text: id,
            bold: &ranges,
            links: &[],
        };
        assert_eq!(
            spans::markdown::inline(&c, &mut a, input, "bold", ""),
            Err(Error::InvalidReference)
        );
    }
    let header = a.push_text(&"🙂".repeat(257)).unwrap();
    let quote = locale::record(&c, &mut a, &[("header", header)]).unwrap();
    let span = locale::record(&c, &mut a, &[("quote", quote), ("text", text)]).unwrap();
    let value = a.list(&[span]).unwrap();
    for ends in [&[4, 5][..], &[4, 4], &[4, 8], &[4, 1032]] {
        assert_eq!(
            spans::rich::parse_with_headers(&c, &mut a, value, &[ends]),
            Err(Error::InvalidReference)
        );
    }
}

#[test]
fn utf16_lengths_and_markers_cross_block_edges() {
    let c = Constants::default();
    let mut arena = Arena::default();
    for prefix in 0..130 {
        for suffix in ["", "a", "¡", "ñ", "日", "🪺", "é", "👩‍💻", "✈️", "🧑🏾‍🚀", "👩🏾‍🦽‍➡️"]
        {
            let s = "z".repeat(prefix) + suffix;
            let expected = s.encode_utf16().count();
            assert_eq!(text::utf16_count(&s), expected);
            let input = arena.push_text(&s).unwrap();
            assert_eq!(call(&c, &mut arena, 28, &[input]), Ok(Int(expected as i64)));
            assert!(!spans::emphasis::has_marker(&s));
            for mark in ["*", "~", "[", "\x60", "\\", "|"] {
                assert!(spans::emphasis::has_marker(&format!("{s}{mark}{s}")));
            }
        }
    }
    let s = "𐐀".repeat(400);
    assert_eq!(text::utf16_count(&s), 800);
}

#[test]
fn all_unicode_scalars_match_swift_properties() {
    let mut properties = vec![0u8; 0x110000];
    for row in include_str!("../../../strings/unicode/emoji-properties.tsv").lines() {
        let mut columns = row.split('\t');
        let start: usize = columns.next().unwrap().parse().unwrap();
        let end: usize = columns.next().unwrap().parse().unwrap();
        properties[start..=end].fill(columns.next().unwrap().parse().unwrap());
    }
    let constants = Constants::default();
    let mut count = 0;
    for start in (0..0x110000).step_by(2048) {
        let mut arena = Arena::default();
        let mut text = Text::new();
        let mut separated = Text::new();
        let mut stripped = Text::new();
        let mut normalized = Text::new();
        let mut facts = Vec::new();
        let mut codes = Vec::new();
        for ch in (start..start + 2048).filter_map(char::from_u32) {
            let property = properties[ch as usize];
            text.push(ch);
            codes.push(Int(ch as i64));
            separated.extend(['a', ch, 'b']);
            facts.extend([0, property, 0]);
            stripped.push('a');
            if !matches!(ch as u32, 0xfe0f | 0x1f3fb..=0x1f3ff) {
                stripped.push(ch);
            }
            stripped.push('b');
            normalized.extend(['a', ch]);
            if property & 3 == 1 {
                normalized.push('\u{fe0f}');
            }
            normalized.push('b');
        }
        count += codes.len();
        let source = arena.push_text(&text).unwrap();
        let List(range) = call(&constants, &mut arena, 97, &[source]).unwrap() else {
            panic!()
        };
        assert_eq!(
            Values {
                constants: &constants,
                arena: &arena
            }
            .list(range)
            .unwrap(),
            codes
        );
        let encoded = call(&constants, &mut arena, 98, &[List(range)]).unwrap();
        let source = arena.string(separated).unwrap();
        let removed = call(&constants, &mut arena, 99, &[source]).unwrap();
        let emoji = replay(
            &constants,
            &mut arena,
            101,
            &[source],
            batch::Reply::Emoji(facts),
        )
        .unwrap();
        let v = Values {
            constants: &constants,
            arena: &arena,
        };
        for (result, expected) in [(encoded, text), (removed, stripped), (emoji, normalized)] {
            let String(id) = result else { panic!() };
            assert_eq!(
                v.string(id).unwrap().as_bytes(),
                expected.as_bytes(),
                "block {start:x}"
            );
        }
    }
    assert_eq!(count, 1_112_064);
}

#[test]
fn sum_resumes_at_the_first_non_integer_or_overflow() {
    let c = Constants::default();
    let mut a = Arena::default();
    let suffix = a.push_text("x").unwrap();
    for items in [
        [Int(2), Int(-4), Int(7), Int(0)],
        [Int(i64::MAX), Int(1), Int(-1), Int(2)],
        [Int(i64::MIN), Int(-1), Int(1), Int(2)],
        [Int(1), Int(2), Double(0.5), Int(4)],
        [Int(1), Int(2), suffix, Int(4)],
    ] {
        let list = a.list(&items).unwrap();
        let expected = items
            .into_iter()
            .try_fold(Int(0), |sum, n| binary(&c, &mut a, 0, sum, n))
            .unwrap();
        let actual = call(&c, &mut a, 18, &[list]).unwrap();
        let v = Values {
            constants: &c,
            arena: &a,
        };
        if matches!(expected, String(_)) {
            assert_eq!(v.text(actual).unwrap(), v.text(expected).unwrap());
        } else {
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn joining_numbers_keeps_their_text_and_the_byte_limit() {
    let constants = Constants::default();
    let arena = Arena::default();
    let v = Values {
        constants: &constants,
        arena: &arena,
    };
    let args = [
        Int(i64::MIN),
        Double(-0.0),
        Double(-0.0001),
        Double(0.0001_f64.next_down()),
        Double(1.0 / 3.0),
        Double(1e15_f64.next_down()),
        Double(1e19),
        Double(f64::NAN),
    ];
    let parts: Vec<_> = args.iter().map(|&n| v.text(n).unwrap()).collect();
    assert_eq!(join(v, &args, ", ").unwrap(), Some(parts.join(", ")));
    let sep = " ".repeat(STRING_BYTES - 2);
    let joined = join(v, &[Int(1), Double(2.0)], &sep).unwrap().unwrap();
    assert_eq!(joined.len(), STRING_BYTES);
    assert_eq!(join(v, &[Int(1), Double(2.5)], &sep).unwrap(), None);
}

#[test]
fn hex_uses_lowercase_signed_magnitude_without_padding() {
    let c = Constants::default();
    let mut a = Arena::default();
    for i in [i64::MIN, -256, -15, -1, 0, 1, 15, 16, 0x409af7, i64::MAX] {
        let String(id) = call(&c, &mut a, 26, &[Int(i)]).unwrap() else {
            panic!()
        };
        let v = Values {
            constants: &c,
            arena: &a,
        };
        let sign = if i < 0 { "-" } else { "" };
        assert_eq!(
            v.string(id).unwrap(),
            format!("{sign}{:x}", i.unsigned_abs())
        );
    }
}

#[test]
fn percent_encode_answers_every_part_without_the_host() {
    let c = Constants::default();
    let mut a = Arena::default();
    let host = a.push_text("host").unwrap();
    let address = a.push_text("[::1]").unwrap();
    let path = a.push_text("a:b/c:d").unwrap();
    let long = a.push_text(&" ".repeat(STRING_BYTES / 2)).unwrap();
    assert_eq!(call(&c, &mut a, 108, &[address, host]), Ok(address));
    assert_eq!(call(&c, &mut a, 108, &[address, Int(1)]), Ok(Null));
    assert_eq!(call(&c, &mut a, 108, &[long]), Ok(Null));
    let encoded = call(&c, &mut a, 108, &[path]).unwrap();
    let v = Values {
        constants: &c,
        arena: &a,
    };
    assert_eq!(v.text(encoded).unwrap(), "a%3Ab/c:d");
}
