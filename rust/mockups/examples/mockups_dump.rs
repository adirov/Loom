//! Answers the commands of rust/tools/proof/mockups.py on stdin, one line per answer, the same as the Swift driver does.
use loom_compiler::{Record, Value};
use loom_mockups::{MockupFolder, Presentation, Stamps, changed_names, is_valid_name};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

fn decode(text: &str) -> String {
    if text == "-" {
        return String::new();
    }
    let bytes: Vec<u8> = (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect();
    String::from_utf8(bytes).unwrap()
}

fn encode(text: &str) -> String {
    if text.is_empty() { "-".to_string() } else { text.bytes().map(|b| format!("{b:02x}")).collect() }
}

fn stamps(spec: &str) -> Stamps {
    if spec == "-" {
        return Stamps::new();
    }
    spec.split(',')
        .map(|pair| {
            let (name, seconds) = pair.split_once('@').unwrap();
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.parse().unwrap());
            (decode(name), Some(time))
        })
        .collect()
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

fn main() {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let parts: Vec<&str> = line.split(' ').collect();
        match parts[0] {
            "N" => writeln!(out, "N {}", is_valid_name(&decode(parts[1])) as u8).unwrap(),
            "P" => {
                let flag = (parts[1] != "-").then(|| decode(parts[1]));
                let mut meta = Record::empty();
                if parts[2] != "-" {
                    meta.set("presentation", Value::String(decode(parts[2]).into()));
                }
                let presentation = Presentation::resolve(flag.as_deref(), &meta);
                writeln!(out, "P {} {}", presentation.raw_value(), presentation.screen_presentation()).unwrap();
            }
            "C" => {
                let names = changed_names(&stamps(parts[1]), &stamps(parts[2]));
                let answer: Vec<String> = names.iter().map(|name| encode(name)).collect();
                writeln!(out, "C {}", if answer.is_empty() { "-".to_string() } else { answer.join(",") }).unwrap();
            }
            "L" => {
                let folder = MockupFolder::new(decode(parts[1]));
                for mockup in folder.list() {
                    let data = mockup.data.as_deref().map(name_of).unwrap_or_else(|| "-".to_string());
                    writeln!(out, "M {} {} {}", mockup.name, name_of(&mockup.source), data).unwrap();
                }
                writeln!(out, "L end").unwrap();
            }
            "F" => {
                let folder = MockupFolder::new(decode(parts[1]));
                match folder.mockup(&decode(parts[2])) {
                    Some(mockup) => {
                        let data = mockup.data.as_deref().map(name_of).unwrap_or_else(|| "-".to_string());
                        writeln!(out, "F {} {} {}", mockup.name, name_of(&mockup.source), data).unwrap();
                    }
                    None => writeln!(out, "F -").unwrap(),
                }
            }
            "E" => {
                // The scalars that are valid one-character names, besides the three marks: the ranges of CharacterSet.alphanumerics.
                let mut start: Option<u32> = None;
                for v in 0..=0x10FFFFu32 {
                    let inside = char::from_u32(v).is_some_and(|c| {
                        let text = c.to_string();
                        !matches!(text.as_str(), "-" | "_" | ".") && is_valid_name(&text)
                    });
                    match (inside, start) {
                        (true, None) => start = Some(v),
                        (false, Some(s)) => {
                            writeln!(out, "R {s:x} {:x}", v - 1).unwrap();
                            start = None;
                        }
                        _ => {}
                    }
                }
                if let Some(s) = start {
                    writeln!(out, "R {s:x} 10ffff").unwrap();
                }
            }
            other => panic!("unknown command {other}"),
        }
    }
}
