use super::{
    characters::{Characters, Clusters},
    field::FieldError,
    keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
};
use std::{borrow::Cow, ffi::CStr};
pub const OTHER_LETTER: u16 = u16::MAX - 1;
pub fn navigation(code: u16) -> Option<&'static str> {
    Some(match code {
        123 => "left",
        124 => "right",
        125 => "down",
        126 => "up",
        53 => "escape",
        116 => "pageUp",
        121 => "pageDown",
        115 => "home",
        119 => "end",
        36 | 76 => "return",
        51 => "delete",
        117 => "forwardDelete",
        49 => "space",
        _ => return None,
    })
}
pub fn code(name: &str) -> Option<u16> {
    Some(match name {
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "escape" => 53,
        "pageup" => 116,
        "pagedown" => 121,
        "home" => 115,
        "end" => 119,
        "enter" => 36,
        "backspace" => 51,
        "delete" => 117,
        "space" => 49,
        "tab" => 48,
        "-" => 27,
        "=" => 24,
        "[" => 33,
        "]" => 30,
        "," => 43,
        "." => 47,
        "/" => 44,
        ";" => 41,
        "'" => 39,
        "`" => 50,
        "\\" => 42,
        "f11" => 103,
        single if single.len() == 1 && single.as_bytes()[0].is_ascii_alphanumeric() => {
            b"asdfhgzxcv bqweryt123465=97-80]ou[ip lj'k;\\,/nm."
                .iter()
                .rposition(|&b| b == single.as_bytes()[0])? as u16
        }
        _ => return None,
    })
}
pub fn digit(code: u16) -> Option<u8> {
    Some(match code {
        29 | 82 => 0,
        18 | 83 => 1,
        19 | 84 => 2,
        20 | 85 => 3,
        21 | 86 => 4,
        23 | 87 => 5,
        22 | 88 => 6,
        26 | 89 => 7,
        28 | 91 => 8,
        25 | 92 => 9,
        _ => return None,
    })
}
pub fn modifier_names(flags: u32) -> impl Iterator<Item = &'static str> {
    [
        (SHIFT, "shift"),
        (COMMAND, "cmd"),
        (OPTION, "option"),
        (CONTROL, "ctrl"),
    ]
    .into_iter()
    .filter_map(move |(bit, name)| (flags & bit != 0).then_some(name))
}
pub fn shortcut<'a>(
    rules: &impl Characters,
    code: u16,
    characters: Option<&'a str>,
    flags: u32,
) -> Result<Option<Cow<'a, str>>, FieldError> {
    if code == 48 {
        return Ok(Some(Cow::Borrowed("tab")));
    }
    if flags & (CONTROL | COMMAND) == 0 {
        return Ok(None);
    }
    if let Some(text) = characters {
        let folded = if text.is_ascii() {
            if text.len() == 1 && text.as_bytes()[0].is_ascii_alphanumeric() {
                let n = text.as_bytes()[0];
                return Ok(Some(if n.is_ascii_uppercase() {
                    Cow::Owned(char::from(n.to_ascii_lowercase()).to_string())
                } else {
                    Cow::Borrowed(text)
                }));
            }
            None
        } else {
            Some(text.to_lowercase())
        };
        if let Some(lower) = folded
            && lower
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && Clusters::new(rules, &lower)?.count() == 1
        {
            return Ok(Some(Cow::Owned(lower)));
        }
    }
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    Ok(digit(code)
        .filter(|_| flags & SHIFT != 0)
        .map(|d| Cow::Borrowed(DIGITS[d as usize])))
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum System {
    Mac,
    Linux,
    Windows,
}
pub fn editor_command(
    platform: System,
    code: u16,
    letter: Option<&str>,
    flags: u32,
) -> Option<&'static str> {
    editor_selector(platform, code, letter, flags)?.to_str().ok()
}

