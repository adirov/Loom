#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use loom_compiler::{parse, syntax_errors, utf16_column};

fn places(source: &str) -> Vec<(u32, u32)> {
    syntax_errors(source, false).iter().map(|e| (e.line, e.column)).collect()
}

#[test]
fn every_mistake_is_found_once() {
    let source = "\
state a =
state b = 1
component Row(title {
    Text(title)
}
VStack {
    Text(\"a\" \"b\")
    Text(\"c\").padding(8)
    if b == { Text(\"d\") }
    Button(\"e\") {
        b = = 2
        b = 3
        b ++
    }
    Text(\"f\").onTap { b. }
    Text(\"g\")
}
on go(x) { b = }
";
    assert_eq!(places(source), [(2, 9), (3, 21), (7, 14), (9, 13), (11, 13), (13, 11), (15, 24), (18, 16)]);
    assert!(places("VStack { Text(\"a\") }").is_empty());
}

#[test]
fn an_open_bracket_does_not_hide_what_follows() {
    assert_eq!(places("VStack {\n    Text(\"a\"\n    Text(\"b\")\n    Text(c d)\n}"), [(3, 5), (4, 12)]);
    assert_eq!(places("VStack {\n    Text(\"a\n    Text(b c)\n}"), [(2, 10), (3, 5), (3, 12)]);
    assert_eq!(places("VStack {\n    Text(\"a)\n    Text(\"b\")\n}"), [(2, 10), (3, 5)]);
    assert_eq!(places("state a = [1, 2\nstate b = (3\nVStack { }"), [(2, 1), (3, 1)]);
    assert_eq!(places("VStack {\n    Text(\"a\")\n"), [(3, 1)]);
}

#[test]
fn a_column_is_turned_into_utf16() {
    assert_eq!(utf16_column("Text(\"😀\", b)", 1), 0);
    assert_eq!(utf16_column("Text(\"😀\", b)", 8), 8);
    assert_eq!(utf16_column("ab", 9), 2);
}

fn pages(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            pages(&path, found);
        } else if path.extension().is_some_and(|e| e == "loom") {
            found.push(path);
        }
    }
}

#[test]
fn broken_pages_agree_with_the_parser() {
    let mut found = Vec::new();
    pages(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"), &mut found);
    assert!(found.len() > 20);
    let mut seed = 7_u64;
    let mut random = |limit: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % limit.max(1)
    };
    for path in found {
        let source = std::fs::read_to_string(&path).unwrap();
        let chars: Vec<char> = source.chars().take(4000).collect();
        for _ in 0..12 {
            let mut broken = chars.clone();
            for _ in 0..1 + random(3) {
                let at = random(broken.len());
                match random(3) {
                    0 => _ = broken.drain(at..(at + random(8)).min(broken.len())),
                    1 => broken.insert(at, ['{', '}', '(', ')', '"', '.', ',', '#', '\n'][random(9)]),
                    _ => broken.truncate(at),
                }
            }
            let text: String = broken.into_iter().collect();
            let errors = syntax_errors(&text, false);
            assert_eq!(parse(&text).is_ok(), errors.is_empty(), "{}\n{text}", path.display());
        }
    }
}
