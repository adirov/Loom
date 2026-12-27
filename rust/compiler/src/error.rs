use std::fmt;

use crate::text::source_columns;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub offset: usize,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix(pub Vec<Edit>);

#[derive(Clone, Debug, PartialEq)]
pub struct TypeCompletion {
    pub fields: Vec<(String, String)>,
    pub is_enum: bool,
}

impl TypeCompletion {
    pub const MARKER: &str = "@loomCompleteMember";

    pub(crate) fn report(fields: Vec<(String, String)>, is_enum: bool) -> CompileError {
        let mut error = CompileError::new("member completion", 0, 0);
        error.completion = Some(Box::new(Self { fields, is_enum }));
        error
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompileError {
    pub completion: Option<Box<TypeCompletion>>,
    pub message: String,
    pub line: u32,
    pub column: u32,
    pub file: Option<String>,
    pub in_prelude: bool,
    pub strict: bool,
    pub fix: Option<Box<Fix>>,
    pub module_warnings: Option<Box<[CompileError]>>,
    pub(crate) origin: u64,
}

impl CompileError {
    pub fn new(message: impl Into<String>, line: u32, column: u32) -> Self {
        CompileError {
            completion: None,
            message: message.into(),
            line,
            column,
            file: None,
            in_prelude: false,
            strict: false,
            fix: None,
            module_warnings: None,
            origin: 0,
        }
    }

    pub fn excerpt(&self, source: &str, width: usize) -> Option<String> {
        excerpt(source, self.line, self.column, width)
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(info) = &self.completion {
            return write!(f, "TypeCompletion(fields: {:?}, isEnum: {})", info.fields, info.is_enum);
        }
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for CompileError {}

pub fn excerpt(source: &str, line: u32, column: u32, width: usize) -> Option<String> {
    if line == 0 || column == 0 || width < 16 {
        return None;
    }
    let mut current = 1;
    let mut text: Vec<&str> = Vec::new();
    for (start, end) in source_columns(source) {
        let cluster = &source[start as usize..end as usize];
        if crate::lexer::Lexer::is_newline(cluster) {
            if current == line {
                break;
            }
            current += 1;
            continue;
        }
        if current == line {
            text.push(if matches!(cluster, "\t" | "\r") { " " } else { cluster });
        }
        if current > line {
            break;
        }
    }
    if current != line {
        return None;
    }
    let caret = (column as usize - 1).min(text.len());
    let (mut start, mut end) = (0, text.len());
    if text.len() > width {
        start = caret.saturating_sub(width / 2);
        end = text.len().min(start + width);
        start = end.saturating_sub(width);
    }
    let lead = if start > 0 { "…" } else { "" };
    let tail = if end < text.len() { "…" } else { "" };
    let number = line.to_string();
    let gutter = " ".repeat(number.len());
    let shown: String = text[start..end].concat();
    let pad = " ".repeat(caret - start + lead.chars().count());
    Some(format!("{number} | {lead}{shown}{tail}\n{gutter} | {pad}^"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_under_the_column() {
        let source = "Text(\"a\")\n\tButton(1 +)\n";
        assert_eq!(excerpt(source, 2, 12, 96).unwrap(), "2 |  Button(1 +)\n  |            ^");
        assert_eq!(excerpt(source, 9, 1, 96), None);
        assert_eq!(excerpt("a\rb #\r\nc", 1, 5, 96).unwrap(), "1 | a b #\n  |     ^");
    }

    #[test]
    fn long_lines_are_cut_around_the_caret() {
        let source = "x".repeat(200);
        let shown = excerpt(&source, 1, 100, 20).unwrap();
        assert_eq!(shown, format!("1 | …{}…\n  | {}^", "x".repeat(20), " ".repeat(11)));
    }
}
