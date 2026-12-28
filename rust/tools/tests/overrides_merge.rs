//! Ports of `OverrideMergeTests` and the text cases of `OverrideVersioningTests`.

use loom_tools::overrides::merge::{
    MergeResult, changes_between, lines, merge, reverse, unified_diff,
};

fn windows(text: &str) -> String {
    text.replace('\n', "\r\n")
}

fn assert_merge(base: &str, ours: &str, theirs: &str, expected: &str) {
    match merge(base, ours, theirs) {
        MergeResult::Merged(text) => assert_eq!(text.as_bytes(), expected.as_bytes(), "{text:?}"),
        other => panic!("not merged: {other:?}"),
    }
}

fn diff(old: &str, new: &str) -> String {
    unified_diff(old, new, "screen.loom", 3).expect("diff")
}

#[test]
fn unified_diff_and_reverse_round_trip() {
    let (old, new) = ("a\nb\nc\nd\n", "a\nB\nc\nd\ne\n");
    assert_eq!(reverse(&diff(old, new), new).as_deref(), Some(old));
}

#[test]
fn three_way_merge_combines_disjoint_edits_and_reports_conflict() {
    let base = "1\n2\n3\n4\n5\n";
    assert_merge(
        base,
        "one\n2\n3\n4\n5\n",
        "1\n2\n3\n4\nfive\n",
        "one\n2\n3\n4\nfive\n",
    );
    assert_eq!(
        merge(base, "1\nX\n3\n4\n5\n", "1\nY\n3\n4\n5\n"),
        MergeResult::Conflict(1)
    );
}

#[test]
fn merge_keeps_the_line_ends_of_the_own_file() {
    let base = "1\n2\n3\n4\n5\n";
    let ours = "one\n2\n3\n4\n5\n";
    let theirs = "1\n2\n3\n4\nfive\nsix\n";
    let merged = "one\n2\n3\n4\nfive\nsix\n";
    assert_merge(base, ours, theirs, merged);
    assert_merge(
        &windows(base),
        &windows(ours),
        &windows(theirs),
        &windows(merged),
    );
    assert_merge(base, &windows(ours), theirs, &windows(merged));
    assert_merge(&windows(base), ours, &windows(theirs), merged);
    assert_merge(base, ours, &windows(theirs), merged);
    assert_merge(base, &windows(base), theirs, &windows(theirs));
}

#[test]
fn merge_leaves_mixed_line_ends_of_untouched_lines() {
    let base = "1\n2\n3\n4\n5\n6\n7\n";
    assert_merge(
        base,
        "one\r\n2\n3\r\n4\r\n5\n6\r\n7\r\n",
        "1\n2\n3\n4\n5\nsix\n7\n",
        "one\r\n2\n3\r\n4\r\n5\n6\r\n7\r\n"
            .replace('6', "six")
            .as_str(),
    );
    assert_merge(
        base,
        "0\n1\r\n2\n3\n4\r\n5\n6\n7\n",
        "1\n2\n3\n4\n5\n6\nseven\n",
        "0\n1\r\n2\n3\n4\r\n5\n6\nseven\n",
    );
    assert_merge("a\rb\nc\nd\n", "a\rb\nc\nD\n", "A\nc\nd\n", "A\nc\nD\n");
}

#[test]
fn merge_with_a_last_line_without_an_end() {
    assert_merge("a\nb\nc", "A\r\nb\r\nc", "a\nb\nC", "A\r\nb\r\nC");
    assert_merge("a\nb\nc", "A\r\nb\r\nc", "a\nb\nc\nd", "A\r\nb\r\nc\r\nd");
    assert_merge("a\nb\nc\n", "A\r\nb\r\nc\r\n", "a\nb\nc", "A\r\nb\r\nc");
    assert_merge("a\r\nb\r\nc", "a\nb\nc\n", "A\r\nb\r\nc", "A\nb\nc\n");
}

