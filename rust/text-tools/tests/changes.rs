use loom_text_tools::{Kind, Run, Window, clusters, is_space_unit, pairs, pairs_in, unit_window, window};
use std::ops::Range;

type Place = (usize, usize);

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn composition_preserves_the_committed_span_even_when_only_attributes_changed() {
    let same = units("かなかな");
    assert_eq!(unit_window(&same, &same, Some(1..3)), Window { old: 1..3, new: 1..3 });
    assert_eq!(unit_window(&same, &same, None), Window { old: 4..4, new: 4..4 });
    let short = units("かな");
    assert_eq!(unit_window(&short, &same, Some(0..2)), Window { old: 0..0, new: 0..2 });
    assert_eq!(unit_window(&same, &short, Some(0..0)), Window { old: 0..2, new: 0..0 });
}

#[test]
fn composition_compares_code_units_without_expanding_to_clusters() {
    let old = units("a\u{301}🙂z");
    let new = units("a\u{300}🙃z");
    assert_eq!(unit_window(&old, &new, Some(2..3)), Window { old: 1..4, new: 1..4 });
    assert_eq!(unit_window(&old, &units("a\u{301}🙃z"), None), Window { old: 3..4, new: 3..4 });
    assert_eq!(unit_window(&[], &new, None), Window { old: 0..0, new: 0..5 });
}

fn paired(old: &[u16], new: &[u16]) -> Vec<Place> {
    let found = pairs(old, new);
    (0..old.len()).filter_map(|at| Some((at, found.get(at)?))).collect()
}

fn letters(text: &[u16], range: Range<usize>) -> Vec<Place> {
    clusters(text, range).into_iter().map(|(range, _)| (range.start, range.end)).collect()
}

fn singles(range: Range<usize>) -> Vec<Place> {
    range.map(|at| (at, at + 1)).collect()
}

struct Random(u64);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }
}

#[test]
fn letters_that_stay_are_paired() {
    let cases: [(&str, &str, &[Place]); 5] = [
        ("да нет да", "да нет, да", &[(0, 0), (1, 1), (3, 3), (4, 4), (5, 5), (7, 8), (8, 9)]),
        ("one two", "one twx", &[(0, 0), (1, 1), (2, 2), (4, 4), (5, 5)]),
        ("1,234 a", "1,235 a", &[(0, 0), (1, 1), (2, 2), (3, 3), (6, 6)]),
        ("", "a", &[]),
        ("\u{37E}x", ";x", &[(0, 0), (1, 1)]),
    ];
    for (old, new, expected) in cases {
        assert_eq!(paired(&units(old), &units(new)), expected, "{old}");
    }
}

#[test]
fn one_changed_letter_keeps_both_edges_and_a_single_word_can_still_move() {
    assert_eq!(paired(&units("e\u{301}3f"), &units("é4f")), [(0, 0), (3, 2)]);
    assert_eq!(paired(&units("3"), &units("1 3 2")), [(0, 2)]);
    assert_eq!(paired(&units("1 3 2"), &units("3")), [(2, 0)]);
}

#[test]
fn the_shared_word_is_paired_at_40000_cells_but_not_at_40001() {
    let words = |n: usize, letter: &str| {
        let mut words = vec![letter; n];
        words[1] = "x";
        units(&words.join(" "))
    };
    assert_eq!(paired(&words(200, "a"), &words(200, "b")), [(2, 2)]);
    assert!(paired(&words(181, "a"), &words(221, "b")).is_empty());
}

