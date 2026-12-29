use crate::{check::Environment, files};
use std::{collections::HashMap, path::Path};

pub fn telegram(repo: &Path) -> HashMap<String, String> {
    let path = repo.join("Telegram-Mac/en.lproj/Localizable.strings");
    load(&path).unwrap_or_default()
}
pub fn load(path: &Path) -> Result<HashMap<String, String>, String> {
    decode(&files::bytes(path, 16 << 20, false)?)
        .ok_or_else(|| format!("{}: invalid strings", path.display()))
}

pub(crate) fn load_nearby(screen: &Path, env: &mut Environment) -> Result<(), String> {
    if env.trust != loom_compiler::Trust::App || !env.strings.is_empty() {
        return Ok(());
    }
    for folder in screen.ancestors().skip(1).take(4) {
        for name in ["Localizable.strings", "assets/Localizable.strings"] {
            let path = folder.join(name);
            if path.is_file() {
                env.strings = load(&path)?;
                return Ok(());
            }
        }
    }
    Ok(())
}

fn decode(bytes: &[u8]) -> Option<HashMap<String, String>> {
    let text;
    let source = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let le = bytes[0] == 0xff;
        let (units, []) = bytes[2..].as_chunks::<2>() else {
            return None;
        };
        text = char::decode_utf16(units.iter().map(|&b| {
            if le {
                u16::from_le_bytes(b)
            } else {
                u16::from_be_bytes(b)
            }
        }))
        .collect::<Result<String, _>>()
        .ok()?;
        &text
    } else {
        std::str::from_utf8(bytes)
            .ok()?
            .trim_start_matches('\u{feff}')
    };
    let mut rest = source;
    let mut strings = HashMap::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if rest.starts_with("//") {
            rest = rest.split_once('\n').map_or("", |(_, s)| s);
            continue;
        }
        if let Some(after) = rest.strip_prefix("/*") {
            rest = after.split_once("*/")?.1;
            continue;
        }
        let key = quoted(&mut rest)?;
        rest = rest.trim_start().strip_prefix('=')?.trim_start();
        let value = quoted(&mut rest)?;
        rest = rest.trim_start().strip_prefix(';')?;
        strings.insert(key, value);
    }
    Some(strings)
}

fn hex_unit(text: &mut &str) -> Option<u16> {
    let value = u16::from_str_radix(text.get(..4)?, 16).ok()?;
    *text = &text[4..];
    Some(value)
}

fn quoted(source: &mut &str) -> Option<String> {
    let mut text = source.strip_prefix('"')?;
    let mut output = String::new();
    loop {
        let i = text.find(['"', '\\'])?;
        output.push_str(&text[..i]);
        let quote = text.as_bytes()[i] == b'"';
        text = &text[i + 1..];
        if quote {
            *source = text;
            return Some(output);
        }
        let c = text.chars().next()?;
        text = &text[c.len_utf8()..];
        output.push(match c {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'U' => {
                let first = hex_unit(&mut text)?;
                if let Some(c) = char::from_u32(u32::from(first)) {
                    c
                } else {
                    text = text.strip_prefix("\\U")?;
                    char::decode_utf16([first, hex_unit(&mut text)?])
                        .next()?
                        .ok()?
                }
            }
            _ => c,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_utf16_pairs_in_keys_and_values_keep_the_table_readable() {
        let source = r#""key\UD800\UDC00" = "a\UD83D\UDE03\UDBFF\UDFFFz"; "ok" = "known";"#;
        let strings = decode(source.as_bytes()).unwrap();
        assert_eq!(strings["key\u{10000}"], "a😃\u{10ffff}z");
        assert_eq!(strings["ok"], "known");
    }

    #[test]
    fn invalid_utf16_escapes_still_refuse_the_table() {
        for value in [
            r"\UD800",
            r"\UDC00",
            r"\UDC00\UD800",
            r"\UD800\U0041",
            r"\UD800\UDE0",
            r"\UD800\UZZZZ",
        ] {
            assert!(decode(format!(r#""key" = "{value}";"#).as_bytes()).is_none());
        }
    }

    #[test]
    fn accepts_both_orders_and_escaped_strings() {
        let text = "/* ignored */ \"a\" = \"ok\";\n// title\n\"a\" = \"Привет\\n\\\"🙂\\\"\";";
        for bytes in [
            text.as_bytes().to_owned(),
            format!("\u{feff}{text}")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect(),
            format!("\u{feff}{text}")
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect(),
        ] {
            assert_eq!(decode(&bytes).unwrap()["a"], "Привет\n\"🙂\"")
        }
        assert!(decode(&[0xfe, 0xff, 0x20]).is_none());
    }
}
