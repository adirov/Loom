use super::*;
use crate::controls::field::TextEdit;

struct Dictionary;

impl Characters for Dictionary {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>> {
        let mut runs = Vec::new();
        let mut rest = text;
        while let Some(ch) = rest.chars().next() {
            let n = [
                "นี้",
                "รุ่",
                "ນີ້",
                "ມື້",
                "နေ့",
                "នេះ",
                "ດີ",
                "ဒီ",
                "កា",
                "ងៃ",
                "តុ",
                "ថ្",
                "ធា",
                "ល្",
                "អា",
                "\r\n",
                "天\u{e33}",
                "e\u{301}",
                "👍🏽",
                "👨‍👩‍👧",
                "🇫🇷",
                "❤️‍🔥",
                "❤️",
                "1️⃣",
                "2️⃣",
                "1\u{fe0f}",
                "#️⃣",
                "*️⃣",
                "1\u{20e3}",
                "ℹ️",
                "🅰️",
                "©️",
                "™️",
                "🏴󠁧󠁢󠁥󠁮󠁧󠁿",
            ]
            .iter()
            .find(|g| rest.starts_with(**g))
            .map_or(ch.len_utf8(), |s| s.len());
            runs.push(Grapheme {
                bytes: n,
                letter: ch.is_alphabetic(),
                number: ch.is_numeric(),
                decimal: None,
                newline: matches!(ch, '\r' | '\n'),
                whitespace: ch.is_whitespace(),
            });
            rest = &rest[n..];
        }
        Some(Cow::Owned(runs))
    }

    fn dictionary_breaks(&self, s: &str) -> Cow<'_, [usize]> {
        let cuts: &[usize] = match s {
            "我们周末去公园散步" | "我們週末去公園散步" => &[2, 4, 5, 7],
            "我们周末去" => &[2, 4],
            "我们去公园散步" => &[2, 3, 5],
            "我们周末去公园" => &[2, 4, 5],
            "漢字を読む" | "これはすし" | "今天.明天" | "今天_明天" => &[2, 3],
            "พรุ่งนี้เราไปทะเล" => &[5, 8, 11, 13],
            "พรุ่งนี้เรา" => &[5, 8],
            "พรุ่งนี้" | "don't今天" => &[5],
            "ថ្ងៃនេះអាកាសធាតុល្អ" => &[7, 16],
            "ມື້ນີ້ອາກາດດີ" => &[6, 11],
            "ဒီနေ့" | "今天散步" | "公园散步" | "明天散步" | "明天见" | "然后走了" | "𠮷野家"
            | "𠀋𠮷" => &[2],
            "iPhone手机壳" => &[6, 8],
            "iPhoneケース" => &[6],
            "第3章" => &[1, 2],
            "ｶﾀｶﾅで書く" => &[4, 5],
            "她说" | "㐂㐅" | "\u{f900}\u{f901}" => &[1],
            _ if s.len() > 1000 => {
                return Cow::Owned(
                    (0..400)
                        .flat_map(|i| [2, 4, 5, 7, 9].map(|j| i * 9 + j))
                        .collect(),
                );
            }
            _ => &[],
        };
        Cow::Borrowed(cuts)
    }
}

fn map(text: &str) -> WordMap {
    let mut map = WordMap::default();
    map.update_dictionary(&Dictionary, text).unwrap();
    map
}

fn steps(s: &str, forward: bool, windows: bool, clicked: bool) -> Vec<&str> {
    let m = map(s);
    let edit = TextEdit::new(s, 0, true);
    let mut at = if forward { 0 } else { edit.length() };
    let mut parts = Vec::new();
    while at != if forward { edit.length() } else { 0 } {
        let next = if clicked {
            m.dictionary_word(at).end
        } else {
            m.dictionary_step(&edit, at, forward, windows)
        };
        assert!(if forward { next > at } else { next < at }, "{s:?} {at}");
        parts.push(&s[edit.byte(at.min(next))..edit.byte(at.max(next))]);
        at = next;
    }
    if !forward {
        parts.reverse();
    }
    parts
}
fn forward(s: &str) -> Vec<&str> {
    steps(s, true, false, false)
}
fn backward(s: &str) -> Vec<&str> {
    steps(s, false, false, false)
}
fn clicked(s: &str) -> Vec<&str> {
    steps(s, true, false, true)
}

