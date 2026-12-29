use std::ops::Range;

pub fn allows(selector: &str, editable: bool, length: usize, speaking: bool) -> Option<bool> {
    Some(match selector {
        "uppercaseWord:"
        | "lowercaseWord:"
        | "capitalizeWord:"
        | "replaceQuotesInSelection:"
        | "replaceDashesInSelection:"
        | "replaceTextInSelection:" => editable && length > 0,
        "startSpeaking:" => length > 0,
        "stopSpeaking:" => speaking,
        "orderFrontSubstitutionsPanel:" | "lookUpInDictionary:" => true,
        _ => return None,
    })
}
pub const MAX_GUESSES: usize = 8;
pub fn guesses<T>(items: &[T]) -> &[T] {
    &items[..items.len().min(MAX_GUESSES)]
}
pub fn valid_lookup(word: &str) -> bool {
    word.chars().any(char::is_alphanumeric)
}
pub fn mapped_run(start: usize, prefix: usize) -> Range<usize> {
    start..start.max(prefix)
}
pub fn replacement_order(ranges: &[Range<usize>], scope: Range<usize>, out: &mut Vec<usize>) {
    out.clear();
    out.extend(ranges.iter().enumerate().filter_map(|(i, r)| {
        (r.is_empty() || scope.start <= r.start && r.end <= scope.end).then_some(i)
    }));
    out.sort_unstable_by_key(|&i| (std::cmp::Reverse(ranges[i].start), i));
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub range: Range<usize>,
    pub update_typing: bool,
}
pub fn adjusted(
    initial: Range<usize>,
    scope: Range<usize>,
    edits: impl IntoIterator<Item = (Range<usize>, usize)>,
) -> Selection {
    let update_typing = initial.is_empty();
    let mut end = scope.end as i128;
    let mut caret = initial.start;
    for (range, replacement) in edits {
        end += replacement as i128 - range.len() as i128;
        if range.end <= caret {
            caret = (caret - range.len()).saturating_add(replacement)
        } else if range.start < caret {
            caret = range.start.saturating_add(replacement)
        }
    }
    let range = if update_typing {
        caret..caret
    } else {
        scope.start..end.clamp(scope.start as i128, usize::MAX as i128) as usize
    };
    Selection {
        range,
        update_typing,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_matrix() {
        for (name, edit, len, speak, allowed) in [
            ("uppercaseWord:", true, 5, false, true),
            ("uppercaseWord:", false, 5, false, false),
            ("replaceQuotesInSelection:", true, 0, false, false),
            ("startSpeaking:", false, 1, false, true),
            ("startSpeaking:", true, 0, false, false),
            ("stopSpeaking:", false, 0, true, true),
            ("stopSpeaking:", false, 10, false, false),
            ("lookUpInDictionary:", false, 0, false, true),
            ("orderFrontSubstitutionsPanel:", false, 0, false, true),
        ] {
            assert_eq!(allows(name, edit, len, speak), Some(allowed))
        }
        assert_eq!(allows("copy:", true, 5, false), None)
    }
    #[test]
    fn guesses_and_lookup() {
        assert_eq!(
            guesses(&(1..=12).collect::<Vec<_>>()),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert!(valid_lookup("Swift6") && valid_lookup("hello!"));
        assert!(!valid_lookup("...---") && !valid_lookup(""));
    }
    #[test]
    fn mapped_range_growth_and_clamp() {
        assert_eq!(mapped_run(3, 7), 3..7);
        assert_eq!(mapped_run(5, 2), 5..5);
    }
    #[test]
    fn descending_indices_inside_scope() {
        let mut out = vec![];
        replacement_order(&[0..3, 2..4, 5..8, 9..13, 10..12], 2..10, &mut out);
        assert_eq!(out, [2, 1]);
    }
    #[test]
    fn adjusted_caret_and_expanded_ranges() {
        assert_eq!(
            adjusted(2..10, 2..10, [(6..8, 5), (2..3, 0)]),
            Selection {
                range: 2..12,
                update_typing: false
            }
        );
        assert_eq!(
            adjusted(10..10, 0..20, [(12..13, 4), (8..12, 1), (2..4, 5)]),
            Selection {
                range: 12..12,
                update_typing: true
            }
        );
        assert_eq!(
            adjusted(10..10, 0..10, [(6..8, 1)]),
            Selection {
                range: 9..9,
                update_typing: true
            }
        );
    }
}
