use crate::{CompileError, Lexer, TokenKind};

pub fn scan(
    source: &str,
    mut found: impl FnMut(&str, u32),
    mut imported: impl FnMut(&str),
) -> Result<(), CompileError> {
    let tokens = Lexer::new(source, 0, 1).tokens()?;
    for pair in tokens.windows(2) {
        if let (TokenKind::Ident(name), TokenKind::Ident(library)) = (&pair[0].kind, &pair[1].kind)
            && name == "import"
        {
            imported(library);
        }
    }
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
        found(key, token.loc.line);
    }
    Ok(())
}
