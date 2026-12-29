pub fn plain(unit: u16) -> bool {
    matches!(unit, 0x20..=0x7e | 0xa0..=0xac | 0xae..=0x2ff | 0x400..=0x481 | 0x2010..=0x2027)
}

pub fn keeps_glyphs(bytes: &[u8], borders: &[isize]) -> bool {
    if borders.iter().any(|&b| b <= 0 || b as usize >= bytes.len()) {
        return false;
    }
    if bytes.iter().all(|b| (0x20..=0x7e).contains(b)) {
        return true;
    }
    let Ok(text) = str::from_utf8(bytes) else { return false };
    let mut sorted;
    let mut remaining = if borders.is_sorted() {
        borders
    } else {
        sorted = borders.to_vec();
        sorted.sort_unstable();
        &sorted
    };
    let mut left_to_right = false;
    let mut previous = 0;
    let mut units = text.encode_utf16().enumerate().peekable();
    while let Some((index, unit)) = units.next() {
        while remaining.first() == Some(&(index as isize)) {
            if !plain(previous) || !plain(unit) {
                return false;
            }
            remaining = &remaining[1..];
        }
        match unit {
            0x0a => left_to_right = false,
            0x41..=0x5a | 0x61..=0x7a | 0xc0..=0xd6 | 0xd8..=0xf6 | 0xf8..=0x24f | 0x400..=0x481 => {
                left_to_right = true
            }
            0x200d if previous >= 0x2600 && units.peek().is_some_and(|&(_, next)| next >= 0x2600) => {}
            0..=0x1f
            | 0x7f..=0x9f
            | 0xad
            | 0x300..=0x36f
            | 0x483..=0x489
            | 0x61c
            | 0x180e
            | 0x200b..=0x200f
            | 0x2028..=0x202e
            | 0x2060..=0x206f
            | 0x20d0..=0x20ff
            | 0xfeff
            | 0xfff9..=0xfffc => return false,
            0x590..=0x8ff | 0xd802 | 0xd803 | 0xd83a | 0xd83b | 0xfb1d..=0xfdff | 0xfe70..=0xfefe if !left_to_right => {
                return false;
            }
            _ => {}
        }
        previous = unit;
    }
    remaining.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_interior_plain_edges_can_change_ink() {
        assert!(keeps_glyphs(b"Station Hall", &[6, 3, 3]));
        assert!(keeps_glyphs("Привет мир".as_bytes(), &[6, 3, 3]));
        for border in [-1, 0, 12, isize::MAX] {
            assert!(!keeps_glyphs(b"Station Hall", &[border]));
        }
        assert!(!keeps_glyphs("Привет".as_bytes(), &[6]));
        assert!(!keeps_glyphs("ab中".as_bytes(), &[2]));
        assert!(!keeps_glyphs("a\nb".as_bytes(), &[2]));
    }

    #[test]
    fn a_new_line_resets_direction_and_marks_disallow_reuse() {
        assert!(keeps_glyphs("hi عندما".as_bytes(), &[1]));
        assert!(!keeps_glyphs("hi\nعندما".as_bytes(), &[1]));
        for text in ["cafe\u{301}", "a\u{ad}b", "a\u{61c}b", "a\u{200d}b", "a\0b"] {
            assert!(!keeps_glyphs(text.as_bytes(), &[]));
        }
    }

    #[test]
    fn borders_count_utf16_units_and_cannot_split_emoji() {
        let text = "👨‍👩 hi there".as_bytes();
        assert!(keeps_glyphs(text, &[6, 9]));
        for border in 1..=5 {
            assert!(!keeps_glyphs(text, &[border]));
        }
    }
}
