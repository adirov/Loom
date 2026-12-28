#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, bytes};

pub(crate) fn highlight(paged: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let source = str::from_utf8(input).ok()?;
        let (pages, closed) = loom_code_editor::syntax_pages(source, paged != 0);
        let mut data = Vec::new();
        let mut push = |n: u32| data.extend_from_slice(&n.to_le_bytes());
        push(closed.into());
        for page in pages {
            push(page.start.try_into().ok()?);
            push(page.tokens.len().try_into().ok()?);
            for token in page.tokens {
                push(token.kind as u32);
                push(token.range.location.try_into().ok()?);
                push(token.range.length.try_into().ok()?);
            }
        }
        Some(data)
    })
}

pub(crate) fn format(line: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        let (length, text) = input.split_first_chunk::<4>()?;
        let (indent, source) = str::from_utf8(text).ok()?.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let (source, line) = loom_compiler::formatter::format(source, indent, line.try_into().ok()?);
        let mut data = line.to_string().into_bytes();
        data.push(b'\n');
        data.extend_from_slice(source.as_bytes());
        Some(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(answer: LoomBridgeAnswer) -> Vec<u8> {
        let data = crate::find::<Vec<u8>>(answer.id).unwrap();
        assert!(crate::free(answer.id));
        (*data).clone()
    }

    #[test]
    fn highlight_keeps_utf16_units_and_recovers_past_an_open_quote() {
        let input = "Text(\"🦆\")\n/* ok */\n\"oops\n$state".as_bytes();
        let data = result(highlight(1, input));
        let words: Vec<_> = data.as_chunks::<4>().0.iter().copied().map(u32::from_le_bytes).collect();
        assert_eq!(words[0], 0);
        let mut page = &words[1..];
        let mut tokens = Vec::new();
        while let [start, count, rest @ ..] = page {
            let (part, next) = rest.split_at(3 * *count as usize);
            tokens.extend(part.as_chunks::<3>().0.iter().map(|[kind, offset, length]| (*kind, start + offset, *length)));
            page = next;
        }
        assert!(page.is_empty());
        assert!(tokens.contains(&(4, 5, 4)));
        assert!(tokens.contains(&(6, 11, 8)));
        assert_eq!(tokens.last(), Some(&(8, 27, 5)));
        assert_eq!(highlight(0, &[255]), crate::REFUSED_ANSWER);
    }

    #[test]
    fn formatting_preserves_line_numbers_and_indent() {
        assert_eq!(result(format(2, b"\x01\0\0\0\tVStack {\nText(1)\n}")), b"2\nVStack {\n\tText(1)\n}");
        assert_eq!(format(0, b"bad"), crate::REFUSED_ANSWER);
        assert_eq!(format(0, b"\x01\0\0\0\xc3\xa9"), crate::REFUSED_ANSWER);
    }
}