#[test]
fn each_word_is_a_step_and_a_click() {
    let sentences: &[&[&str]] = &[
        &["我们", "周末", "去", "公园", "散步"],
        &["我們", "週末", "去", "公園", "散步"],
        &["漢字", "を", "読む"],
        &["พรุ่ง", "นี้", "เรา", "ไป", "ทะเล"],
        &["ថ្ងៃនេះ", "អាកាសធាតុ", "ល្អ"],
        &["ມື້ນີ້", "ອາກາດ", "ດີ"],
        &["ဒီ", "နေ့"],
        &["iPhone", "手机", "壳"],
        &["iPhone", "ケース"],
        &["今天", "_", "明天"],
        &["第", "3", "章"],
        &["don't", "今天"],
        &["𠮷", "野家"],
        &["ｶﾀｶﾅ", "で", "書く"],
        &["これ", "は", "すし"],
        &["㐂", "㐅"],
        &["𠀋", "𠮷"],
        &["\u{F900}", "\u{F901}"],
    ];
    for &words in sentences {
        let s = words.concat();
        assert_eq!(forward(&s), words);
        assert_eq!(steps(&s, true, true, false), words);
        assert_eq!(backward(&s), words);
        assert_eq!(clicked(&s), words);
    }
}

#[test]
fn marks_belong_to_the_step_beside_them() {
    let text = "她说「明天见」，然后走了。";
    assert_eq!(
        forward(text),
        ["她", "说", "「明天", "见", "」，然后", "走了", "。"]
    );
    assert_eq!(
        backward(text),
        ["她", "说「", "明天", "见」，", "然后", "走了。"]
    );
    assert_eq!(
        clicked(text),
        ["她", "说", "「", "明天", "见", "」，", "然后", "走了", "。"]
    );
    assert_eq!(forward("今天.明天"), ["今天", ".明天"]);
    assert_eq!(backward("今天.明天"), ["今天.", "明天"]);
}
#[test]
fn adjacent_other_words_stay_whole() {
    assert_eq!(forward("שלום 你好 צה\"ל"), ["שלום", " 你好", " צה\"ל"]);
    assert_eq!(backward("مرحبا 今天散步"), ["مرحبا ", "今天", "散步"]);
    assert_eq!(forward("x² 今天"), ["x²", " 今天"]);
    assert_eq!(backward("今天 x²"), ["今天 ", "x²"]);
}
#[test]
fn windows_forward_stops_at_the_next_start() {
    assert_eq!(
        steps("one two  three", true, true, false),
        ["one ", "two  ", "three"]
    );
    assert_eq!(
        steps("  one\tx  ", true, true, false),
        ["  ", "one\t", "x  "]
    );
    assert_eq!(
        steps("one, (two)", true, true, false),
        ["one", ", ", "(", "two", ")"]
    );
    assert_eq!(
        steps("wait... a.b", true, true, false),
        ["wait", "... ", "a.b"]
    );
    assert_eq!(
        steps("one \n\n two\r\n", true, true, false),
        ["one ", "\n", "\n", " ", "two", "\r\n"]
    );
    assert_eq!(
        steps("ok 👍👍 \u{FFFC} yes", true, true, false),
        ["ok ", "👍👍 ", "\u{FFFC} ", "yes"]
    );
    assert_eq!(
        steps("one שלום עולם", true, true, false),
        ["one ", "שלום ", "עולם"]
    );
    assert_eq!(
        steps("今天 明天散步。 ok", true, true, false),
        ["今天 ", "明天", "散步", "。 ", "ok"]
    );
    assert_eq!(steps("พรุ่งนี้ ok", true, true, false), ["พรุ่ง", "นี้ ", "ok"]);
    assert_eq!(
        steps("don't e\u{301}t", true, true, false),
        ["don't ", "e\u{301}t"]
    );
    assert_eq!(forward("one two  three"), ["one", " two", "  three"]);
    let edit = TextEdit::new("one   two", 0, false);
    let m = map(edit.text());
    assert_eq!(
        [1, 3, 4, 7, 9].map(|i| m.dictionary_step(&edit, i, true, true)),
        [6, 6, 6, 9, 9]
    );
}

