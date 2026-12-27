use crate::{Value, json};

type Path<'a> = &'a [String];

const ARRAY: &str = "Array<Any>";
const RECORD: &str = "Dictionary<String, Any>";

pub fn parse(text: &str) -> Result<Vec<Value>, String> {
    if let Err(fault) = (Scan {
        bytes: text.as_bytes(),
        at: 0,
    })
    .document()
    {
        return Err(fault.describe(text.as_bytes()));
    }
    let value = json::read(text.as_bytes(), usize::MAX, 514, false)
        .ok_or_else(|| corrupted("Invalid value", ""))?;
    let mut path = vec![];
    for (i, variant) in items(&value, &path)?.iter().enumerate() {
        path.push(format!("[{i}]"));
        for (key, edits) in fields(variant, &path)?.iter() {
            path.push(format!(".{key}"));
            for (j, edit) in items(edits, &path)?.iter().enumerate() {
                path.push(format!("[{j}]"));
                for (key, text) in fields(edit, &path)?.iter() {
                    if text.as_str().is_none() {
                        path.push(format!(".{key}"));
                        return Err(match text {
                            Value::Null => {
                                missing("String", &path, "Cannot get value of type String")
                            }
                            _ => mismatch("String", text, &path),
                        });
                    }
                }
                path.pop();
            }
            path.pop();
        }
        path.pop();
    }
    Ok(value.as_list().unwrap_or_default().to_vec())
}

fn items<'a>(value: &'a Value, path: Path) -> Result<&'a [Value], String> {
    value.as_list().ok_or_else(|| match value {
        Value::Null => missing(ARRAY, path, "Cannot get unkeyed decoding container"),
        _ => mismatch(ARRAY, value, path),
    })
}

fn fields<'a>(value: &'a Value, path: Path) -> Result<&'a crate::Record, String> {
    value.as_record().ok_or_else(|| match value {
        Value::Null => missing(RECORD, path, "Cannot get keyed decoding container"),
        _ => mismatch(RECORD, value, path),
    })
}

fn place(path: Path) -> String {
    if path.is_empty() {
        return String::new();
    }
    format!(" Path: {}.", path.concat().trim_start_matches('.'))
}

fn missing(kind: &str, path: Path, reason: &str) -> String {
    format!(
        "DecodingError.valueNotFound: Expected value of type {kind}.{} Debug description: {reason} -- found null value instead",
        place(path)
    )
}

fn mismatch(kind: &str, value: &Value, path: Path) -> String {
    let found = match value {
        Value::Bool(_) => "bool",
        Value::String(_) => "a string",
        Value::List(_) => "an array",
        Value::Record(_) => "a dictionary",
        _ => "number",
    };
    format!(
        "DecodingError.typeMismatch: Expected value of type {kind}.{} Debug description: Expected to decode {kind} but found {found} instead.",
        place(path)
    )
}

fn corrupted(message: &str, index: &str) -> String {
    format!(
        "DecodingError.dataCorrupted: Data was corrupted. Debug description: The given data was not valid JSON.. Underlying error: Error Domain=NSCocoaErrorDomain Code=3840 \"{message}\" UserInfo={{NSDebugDescription={message}{index}}}"
    )
}

enum Fault {
    End,
    Character(usize, usize, &'static str),
    Control(usize),
    Escape(usize),
    Depth(usize),
}

impl Fault {
    fn describe(self, bytes: &[u8]) -> String {
        let (index, reason) = match self {
            Self::End => return corrupted("Unexpected end of file", ""),
            Self::Character(at, index, context) => (
                index,
                format!("Unexpected character '{}'{context}", bytes[at] as char),
            ),
            Self::Control(at) => (
                at,
                format!("Unescaped control character '0x{:x}'", bytes[at]),
            ),
            Self::Escape(at) => (
                at,
                format!("Invalid escape sequence '{}'", bytes[at] as char),
            ),
            Self::Depth(at) => (at, "Too many nested arrays or dictionaries".into()),
        };
        let read = &bytes[..(index + 1).min(bytes.len())];
        let line = 1 + read.iter().filter(|b| **b == b'\n').count();
        let column = read.iter().rev().take_while(|b| **b != b'\n').count();
        corrupted(
            &format!("{reason} around line {line}, column {column}."),
            &format!(", NSJSONSerializationErrorIndex={index}"),
        )
    }
}

struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn document(&mut self) -> Result<(), Fault> {
        self.value(0)?;
        match self.next() {
            Ok(_) => Err(self.unexpected(" after top-level value")),
            Err(_) => Ok(()),
        }
    }

    fn unexpected(&self, context: &'static str) -> Fault {
        Fault::Character(self.at, self.at, context)
    }

    fn next(&mut self) -> Result<u8, Fault> {
        while let Some(&byte) = self.bytes.get(self.at) {
            if !matches!(byte, b' ' | b'\n' | b'\r' | b'\t') {
                return Ok(byte);
            }
            self.at += 1;
        }
        Err(Fault::End)
    }

    fn value(&mut self, depth: usize) -> Result<(), Fault> {
        match self.next()? {
            b'"' => self.string(),
            b'[' | b'{' if depth > 512 => Err(Fault::Depth(self.at + 1)),
            b'[' => self.group(b']', " in array", depth),
            b'{' => self.group(b'}', " in object", depth),
            b't' => self.word(b"true", " in expected boolean value"),
            b'f' => self.word(b"false", " in expected boolean value"),
            b'n' => self.word(b"null", " in expected null value"),
            b'-' | b'0'..=b'9' => {
                while matches!(
                    self.bytes.get(self.at),
                    Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
                ) {
                    self.at += 1;
                }
                Ok(())
            }
            _ => Err(self.unexpected("")),
        }
    }

    fn group(&mut self, close: u8, context: &'static str, depth: usize) -> Result<(), Fault> {
        self.at += 1;
        while self.next()? != close {
            if close == b'}' {
                if self.next()? != b'"' {
                    return Err(Fault::Character(self.at, self.at + 1, ""));
                }
                self.string()?;
                if self.next()? != b':' {
                    return Err(self.unexpected(context));
                }
                self.at += 1;
            }
            self.value(depth + 1)?;
            match self.next()? {
                b',' => self.at += 1,
                byte if byte == close => {}
                _ => return Err(self.unexpected(context)),
            }
        }
        self.at += 1;
        Ok(())
    }

    fn word(&mut self, word: &[u8], context: &'static str) -> Result<(), Fault> {
        for expected in word {
            match self.bytes.get(self.at) {
                None => return Err(Fault::End),
                Some(byte) if byte != expected => return Err(self.unexpected(context)),
                _ => self.at += 1,
            }
        }
        Ok(())
    }

    fn string(&mut self) -> Result<(), Fault> {
        self.at += 1;
        let mut fault = None;
        loop {
            match self.bytes.get(self.at).ok_or(Fault::End)? {
                b'"' => break,
                b'\\' => {
                    self.at += 1;
                    let byte = self.bytes.get(self.at).ok_or(Fault::End)?;
                    if !b"\"\\/bfnrtu".contains(byte) {
                        fault.get_or_insert(Fault::Escape(self.at));
                    }
                }
                0..=31 => {
                    fault.get_or_insert(Fault::Control(self.at));
                }
                _ => {}
            }
            self.at += 1;
        }
        self.at += 1;
        fault.map_or(Ok(()), Err)
    }
}
