use super::{Issue, Report};
use loom_compiler::{Lexer, TokenKind};
use std::{collections::HashMap, path::Path};

pub(super) fn check(
    source: &str,
    file: &Path,
    strings: &HashMap<String, String>,
    report: &mut Report,
) {
    if strings.is_empty() || !(source.contains("l10n") || source.contains("tr")) {
        return;
    }
    let Ok(tokens) = Lexer::new(source, 0, 1).tokens() else {
        return;
    };
    let mut stack = vec![(tokens, 0)];
    while let Some((tokens, cursor)) = stack.last_mut() {
        let i = *cursor;
        let Some(token) = tokens.get(i) else {
            stack.pop();
            continue;
        };
        *cursor += 1;
        if let TokenKind::String(text) = &token.kind {
            let inner = text
                .split('\u{1}')
                .skip(1)
                .zip(&token.interpolations)
                .filter_map(|(part, loc)| {
                    let expr = part.split('\u{2}').next()?;
                    Lexer::new(expr, 0, loc.line).tokens().ok().map(|t| (t, 0))
                })
                .collect::<Vec<_>>();
            stack.extend(inner.into_iter().rev());
            continue;
        }
        let TokenKind::Ident(name) = &token.kind else {
            continue;
        };
        if !matches!(name.as_str(), "l10n" | "tr" | "l10nPlural")
            || i > 0 && tokens[i - 1].kind == TokenKind::Symbol(".")
        {
            continue;
        }
        let [open, literal, end, ..] = &tokens[i + 1..] else {
            continue;
        };
        let TokenKind::String(key) = &literal.kind else {
            continue;
        };
        if open.kind != TokenKind::Symbol("(")
            || !matches!(end.kind, TokenKind::Symbol(")" | ","))
            || key.contains('\u{1}')
        {
            continue;
        }
        let plural;
        let key = if name == "l10nPlural" && !key.ends_with("_other") {
            plural = format!("{key}_other");
            &plural
        } else {
            key
        };
        if !strings.contains_key(key) {
            let mut issue = Issue::new(file, "error", format!("unknown localization key {key}"));
            issue.line = Some(token.loc.line);
            report.issues.push(issue);
        }
    }
}