#[test]
fn diff_and_reverse_keep_every_line_end() {
    let texts = [
        "a\nb\nc\nd\n",
        "a\r\nB\r\nc\r\nd\r\n",
        "a\r\nb\nc\r\nD",
        "a\nb\r\nc\r\nd\r",
        "",
    ];
    for old in texts {
        for new in texts {
            let diff = diff(old, new);
            assert_eq!(
                reverse(&diff, new).as_deref().map(str::as_bytes),
                Some(old.as_bytes()),
                "{diff:?}"
            );
        }
    }
    let diff = diff("a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\n");
    assert_eq!(
        lines(&diff)
            .iter()
            .filter(|l| l.starts_with('-') || l.starts_with('+'))
            .count(),
        4
    );
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
}

#[test]
fn diff_round_trips_on_random_edits() {
    let mut random = Random(42);
    let words = ["a", "b", "c", "d", "", "    x", "Text(\"y\")", "}"];
    for _ in 0..300 {
        let count = (random.next() % 40) as usize;
        let mut old: Vec<&str> = (0..count)
            .map(|_| words[(random.next() % words.len() as u64) as usize])
            .collect();
        let mut new = old.clone();
        for _ in 0..random.next() % 6 {
            let operation = random.next() % 3;
            let index = if new.is_empty() {
                0
            } else {
                (random.next() % new.len() as u64) as usize
            };
            match operation {
                0 => new.insert(
                    index.min(new.len()),
                    words[(random.next() % words.len() as u64) as usize],
                ),
                1 => {
                    if !new.is_empty() {
                        new.remove(index);
                    }
                }
                _ => {
                    if !new.is_empty() {
                        new[index] = words[(random.next() % words.len() as u64) as usize];
                    }
                }
            }
        }
        if random.next() % 2 == 0 {
            old.push("");
        }
        let (a, b) = (old.join("\n"), new.join("\n"));
        let diff = diff(&a, &b);
        assert_eq!(reverse(&diff, &b).as_deref(), Some(a.as_str()), "{diff}");
        assert_eq!(merge(&a, &b, &a), MergeResult::Merged(b.clone()));
        assert_eq!(merge(&a, &a, &b), MergeResult::Merged(b.clone()));
        assert_eq!(merge(&a, &b, &b), MergeResult::Merged(b.clone()));
    }
}

#[test]
fn merge_keeps_both_sides_or_reports_a_conflict() {
    let base = (1..=20)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let ours = base.replace("line 3\n", "line three\n");
    let theirs = base.replace("line 15\n", "line fifteen\nline 15b\n");
    let expected = ours.replace("line 15\n", "line fifteen\nline 15b\n");
    assert_eq!(merge(&base, &ours, &theirs), MergeResult::Merged(expected));
    let clash = base.replace("line 3\n", "line III\n");
    assert_eq!(merge(&base, &ours, &clash), MergeResult::Conflict(1));
    let adjacent = base.replace("line 4\n", "line four\n");
    assert_eq!(
        merge(&base, &ours, &adjacent),
        MergeResult::Conflict(1),
        "touching changes are a conflict, like git"
    );
}

#[test]
fn reverse_refuses_a_diff_for_another_text() {
    let diff = unified_diff("a\nb\nc", "a\nB\nc", "x", 3).unwrap();
    assert_eq!(reverse(&diff, "a\nC\nc"), None);
    assert_eq!(reverse("@@ -1,2 +1,1 @@\n x\n", "x"), None);
}

#[test]
fn large_rewrites_are_too_different() {
    let a = (0..3000)
        .map(|n| format!("a{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let b = (0..3000)
        .map(|n| format!("b{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        merge(&a, &b, &a.replace("a1\n", "x\n")),
        MergeResult::TooDifferent
    );
    assert_eq!(changes_between(&a, &b), None);
}

#[test]
fn canonically_equal_lines_are_the_same_line() {
    let precomposed = "caf\u{e9}\nx";
    let decomposed = "cafe\u{301}\nx";
    assert_eq!(changes_between(precomposed, decomposed), Some(vec![]));
}
