/// A color the editor shows next to a line of Loom source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineColor {
    Token(String),
    Hex(String),
}

const COLOR_MODIFIERS: [&[u8]; 5] = [b"color", b"background", b"fill", b"tint", b"border"];
const IMAGE_CALLS: [&[u8]; 2] = [b"Image", b"RowIcon"];

fn match_bytes(target: &[u8], bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..)?.starts_with(target).then(|| at + target.len())
}

fn skip_whitespace(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let mut at = from;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == 32 || (9..=13).contains(&byte) {
            at += 1;
        } else if byte >= 128 && text.is_char_boundary(at) && text[at..].chars().next().is_some_and(char::is_whitespace) {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        } else {
            break;
        }
    }
    at
}

fn is_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic()
}

fn is_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn identifier(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    if start >= bytes.len() || !is_start(bytes[start]) {
        return None;
    }
    let mut at = start + 1;
    while at < bytes.len() && is_continue(bytes[at]) {
        at += 1;
    }
    Some((text[start..at].to_string(), at))
}

fn modifier_color(text: &str, dot: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let after_dot = dot + 1;
    let after_name = COLOR_MODIFIERS.iter().find_map(|modifier| match_bytes(modifier, bytes, after_dot))?;
    let open = skip_whitespace(text, after_name);
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut at = open + 1;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b')' || byte == b'\n' {
            return None;
        }
        if byte == b'.' {
            if let Some(found) = identifier(text, at + 1) {
                return Some(found);
            }
        }
        at += 1;
    }
    None
}

fn named_color(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let after = match_bytes(b"color", bytes, start)?;
    let colon = skip_whitespace(text, after);
    if bytes.get(colon) != Some(&b':') {
        return None;
    }
    let dot = skip_whitespace(text, colon + 1);
    if bytes.get(dot) != Some(&b'.') {
        return None;
    }
    identifier(text, dot + 1)
}

fn hex_literal(text: &str, quote: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let hash = quote + 1;
    if bytes.get(hash) != Some(&b'#') {
        return None;
    }
    let mut at = hash + 1;
    let mut digits = 0;
    while at < bytes.len() && bytes[at].is_ascii_hexdigit() {
        digits += 1;
        if digits > 8 {
            return None;
        }
        at += 1;
    }
    if (digits == 6 || digits == 8) && bytes.get(at) == Some(&b'"') {
        return Some((text[hash..at].to_string(), at + 1));
    }
    None
}

fn image_call(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let after_name = IMAGE_CALLS.iter().find_map(|name| match_bytes(name, bytes, start))?;
    let open = skip_whitespace(text, after_name);
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut at = skip_whitespace(text, open + 1);
    if let Some(after_label) = match_bytes(b"name", bytes, at) {
        let colon = skip_whitespace(text, after_label);
        if bytes.get(colon) == Some(&b':') {
            at = skip_whitespace(text, colon + 1);
        }
    }
    if bytes.get(at) != Some(&b'"') {
        return None;
    }
    let value = at + 1;
    at = value;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'"' {
            return (at > value).then(|| (text[value..at].to_string(), at + 1));
        }
        if byte == b'\n' || byte == b'\\' {
            return None;
        }
        at += 1;
    }
    None
}

/// The colors a line names: `.color(.accent)`, `color: .accent` and `"#RRGGBB"`.
pub fn color_tokens(line: &str, limit: usize) -> Vec<InlineColor> {
    let bytes = line.as_bytes();
    if !bytes.contains(&b'.') && !bytes.contains(&b'#') {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() && found.len() < limit {
        let hit = match bytes[at] {
            b'.' => modifier_color(line, at).map(|(name, next)| (InlineColor::Token(name), next)),
            b'c' => named_color(line, at).map(|(name, next)| (InlineColor::Token(name), next)),
            b'"' => hex_literal(line, at).map(|(hex, next)| (InlineColor::Hex(hex), next)),
            _ => None,
        };
        match hit {
            Some((color, next)) => {
                found.push(color);
                at = next;
            }
            None => at += 1,
        }
    }
    found
}

/// The names of the pictures a line asks for: `Image("name")` and `RowIcon(name: "name")`.
pub fn image_calls(line: &str, limit: usize) -> Vec<String> {
    let bytes = line.as_bytes();
    if !bytes.contains(&b'I') && !bytes.contains(&b'R') {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() && found.len() < limit {
        if matches!(bytes[at], 73 | 82) {
            if let Some((name, next)) = image_call(line, at) {
                found.push(name);
                at = next;
                continue;
            }
        }
        at += 1;
    }
    found
}
