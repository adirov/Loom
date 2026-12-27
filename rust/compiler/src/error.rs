use crate::text::columns;
use std::collections::VecDeque;
use std::fmt;
use std::fmt::Write;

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
    let mut rest = source;
    for _ in 1..line {
        rest = rest.split_once('\n')?.1;
    }
    let caret = column as usize - 1;
    let preferred_start = caret.saturating_sub(width / 2);
    let mut start = 0;
    let mut text = VecDeque::new();
    let mut tail = "";
    for cluster in columns(rest) {
        if crate::lexer::Lexer::is_newline(cluster) {
            break;
        }
        if text.len() == width {
            if start == preferred_start {
                tail = "…";
                break;
            }
            text.pop_front();
            start += 1;
        }
        text.push_back(if matches!(cluster, "\t" | "\r") { " " } else { cluster });
    }
    let lead = if start > 0 { "…" } else { "" };
    let digits = line.ilog10() as usize + 1;
    let pad = (caret - start).min(text.len()) + usize::from(start > 0);
    let bytes = text.iter().map(|c| c.len()).sum::<usize>();
    let mut result = String::with_capacity(2 * digits + 8 + lead.len() + bytes + tail.len() + pad);
    write!(result, "{line} | {lead}").unwrap();
    result.extend(text);
    write!(result, "{tail}\n{:digits$} | {:pad$}^", "", "").unwrap();
    Some(result)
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

    #[test]
    fn diagnostic_window_keeps_the_last_full_width_and_the_final_empty_line() {
        let source = "skip\r\n0123456789ab\tc\rd👩‍💻e\u{301}\r\n";
        assert_eq!(excerpt(source, 2, 1, 16).unwrap(), "2 | 0123456789ab c d…\n  | ^");
        assert_eq!(excerpt(source, 2, 17, 16).unwrap(), "2 | …23456789ab c d👩‍💻e\u{301}\n  |                ^");
        assert_eq!(excerpt(source, 3, u32::MAX, usize::MAX).unwrap(), "3 | \n  | ^");
        assert_eq!(excerpt(source, 4, 1, 96), None);
        assert_eq!(excerpt("a\r", 1, u32::MAX, 16).unwrap(), "1 | a \n  |   ^");
    }

    #[test]
    fn diagnostic_windows_and_utf16_offsets_match_full_column_tables() {
        use crate::text::{source_columns, utf16_column};

        let pieces = [
            "x",
            "()",
            "\t",
            "\r",
            "\r\n",
            "\n",
            "π",
            "日",
            "e\u{301}",
            "\"\u{301}",
            ")\u{302}",
            "👩‍💻",
            "🇲🇩",
            "\u{600}",
            "\u{200d}",
            "0123456789",
            "\u{2028}",
            "  ",
            "\0",
        ];
        let mut seed = 49u64;
        let mut next = |limit: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as usize % limit
        };
        for _ in 0..12_000 {
            let source: String = (0..next(80)).map(|_| pieces[next(pieces.len())]).collect();
            let table = source_columns(&source);
            let column = next(table.len() + 5);
            let end = table.get(column.saturating_sub(1)).map_or(source.len(), |&(start, _)| start as usize);
            assert_eq!(utf16_column(&source, column as u32), source[..end].encode_utf16().count(), "{source:?}");

            let mut lines = vec![Vec::new()];
            for (start, end) in table {
                match &source[start as usize..end as usize] {
                    "\n" | "\r\n" => lines.push(Vec::new()),
                    "\t" | "\r" => lines.last_mut().unwrap().push(" "),
                    c => lines.last_mut().unwrap().push(c),
                }
            }
            let line = 1 + next(lines.len());
            let text = &lines[line - 1];
            let width = 16 + next(30);
            let column = 1 + next(text.len() + 7);
            let caret = (column - 1).min(text.len());
            let end = (caret.saturating_sub(width / 2) + width).min(text.len());
            let start = end.saturating_sub(width);
            let lead = if start == 0 { "" } else { "…" };
            let tail = if end == text.len() { "" } else { "…" };
            let shown = text[start..end].concat();
            let pad = " ".repeat(caret - start + usize::from(start != 0));
            let gutter = " ".repeat(line.to_string().len());
            let expected = format!("{line} | {lead}{shown}{tail}\n{gutter} | {pad}^");
            assert_eq!(excerpt(&source, line as u32, column as u32, width), Some(expected), "{source:?}");
        }
    }
}