pub fn editor_selector(
    platform: System,
    code: u16,
    letter: Option<&str>,
    flags: u32,
) -> Option<&'static CStr> {
    let main = flags & COMMAND != 0;
    let alt = flags & OPTION != 0;
    let shift = flags & SHIFT != 0;
    let mac = platform == System::Mac;
    let word = alt || main && !mac;
    if main
        && (mac || !alt)
        && let Some(letter) = letter
    {
        for (key, cmd) in [
            ("a", c"selectAll:"),
            ("c", c"copy:"),
            ("x", c"cut:"),
            ("z", if shift { c"redo:" } else { c"undo:" }),
        ] {
            if letter.eq_ignore_ascii_case(key) {
                return Some(cmd);
            }
        }
    }
    const fn selector(bytes: &'static [u8]) -> &'static CStr {
        match CStr::from_bytes_with_nul(bytes) {
            Ok(name) => name,
            Err(_) => panic!("invalid editor selector"),
        }
    }
    macro_rules! movement {
        ($name:literal) => {
            if shift {
                const { selector(concat!($name, "AndModifySelection:\0").as_bytes()) }
            } else {
                const { selector(concat!($name, ":\0").as_bytes()) }
            }
        };
    }
    Some(match navigation(code) {
        Some("left") => {
            if word {
                movement!("moveWordLeft")
            } else if main {
                movement!("moveToLeftEndOfLine")
            } else {
                movement!("moveLeft")
            }
        }
        Some("right") => {
            if word {
                movement!("moveWordRight")
            } else if main {
                movement!("moveToRightEndOfLine")
            } else {
                movement!("moveRight")
            }
        }
        Some("up") => {
            if !main {
                movement!("moveUp")
            } else if platform == System::Windows {
                movement!("moveParagraphBackward")
            } else {
                movement!("moveToBeginningOfDocument")
            }
        }
        Some("down") => {
            if !main {
                movement!("moveDown")
            } else if platform == System::Windows {
                movement!("moveToNextParagraph")
            } else {
                movement!("moveToEndOfDocument")
            }
        }
        Some("home") => {
            if main {
                movement!("moveToBeginningOfDocument")
            } else {
                movement!("moveToBeginningOfLine")
            }
        }
        Some("end") => {
            if main {
                movement!("moveToEndOfDocument")
            } else {
                movement!("moveToEndOfLine")
            }
        }
        Some("pageUp") => movement!("pageUp"),
        Some("pageDown") => movement!("pageDown"),
        Some("return") if !main => c"insertNewline:",
        Some("delete") => {
            if word {
                c"deleteWordBackward:"
            } else if main {
                c"deleteToBeginningOfLine:"
            } else {
                c"deleteBackward:"
            }
        }
        Some("forwardDelete") => {
            if word {
                c"deleteWordForward:"
            } else if main {
                c"deleteToEndOfLine:"
            } else {
                c"deleteForward:"
            }
        }
        _ if code == 48 && flags & (SHIFT | CONTROL | OPTION | COMMAND) == 0 => c"insertTab:",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::characters::AsciiCharacters;
    #[test]
    fn key_names() {
        assert_eq!(navigation(123), Some("left"));
        assert_eq!(navigation(76), Some("return"));
        assert_eq!(navigation(0), None);
        assert_eq!(code("f11"), Some(103));
        assert_eq!(
            shortcut(&AsciiCharacters, 48, None, 0).unwrap().as_deref(),
            Some("tab")
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 40, Some("K"), COMMAND)
                .unwrap()
                .as_deref(),
            Some("k")
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 40, Some("k"), SHIFT)
                .unwrap()
                .as_deref(),
            None
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 40, Some("é"), COMMAND)
                .unwrap()
                .as_deref(),
            None
        );
        assert_eq!(
            modifier_names(CONTROL | SHIFT | COMMAND).collect::<Vec<_>>(),
            ["shift", "cmd", "ctrl"]
        );
    }
    #[test]
    fn shift_with_adigit_key_is_named_by_the_digit() {
        assert_eq!(
            shortcut(&AsciiCharacters, 18, Some("!"), CONTROL | SHIFT)
                .unwrap()
                .as_deref(),
            Some("1")
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 19, Some("@"), COMMAND | SHIFT)
                .unwrap()
                .as_deref(),
            Some("2")
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 18, Some("1"), CONTROL | SHIFT)
                .unwrap()
                .as_deref(),
            Some("1")
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 37, Some("L"), CONTROL | SHIFT)
                .unwrap()
                .as_deref(),
            Some("l")
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 18, Some("!"), SHIFT)
                .unwrap()
                .as_deref(),
            None
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 18, Some("&"), CONTROL)
                .unwrap()
                .as_deref(),
            None
        );
        assert_eq!(
            shortcut(&AsciiCharacters, 27, Some("_"), CONTROL | SHIFT)
                .unwrap()
                .as_deref(),
            None
        );
    }
    fn command(name: &str, flags: u32, system: System) -> Option<&'static str> {
        editor_command(system, code(name).unwrap_or(0), Some(name), flags)
    }
    #[test]
    fn keys_name_their_commands() {
        for platform in [System::Mac, System::Linux, System::Windows] {
            let main = COMMAND;
            let word = if platform == System::Mac {
                OPTION
            } else {
                COMMAND
            };
            assert_eq!(command("left", 0, platform), Some("moveLeft:"));
            assert_eq!(
                command("right", SHIFT, platform),
                Some("moveRightAndModifySelection:")
            );
            assert_eq!(command("left", word, platform), Some("moveWordLeft:"));
            assert_eq!(
                command("right", word | SHIFT, platform),
                Some("moveWordRightAndModifySelection:")
            );
            assert_eq!(command("backspace", 0, platform), Some("deleteBackward:"));
            assert_eq!(
                command("backspace", word, platform),
                Some("deleteWordBackward:")
            );
            assert_eq!(
                command("delete", word, platform),
                Some("deleteWordForward:")
            );
            assert_eq!(command("home", 0, platform), Some("moveToBeginningOfLine:"));
            assert_eq!(command("end", main, platform), Some("moveToEndOfDocument:"));
            assert_eq!(command("enter", 0, platform), Some("insertNewline:"));
            assert_eq!(command("enter", main, platform), None);
            assert_eq!(command("tab", 0, platform), Some("insertTab:"));
            assert_eq!(command("tab", SHIFT, platform), None);
            assert_eq!(command("escape", 0, platform), None);
            assert_eq!(command("a", 0, platform), None);
            assert_eq!(command("a", main, platform), Some("selectAll:"));
            assert_eq!(command("z", main, platform), Some("undo:"));
            assert_eq!(command("z", main | SHIFT, platform), Some("redo:"));
            assert_eq!(command("b", main, platform), None);
        }
        assert_eq!(
            command("left", COMMAND, System::Mac),
            Some("moveToLeftEndOfLine:")
        );
        assert_eq!(
            command("backspace", COMMAND, System::Mac),
            Some("deleteToBeginningOfLine:")
        );
        assert_eq!(
            command("up", COMMAND, System::Mac),
            Some("moveToBeginningOfDocument:")
        );
        assert_eq!(
            command("down", COMMAND, System::Linux),
            Some("moveToEndOfDocument:")
        );
        assert_eq!(
            command("down", COMMAND, System::Windows),
            Some("moveToNextParagraph:")
        );
        assert_eq!(command("a", COMMAND | OPTION, System::Windows), None);
    }
}