#[test]
fn caret_inside_a_word_or_letter() {
    let edit = TextEdit::new("我们周末去", 0, false);
    let m = map(edit.text());
    let indices = [0, 1, 2, 3, 4, 5];
    assert_eq!(
        indices.map(|i| m.dictionary_step(&edit, i, true, false)),
        [2, 2, 4, 4, 5, 5]
    );
    assert_eq!(
        indices.map(|i| m.dictionary_step(&edit, i, false, false)),
        [0, 0, 0, 2, 2, 4]
    );
    assert_eq!(
        indices.map(|i| m.dictionary_word(i)),
        [0..2, 0..2, 2..4, 2..4, 4..5, 4..5]
    );
    let edit = TextEdit::new("𠮷野家", 0, false);
    let m = map(edit.text());
    assert_eq!([0, 1].map(|i| m.dictionary_word(i)), [0..2, 0..2]);
    assert_eq!(
        [0, 1, 2].map(|i| m.dictionary_step(&edit, i, true, false)),
        [2, 2, 4]
    );
    assert_eq!(map("天\u{e33}").dictionary_word(0), 0..2);
    let m = map("พรุ่งนี้เรา");
    assert_eq!([0, 3, 4].map(|i| m.dictionary_word(i)), [0..5, 0..5, 0..5]);
    assert_eq!([5, 6, 7].map(|i| m.dictionary_word(i)), [5..8, 5..8, 5..8]);
    let edit = TextEdit::new("𠀋𠮷", 0, false);
    assert_eq!(map(edit.text()).dictionary_step(&edit, 3, false, false), 2);
}

#[test]
fn line_break_and_end_keep_their_rules() {
    let m = map("今天\n明天");
    assert_eq!([2, 5, 99].map(|i| m.dictionary_word(i)), [0..2, 3..5, 3..5]);
    assert_eq!(map("").dictionary_word(0), 0..0);
    assert_eq!(
        map("").dictionary_step(&TextEdit::new("", 0, false), 0, true, false),
        0
    );
    assert_eq!(map("\n今天").dictionary_word(0), 0..0);
}

#[test]
fn long_text_is_cut_like_short_text() {
    let text = "我们周末去公园散步".repeat(400);
    let e = TextEdit::new(&text, 0, false);
    let m = map(&text);
    assert_eq!(e.length(), 3600);
    let r = m.dictionary_word(1803);
    assert_eq!(&text[e.byte(r.start)..e.byte(r.end)], "周末");
    assert_eq!(m.dictionary_step(&e, 1800, true, false), 1802);
    assert_eq!(m.dictionary_step(&e, 3600, false, false), 3598);
}

#[test]
fn double_click_takes_a_word_or_all_spaces() {
    let m = map("don't  公园散步，。");
    assert_eq!(
        [2, 5, 6, 8, 9].map(|i| m.double_click(i)),
        [Some(0..5), Some(5..7), Some(5..7), Some(7..9), Some(9..11)]
    );
    assert_eq!([11, 12, 13].map(|i| m.double_click(i)), [None, None, None]);
    assert_eq!(map("今天\n").double_click(2), None);
}

const PLAIN: &[&str] = &[
    "a",
    "word",
    "Don't",
    "3.14",
    "1,200",
    "_",
    "-",
    " ",
    "  ",
    "\n",
    "\r\n",
    "\t",
    ".",
    "//",
    "@",
    "é",
    "e\u{301}",
    "\u{301}",
    "Привет",
    "ё",
    "שלום",
    "צה\"ל",
    "مرحبا",
    "\u{200d}",
    "\u{200f}",
    "👍🏽",
    "👨‍👩‍👧",
    "🇫🇷",
    "❤️",
    "한국어",
    "안녕",
    "नमस्ते",
    "“",
    "$",
    "\u{ad}",
    "\u{2019}",
    "½",
    "\u{FFFC}",
    "・",
    "฿",
    "๑๒",
];
const WIDE: &[&str] = &[
    "今天",
    "天气很好",
    "。",
    "，",
    "「",
    "」",
    "𠮷",
    "日本語",
    "を",
    "カタカナ",
    "ー",
    "ｶﾅ",
    "สวัสดี",
    "น้ำ",
    "์",
    "๑๒",
    "မြန်မာ",
    "ខ្មែរ",
    "ລາວ",
    "々",
    "・",
];

fn mixed_samples(mut seed: u64, wide: bool, mut visit: impl FnMut(&TextEdit, &WordMap)) {
    let mut draw = |n| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (((seed ^ (seed >> 29)) as u128 * n as u128) >> 64) as usize
    };
    let mut pool = PLAIN.to_vec();
    if wide {
        pool.extend(WIDE);
        pool.extend(WIDE);
    }
    for _ in 0..1000 {
        let s: String = (0..=draw(12)).map(|_| pool[draw(pool.len())]).collect();
        visit(&TextEdit::new(&s, 0, true), &map(&s));
    }
}