#[test]
fn one_word_in_two_spellings_is_paired_as_far_as_both_go() {
    let (joined, split) = (units("\u{16D68}"), units("\u{16D67}\u{16D67}"));
    assert_eq!(paired(&joined, &split), [(0, 0)]);
    assert_eq!(paired(&split, &joined), [(0, 0)]);
    let words = ["café", "привет", "мир", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    for count in [3, 8, 9, 12] {
        let kept = words[..count].join(" ");
        let old = units(&format!("old {kept} gone"));
        let new = units(&format!("fresh start {kept} added here").replace('é', "e\u{301}"));
        let found = pairs(&old, &new);
        for word in &words[..count] {
            let place = |text: &[u16]| {
                let word: Vec<u16> = word.encode_utf16().take(3).collect();
                text.windows(word.len()).position(|part| part == word)
            };
            assert_eq!(found.get(place(&old).unwrap()), place(&new), "{word} of {count}");
        }
    }
}

#[test]
fn a_part_of_a_text_gets_no_letter_from_outside() {
    let text = units("ab 👍🏽 cd 🇷🇺 ef");
    assert_eq!(letters(&text, 3..7), [(3, 7)]);
    assert_eq!(letters(&text, 8..15), [(8, 9), (9, 10), (10, 11), (11, 15)]);
    assert_eq!(letters(&units("\u{10400}\u{34F}B c"), 3..6), singles(3..6));
    assert_eq!(letters(&units("e\u{301}x"), 1..3), singles(1..3));
    assert_eq!(letters(&units("ae\u{301}"), 0..2), singles(0..2));
    assert_eq!(letters(&units("👍a"), 1..3), singles(1..3));
    assert_eq!(letters(&units("a\r\nb"), 0..4), singles(0..4));
}

#[test]
fn letters_are_joined_as_the_system_joins_them() {
    let cases: [(&str, &[Place]); 8] = [
        ("\u{F862}ABCDE", &[(0, 5), (5, 6)]),
        ("a🇺🇦\u{301}🇺🇦", &[(0, 1), (1, 5), (3, 6), (6, 10)]),
        ("👩\u{200D}💻x", &[(0, 5), (5, 6)]),
        ("한\u{1100}\u{1161}\u{11A8}", &[(0, 1), (1, 4)]),
        ("क\u{94D}षि", &[(0, 4)]),
        ("\u{600}👍", &[(0, 3)]),
        ("x\u{E33}", &[(0, 1), (1, 2)]),
        ("❤\u{FE0F}\u{200D}🔥", &[(0, 5)]),
    ];
    for (text, expected) in cases {
        let text = units(text);
        assert_eq!(letters(&text, 0..text.len()), expected, "{text:x?}");
    }
}

#[test]
fn spaces_words_and_marks_are_told_apart() {
    let text = units("a1\u{A0}\u{200B}é。\u{17000}日");
    let kinds: Vec<_> = clusters(&text, 0..text.len()).into_iter().map(|(_, kind)| kind).collect();
    use Kind::{Mark, Space, Word};
    assert_eq!(kinds, [Word, Word, Space, Space, Word, Mark, Mark, Word]);
    assert!(is_space_unit(&text, 3));
    assert!(!is_space_unit(&text, 4));
}

#[test]
fn the_last_of_two_letters_at_one_place_is_paired() {
    let text = [0xF862; 9];
    assert_eq!(letters(&text, 5..9), [(5, 6), (5, 7), (5, 8), (5, 9)]);
    let found = pairs_in(&text, &text, &Window { old: 5..9, new: 5..9 });
    assert_eq!(found.runs(), [Run { old: 5, new: 5, count: 1 }]);
}

#[test]
fn the_changed_part_starts_and_ends_between_words() {
    let (old, new) = (units("send it, now"), units("send that, now"));
    assert_eq!(window(&old, &new, false), Window { old: 5..7, new: 5..9 });
    assert_eq!(window(&old, &new, true), Window { old: 5..8, new: 5..10 });
    assert_eq!(window(&old, &old, false), Window { old: 12..12, new: 12..12 });
    let found = pairs_in(&old, &new, &Window { old: 0..7, new: 0..9 });
    assert_eq!((found.get(0), found.get(3), found.get(8)), (Some(0), Some(3), None));
}

#[test]
fn three_thousand_edits_give_the_pairs_recorded_from_swift() {
    let ranges = [
        0..=0x7E,
        0xA0..=0xAC,
        0xAE..=0x2FF,
        0x370..=0x482,
        0x48A..=0x52F,
        0x2010..=0x2027,
        0x2030..=0x205E,
        0x20A0..=0x20BF,
        0x2116..=0x2116,
    ];
    let plain: Vec<u16> = ranges.into_iter().flatten().collect();
    let common = ["👍", "🔥", "😀", "🎉", "❤", "中", "한", "\n"];
    let text = |random: &mut Random, parts: usize| {
        let mut text = Vec::new();
        for _ in 0..parts {
            if random.below(25) == 0 {
                text.extend(common[random.below(common.len())].encode_utf16());
            } else {
                let count = if random.below(3) == 0 { plain.len() } else { 127 };
                text.push(plain[random.below(count)]);
            }
        }
        text
    };
    let (mut random, mut hash) = (Random(9), 14_695_981_039_346_656_037_u64);
    let mut mix = |value: u64| hash = (hash ^ value).wrapping_mul(1_099_511_628_211);
    for round in 0..3000 {
        let count = 1 + random.below(if round % 10 == 0 { 400 } else { 40 });
        let old = text(&mut random, count);
        let mut new = old.clone();
        for _ in 0..1 + random.below(4) {
            let at = random.below(new.len() + 1);
            let count = random.below(6);
            let inserted = text(&mut random, count);
            let dropped = random.below(5).min(new.len() - at);
            new.splice(at..at + dropped, inserted);
        }
        for (old, new) in paired(&old, &new) {
            mix(old as u64);
            mix(new as u64);
        }
        mix(u64::MAX);
    }
    assert_eq!(hash, 0x934d_b075_527e_a916);
}

#[test]
fn hostile_texts_end() {
    let parts = ["\u{301}", "\u{200D}", "\u{200C}", "\u{600}", "क\u{94D}", "\u{1100}", "\u{F860}", "👩\u{200D}", "a "];
    let chains = ["\u{E33}\u{903}\u{200D}", "\u{11A5}"].map(|part| part.repeat(50_000));
    let accents = "\u{11A5}".repeat(50_000) + &"\u{301}".repeat(50_000);
    let texts = parts.map(|part| (part.repeat(50_000), 2)).into_iter();
    for (text, share) in texts.chain(chains.map(|text| (text, 1))).chain([(accents, 2)]) {
        let old = units(&text);
        let mut new = old.clone();
        new.insert(old.len() / share - 1, 0x78);
        let found = pairs(&old, &new);
        assert!(found.runs().iter().all(|run| ((run.old + run.count) as usize) <= old.len()));
        assert!(window(&new, &old, true).old.end <= new.len());
    }
}

#[test]
fn marks_stay_with_the_letters_of_every_script() {
    let cases: [(&str, &[usize]); 12] = [
        ("ที่นี่", &[3, 3]),
        ("กำ", &[1, 1]),
        ("ນ້ຳ", &[2, 1]),
        ("हिन्दी", &[2, 4]),
        ("क़लम", &[2, 1, 1]),
        ("বাংলা", &[3, 2]),
        ("தமிழ்", &[1, 2, 2]),
        ("မြန်မာ", &[2, 4]),
        ("ខ្មែរ", &[4, 1]),
        ("བོད", &[2, 1]),
        ("ქართული", &[1; 7]),
        ("አማርኛ", &[1; 4]),
    ];
    for (text, expected) in cases {
        let units = units(text);
        let found = clusters(&units, 0..units.len());
        assert_eq!(found.iter().map(|(range, _)| range.len()).collect::<Vec<_>>(), expected, "{text}");
        assert!(found.iter().all(|&(_, kind)| kind == Kind::Word), "{text}");
        assert_eq!(pairs(&units, &units).runs().iter().map(|run| run.count as usize).sum::<usize>(), expected.len());
    }
}
