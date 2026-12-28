#![forbid(unsafe_code)]
use loom_tools::{
    Value, json,
    protocol::Fields,
    runner::{Fonts, drive::tree},
};
use std::{fs, path::Path};

const SWIFT: &str = include_str!("swift.txt");

#[test]
fn every_answer_is_the_one_of_swift() {
    let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tree");
    let cases: Vec<_> = SWIFT.split("=== ").skip(1).collect();
    assert_eq!(cases.len(), 18);
    for case in cases {
        let (words, expected) = case.split_once('\n').unwrap();
        let mut words: Vec<_> = words.trim_end().split('|').map(str::to_owned).collect();
        words[0] = pages.join(&words[0]).to_str().unwrap().to_owned();
        let answer = tree(&words, Fonts::Fixed).unwrap_or_else(|reason| format!("error: {reason}"));
        assert!(
            answer.lines().eq(expected.lines()),
            "{words:?}\n{answer}\n{expected}"
        );
    }
}

#[test]
fn a_long_text_is_cut_after_256_characters() {
    let folder = std::env::temp_dir().join(format!("loom-tree-long-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("long.loom");
    let family = "👩‍👩‍👧";
    fs::write(&file, format!("Text(\"{}\")", family.repeat(300))).unwrap();
    let words = [file.to_str().unwrap(), "--json", "--tokens", "64000"].map(str::to_owned);
    let answer = json::parse(&tree(&words, Fonts::Fixed).unwrap()).unwrap();
    fs::remove_dir_all(folder).unwrap();
    let rows = answer.field("elements").as_list().unwrap();
    let texts: Vec<_> = rows
        .iter()
        .filter_map(|row: &Value| row.string("text"))
        .collect();
    assert_eq!(texts, [family.repeat(256)]);
}