#[test]
fn other_texts_keep_their_words() {
    mixed_samples(11, false, |e, m| {
        for i in 0..=e.length() {
            assert_eq!(m.dictionary_word(i), m.word_at(i), "{}", e.text());
            for forward in [true, false] {
                assert_eq!(
                    m.dictionary_step(e, i, forward, false),
                    m.move_word(e.snapped(i), forward),
                    "{}",
                    e.text()
                );
            }
        }
    });
}

#[test]
fn mixed_texts_are_cut_between_letters_and_never_stand_still() {
    mixed_samples(23, true, |e, m| {
        for i in 0..=e.length() {
            let at = e.snapped(i);
            let run = m.word_at(i);
            let word = m.dictionary_word(i);
            let next = m.dictionary_step(e, i, true, false);
            let last = m.dictionary_step(e, i, false, false);
            assert_eq!(word.is_empty(), run.is_empty());
            assert!(run.start <= word.start && word.end <= run.end);
            assert_eq!(word.contains(&i), run.contains(&i));
            assert!(if i == e.length() {
                next == i
            } else {
                i < next && next <= m.move_word(at, true)
            });
            assert!(if i == 0 {
                last == 0
            } else {
                last < i && last >= m.move_word(at, false)
            });
            for edge in [word.start, word.end, next, last] {
                if edge != i && edge < e.length() {
                    assert_eq!(e.grapheme_boundary(&Dictionary, edge, false).unwrap(), edge);
                }
            }
        }
    });
}

#[test]
fn a_run_of_emoji_is_a_word_of_its_own() {
    let mixed = "ab 👍🏽👨‍👩‍👧🇫🇷, cd ❤️";
    for (text, start, forward, end) in [
        ("qqab 😀😀", "qqab 😀😀", false, "qqab "),
        ("qqab 😀😀", "qqab ", false, ""),
        ("😀😀", "😀😀", false, ""),
        ("cd😀", "cd😀", false, "cd"),
        ("one, two", "one", true, "one, two"),
        (mixed, "ab ", true, "ab 👍🏽👨‍👩‍👧🇫🇷"),
        (mixed, "ab 👍🏽👨‍👩‍👧🇫🇷", true, "ab 👍🏽👨‍👩‍👧🇫🇷, cd"),
        (mixed, mixed, false, "ab 👍🏽👨‍👩‍👧🇫🇷, cd "),
        (mixed, "ab 👍🏽👨‍👩‍👧🇫🇷, ", false, "ab "),
    ] {
        let units = |part: &str| part.encode_utf16().count();
        let found = map(text).move_word(units(start), forward);
        assert_eq!(found, units(end), "{text} from {start}");
    }
}

#[test]
fn a_letter_drawn_as_emoji_is_not_part_of_the_word() {
    for emoji in [
        "1️⃣",
        "#️⃣",
        "*️⃣",
        "1\u{20e3}",
        "ℹ️",
        "🅰️",
        "©️",
        "™️",
        "❤️‍🔥",
        "🏴󠁧󠁢󠁥󠁮󠁧󠁿",
        "1️⃣2️⃣#️⃣",
        "👍🏽1️⃣",
    ] {
        for word in ["Shore", "12", "адыгэ", "ӏуащхьэ", "明天", "שלום"] {
            let text = [word, emoji, word].concat();
            let parts = [word, emoji, word];
            assert_eq!(forward(&text), parts);
            assert_eq!(backward(&text), parts);
            assert_eq!(clicked(&text), parts);
            assert_eq!(steps(&text, true, true, false), parts);
        }
        for (text, before) in [
            (format!("Shore {emoji}"), "Shore "),
            (format!("Shore.{emoji}"), "Shore."),
            (emoji.to_owned(), ""),
        ] {
            let m = map(&text);
            let end = text.encode_utf16().count();
            assert_eq!(m.move_word(end, false), before.len(), "{text}");
            assert_eq!(m.move_word(before.len(), true), end, "{text}");
            assert_eq!(m.double_click(end - 1), None, "{text}");
        }
        assert_eq!(forward(&format!("{emoji} Shore")), [emoji, " Shore"]);
    }
    for word in ["a1", "12", "3.14", "a_1", "1\u{fe0f}2", "aℹb"] {
        assert_eq!(forward(word), [word]);
        assert_eq!(backward(word), [word]);
    }
    assert_eq!(forward("a#b*c"), ["a", "#b", "*c"]);
    assert_eq!(clicked("1️⃣,2️⃣"), ["1️⃣,2️⃣"]);
}

#[test]
fn a_double_click_takes_emoji_with_the_signs_beside_them() {
    assert_eq!(map("ab 😀!").word_at(3), 3..6);
}
