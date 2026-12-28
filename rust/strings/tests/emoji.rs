use loom_strings::{emoji_properties, has_emoji_style, is_emoji};

#[test]
fn emoji_properties_match_table_for_every_unicode_scalar() {
    let ranges: Vec<(u32, u32, u8)> = include_str!("../unicode/emoji-properties.tsv")
        .lines()
        .map(|row| {
            let mut fields = row.split_whitespace();
            let start = fields.next().unwrap().parse().unwrap();
            let end = fields.next().unwrap().parse().unwrap();
            let flags = fields.next().unwrap().parse().unwrap();
            (start, end, flags)
        })
        .collect();
    for letter in '\0'..=char::MAX {
        let scalar = u32::from(letter);
        let at = ranges.partition_point(|&(_, end, _)| end < scalar);
        let expected = ranges
            .get(at)
            .filter(|&&(start, _, _)| start <= scalar)
            .map_or(0, |&(_, _, flags)| flags);
        assert_eq!(emoji_properties(letter), expected, "U+{scalar:04X}");
    }
}

#[test]
fn a_picture_is_an_emoji_and_a_sign_is_not() {
    for text in ["😀", "👍🏽", "🇷🇺", "❤️", "👨‍👩‍👧", "©️", "1️⃣", "#️⃣", "*️⃣", "1\u{20e3}", "ℹ️", "🅰️"]
    {
        assert!(is_emoji(text), "{text}");
    }
    for text in ["", "a", "7", "#", ",", " ", "\u{301}", "©", "❤", "1", "*", "1\u{fe0f}", "a\u{20e3}", "ℹ", "🅰", "字"]
    {
        assert!(!is_emoji(text), "{text}");
    }
}

#[test]
fn a_letter_with_a_skin_tone_keeps_its_own_style() {
    for text in ["1️⃣", "9\u{20e3}", "#️⃣", "*️⃣", "ℹ️", "Ⓜ️", "🅿️", "❤️"] {
        assert!(has_emoji_style(text), "{text}");
    }
    for text in ["", "1", "12", "a🏽", "я🏽", "1🏽", "a\u{fe0f}", "字\u{fe0f}", "é", "😀"] {
        assert!(!has_emoji_style(text), "{text}");
    }
}
