#![forbid(unsafe_code)]

pub(crate) mod browser;
pub(crate) mod screens;
pub(crate) mod documentation;
pub(crate) mod symbols;
pub(crate) mod completion;

use crate::{LoomBridgeAnswer, bytes};
use loom_compiler::{Record, Value, json, service};
use loom_runtime::session::{Input, packet};

fn fixture_value(input: Input<'_>, depth: usize, remaining: &mut usize) -> Option<Value> {
    *remaining = remaining.checked_sub(1)?;
    Some(match input {
        Input::Null => Value::Null,
        Input::Bool(b) => Value::Bool(b),
        Input::Int(i) => Value::Int(i),
        Input::Double(d) if d.is_finite() => Value::Double(d),
        Input::Text(s) => {
            *remaining = remaining.checked_sub(s.len())?;
            Value::string(s)
        }
        Input::List(items) => {
            let depth = depth.checked_sub(1)?;
            Value::list(
                items
                    .iter()
                    .map(|&item| fixture_value(item, depth, remaining))
                    .collect::<Option<_>>()?,
            )
        }
        Input::Record(fields) => {
            let depth = depth.checked_sub(1)?;
            let pairs = fields.iter().map(|&(key, item)| {
                *remaining = remaining.checked_sub(key.len())?;
                Some((key.into(), fixture_value(item, depth, remaining)?))
            });
            let record = Record::from_pairs(pairs.collect::<Option<Vec<_>>>()?);
            if record.len() != fields.len() {
                return None;
            }
            Value::Record(record)
        }
        Input::Rows(_) | Input::Double(_) => return None,
    })
}

fn fixture_reply(data: &[u8]) -> Option<Value> {
    const MAX_OVERHEAD: usize = size_of::<u32>() + size_of::<u64>();
    if data.len() > 4 + json::BYTE_LIMIT + MAX_OVERHEAD * json::NODE_LIMIT {
        return None;
    }
    let mut remaining = json::BYTE_LIMIT;
    packet::unpacked(data, json::NODE_LIMIT, |input| {
        fixture_value(input, json::DEPTH_LIMIT, &mut remaining)
    })?
}

pub(crate) fn highlight(paged: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let source = str::from_utf8(input).ok()?;
        let (pages, closed) = loom_code_editor::syntax_pages(source, paged != 0);
        let mut data = Vec::new();
        let mut push = |n: u32| data.extend_from_slice(&n.to_le_bytes());
        push(closed.into());
        for page in pages {
            push(page.start.try_into().ok()?);
            push(page.tokens.len().try_into().ok()?);
            for token in page.tokens {
                push(token.kind as u32);
                push(token.range.location.try_into().ok()?);
                push(token.range.length.try_into().ok()?);
            }
        }
        Some(data)
    })
}

pub(crate) fn request(
    input: &[u8],
    ask: &dyn Fn(u32, Vec<u8>) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    if let Some(input) = input.strip_prefix(&[0]) {
        return completion::query(input, ask);
    }
    #[cfg(feature = "language-server")]
    {
        let host = service::FixtureHost {
            reply: fixture_reply,
            compute: loom_tools::runner::values::compute,
        };
        service::request_with_fixture_host(input, ask, host)
    }
    #[cfg(not(feature = "language-server"))]
    service::request_with_fixture_reply(input, ask, fixture_reply)
}

