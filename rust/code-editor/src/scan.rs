use loom_compiler::{SyntaxScan, TokenKind};

#[derive(Clone, Copy, PartialEq)]
enum Region {
    Code,
    Interpolation(u32),
    QuotedString,
    RawString,
    LineComment,
    BlockComment,
}

impl Region {
    fn ends_at_line_break(self) -> bool {
        !matches!(self, Region::RawString | Region::BlockComment)
    }
}

/// Whether the cursor (a UTF-16 offset) is inside a string of Loom source.
pub fn is_in_string(units: &[u16], cursor: usize) -> bool {
    let cursor = cursor.min(units.len());
    let prefix = String::from_utf16_lossy(&units[..cursor]);
    let bytes = prefix.as_bytes();
    let limit = bytes.len();
    let mut stack = vec![Region::Code];
    let mut i = 0;
    while i < limit {
        let c = bytes[i];
        if !matches!(c, 10 | 34 | 40 | 41 | 42 | 47 | 92) {
            i += 1;
            continue;
        }
        let next = if i + 1 < limit { bytes[i + 1] } else { 0 };
        let top = stack[stack.len() - 1];
        if c == 10 && top.ends_at_line_break() {
            stack = vec![Region::Code];
            i += 1;
            continue;
        }
        match top {
            Region::Code | Region::Interpolation(_) => {
                if c == 47 && next == 47 {
                    stack.push(Region::LineComment);
                    i += 2;
                    continue;
                }
                if c == 47 && next == 42 {
                    stack.push(Region::BlockComment);
                    i += 2;
                    continue;
                }
                if c == 34 {
                    if i + 2 < limit && next == 34 && bytes[i + 2] == 34 {
                        stack.push(Region::RawString);
                        i += 3;
                        continue;
                    }
                    stack.push(Region::QuotedString);
                } else if let Region::Interpolation(depth) = top
                    && (c == 40 || c == 41)
                {
                    if c == 40 || depth > 1 {
                        let last = stack.len() - 1;
                        stack[last] = Region::Interpolation(if c == 40 { depth + 1 } else { depth - 1 });
                    } else {
                        stack.pop();
                    }
                }
            }
            Region::QuotedString => {
                if c == 92 {
                    if i + 1 < limit {
                        if next == 40 {
                            stack.push(Region::Interpolation(1));
                        }
                        i += if next == 10 { 1 } else { 2 };
                        continue;
                    }
                } else if c == 34 {
                    stack.pop();
                }
            }
            Region::RawString => {
                if c == 34 && i + 2 < limit && next == 34 && bytes[i + 2] == 34 {
                    stack.pop();
                    i += 3;
                    continue;
                }
            }
            Region::LineComment => {}
            Region::BlockComment => {
                if c == 42 && next == 47 {
                    stack.pop();
                    i += 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    matches!(stack[stack.len() - 1], Region::QuotedString | Region::RawString)
}

/// Whether a Loom source has `import <library>` outside every brace.
pub fn imports(library: &str, source: &str) -> bool {
    if !source.contains("import") {
        return false;
    }
    let tokens = SyntaxScan::new(source, false).tokens;
    let mut depth = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i].kind {
            TokenKind::Symbol("{") => depth += 1,
            TokenKind::Symbol("}") => depth = depth.saturating_sub(1),
            TokenKind::Ident(word) if depth == 0 && word == "import" => {
                if let Some(TokenKind::Ident(name)) = tokens.get(i + 1).map(|token| &token.kind) {
                    let aliased = matches!(tokens.get(i + 2).map(|token| &token.kind), Some(TokenKind::Ident(from)) if from == "from")
                        && matches!(tokens.get(i + 3).map(|token| &token.kind), Some(TokenKind::String(_)));
                    if aliased {
                        i += 4;
                        continue;
                    }
                    if name == library {
                        return true;
                    }
                    i += 2;
                    continue;
                }
                if matches!(tokens.get(i + 1).map(|token| &token.kind), Some(TokenKind::String(_))) {
                    i += 2;
                    continue;
                }
            }
            TokenKind::Ident(word)
                if depth == 0
                    && matches!(word.as_str(), "state" | "let" | "var" | "component" | "on")
                    && matches!(tokens.get(i + 1).map(|token| &token.kind), Some(TokenKind::Ident(_))) =>
            {
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    false
}