pub(crate) fn format(line: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let (length, text) = input.split_first_chunk::<4>()?;
        let (indent, source) = str::from_utf8(text).ok()?.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let (source, line) = loom_compiler::formatter::format(source, indent, line.try_into().ok()?);
        let mut data = line.to_string().into_bytes();
        data.push(b'\n');
        data.extend_from_slice(source.as_bytes());
        Some(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "language-server")]
    #[test]
    fn fixture_values_and_expectation_messages_use_the_same_formats() {
        let run = |operation: &str, source: &str| {
            let source = json::encode(&Value::string(source)).unwrap();
            let input = format!(r#"{{"operation":"{operation}","source":{source}}}"#);
            let reply = request(input.as_bytes(), &|_, _| panic!("unexpected host call")).unwrap();
            let json = json::read(&reply, 16, 8, true).unwrap();
            let record = json.as_record().unwrap();
            record.get("text").and_then(Value::as_str).unwrap().to_owned()
        };
        let date = r#"formatDatePattern(0, "yyyy-MM-dd HH:mm", "en_US", "UTC")"#;
        assert_eq!(run("evaluate", date), r#""1970-01-01 00:00""#);
        let percent = r#"formatPercent(0.5, 0, "en_US")"#;
        assert_eq!(run("evaluate", percent), r#""50%""#);
        assert_eq!(run("evaluate", r#"dateParts(0, "UTC").year"#), "1970");
        let message = run("failure", &format!(r#"{date} == "later""#));
        assert!(
            message.ends_with(r#" is "1970-01-01 00:00", expected "later""#),
            "{message}"
        );
    }

    #[test]
    fn fixture_round_trip_preserves_the_host_number_kinds() {
        let input = br#"{"operation":"evaluate","source":"measure([4, 4.0, -0.0])","functions":["measure"]}"#;
        let bytes = loom_compiler::service::request_with_fixture_reply(
            input,
            &|kind, data| {
                assert_eq!(kind, 3);
                assert_eq!(data, br#"["measure",[4,4.0,-0.0]]"#);
                let mut answer = b"LPI1\x07\x01\0\0\0\x01\0\0\0x\x06\x03\0\0\0\x03".to_vec();
                answer.extend(i64::MAX.to_le_bytes());
                answer.push(4);
                answer.extend(4.0_f64.to_le_bytes());
                answer.push(4);
                answer.extend((-0.0_f64).to_le_bytes());
                Some(answer)
            },
            fixture_reply,
        )
        .unwrap();
        let reply = json::read(&bytes, 16, 8, true).unwrap();
        let text = reply
            .as_record()
            .unwrap()
            .get("text")
            .and_then(Value::as_str);
        assert_eq!(text, Some(r#"{"x":[9223372036854775807,4.0,-0.0]}"#));
        let legacy = loom_compiler::service::request_with_fixture_reply(
            input,
            &|_, _| Some(b"[4]".to_vec()),
            fixture_reply,
        )
        .unwrap();
        let reply = json::read(&legacy, 16, 8, true).unwrap();
        assert_eq!(
            reply
                .as_record()
                .unwrap()
                .get("text")
                .and_then(Value::as_str),
            Some("[4]")
        );
    }

    #[test]
    fn fixture_packets_require_one_complete_bounded_value() {
        let mut number = b"LPI1\x04".to_vec();
        number.extend(f64::INFINITY.to_le_bytes());
        assert!(fixture_reply(&number).is_none());
        assert!(fixture_reply(b"LPI1\x03\x01").is_none());
        assert!(fixture_reply(b"LPI1\0\0").is_none());
        assert!(fixture_reply(b"LPI1\x05\x01\0\0\0\xff").is_none());
        assert!(fixture_reply(b"LPI1\x07\x02\0\0\0\x01\0\0\0x\0\x01\0\0\0x\0").is_none());
        let nested = |n| [b"LPI1".to_vec(), b"\x06\x01\0\0\0".repeat(n), vec![0]].concat();
        assert!(fixture_reply(&nested(json::DEPTH_LIMIT)).is_some());
        assert!(fixture_reply(&nested(json::DEPTH_LIMIT + 1)).is_none());
        let list = |n: usize| {
            [
                b"LPI1\x06".to_vec(),
                (n as u32).to_le_bytes().to_vec(),
                vec![0; n],
            ]
            .concat()
        };
        assert!(fixture_reply(&list(json::NODE_LIMIT - 1)).is_some());
        assert!(fixture_reply(&list(json::NODE_LIMIT)).is_none());
        let text = |n: usize| {
            [
                b"LPI1\x05".to_vec(),
                (n as u32).to_le_bytes().to_vec(),
                vec![b'a'; n],
            ]
            .concat()
        };
        assert!(fixture_reply(&text(json::BYTE_LIMIT - 1)).is_some());
        assert!(fixture_reply(&text(json::BYTE_LIMIT)).is_none());
    }

    fn result(answer: LoomBridgeAnswer) -> Vec<u8> {
        let data = crate::find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        (*data).clone()
    }

    #[test]
    fn highlight_keeps_utf16_units_and_recovers_past_an_open_quote() {
        let input = "Text(\"🦆\")\n/* ok */\n\"oops\n$state".as_bytes();
        let data = result(highlight(1, input));
        let words: Vec<_> = data.as_chunks::<4>().0.iter().copied().map(u32::from_le_bytes).collect();
        assert_eq!(words[0], 0);
        let mut page = &words[1..];
        let mut tokens = Vec::new();
        while let [start, count, rest @ ..] = page {
            let (part, next) = rest.split_at(3 * *count as usize);
            tokens.extend(part.as_chunks::<3>().0.iter().map(|[kind, offset, length]| (*kind, start + offset, *length)));
            page = next;
        }
        assert!(page.is_empty());
        assert!(tokens.contains(&(4, 5, 4)));
        assert!(tokens.contains(&(6, 11, 8)));
        assert_eq!(tokens.last(), Some(&(8, 27, 5)));
        assert_eq!(highlight(0, &[255]), crate::REFUSED_ANSWER);
    }

    #[test]
    fn formatting_preserves_line_numbers_and_indent() {
        assert_eq!(result(format(2, b"\x01\0\0\0\tVStack {\nText(1)\n}")), b"2\nVStack {\n\tText(1)\n}");
        assert_eq!(format(0, b"bad"), crate::REFUSED_ANSWER);
        assert_eq!(format(0, b"\x01\0\0\0\xc3\xa9"), crate::REFUSED_ANSWER);
    }
}
