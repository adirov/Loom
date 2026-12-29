use super::{
    LoomBridgeAnswer, bytes,
    input::{integer, list, number, packet, text},
};
use loom_runtime::{
    environment::{Adjustment, Blend, Color, hsl},
    session::Input,
};
use std::io::{self, Write};

fn encode(out: &mut impl Write, color: &Color<'_>) -> io::Result<()> {
    match color {
        Color::Token(s) => {
            out.write_all(&[0])?;
            out.write_all(&(s.len() as u32).to_le_bytes())?;
            out.write_all(s.as_bytes())
        }
        Color::Rgba(value) => {
            out.write_all(&[1])?;
            out.write_all(&value.to_le_bytes())
        }
        Color::Pair(pair) => {
            out.write_all(&[2])?;
            encode(out, &pair.0)?;
            encode(out, &pair.1)
        }
        Color::Adjust(inner, kind, weight) => {
            out.write_all(&[match kind {
                Adjustment::Shade => 3,
                Adjustment::Opacity => 4,
                Adjustment::Fixed => 5,
            }])?;
            out.write_all(&weight.to_le_bytes())?;
            encode(out, inner)
        }
        Color::Mix(pair, kind, weight) => {
            out.write_all(&[match kind {
                Blend::Premultiplied => 6,
                Blend::Rgb => 7,
                Blend::Hsb => 8,
            }])?;
            out.write_all(&weight.to_le_bytes())?;
            encode(out, &pair.0)?;
            encode(out, &pair.1)
        }
    }
}

#[derive(Default)]
#[repr(C)]
pub(crate) struct Hex {
    digits: [u8; 9],
}

pub(crate) fn hex(value: u32) -> Hex {
    Hex { digits: Color::hex(value) }
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Components(pub [f64; 4]);

pub(crate) fn packed(input: u64, length: usize) -> u64 {
    let bytes = input.to_be_bytes();
    let digits = match length {
        6 => &bytes[2..],
        8 => &bytes[..],
        _ => return u64::MAX,
    };
    Color::digits(digits, length).map_or(u64::MAX, u64::from)
}

const TOKEN: u64 = 1 << 32;

const fn token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
}

pub(crate) fn short(mode: u64, head: u64, tail: u64, size: usize) -> u64 {
    const INVALID: [u8; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            table[i] = !token_byte(i as u8) as u8;
            i += 1;
        }
        table
    };
    let first = head.to_be_bytes();
    let last = tail.to_be_bytes();
    if size == 7 && first[1] == b'#' {
        return packed(head, 6);
    }
    if size == 9 && first[0] == b'#' {
        return packed(tail, 8);
    }
    if mode == 2 {
        return u64::MAX;
    }
    let invalid = |word: [u8; 8]| word.iter().fold(0, |v, &b| v | INVALID[b as usize]);
    match size {
        1..=8 => match &first[8 - size..] {
            b"none" | b"clear" if mode == 1 => 0,
            b"none" | b"clear" => u64::MAX,
            bytes if bytes.iter().copied().all(token_byte) => TOKEN,
            _ => u64::MAX,
        },
        9..=16 if invalid(first) | invalid(last) == 0 => TOKEN,
        _ => u64::MAX,
    }
}

pub(crate) fn parse(mode: u64, input: &[u8], mut output: &mut [u8]) -> bool {
    let Ok(text) = str::from_utf8(input) else {
        return false;
    };
    let color = match (mode, text) {
        (2, _) => text.strip_prefix('#')
            .filter(|s| matches!(s.len(), 6 | 8) && s.as_bytes()[0].is_ascii_hexdigit())
            .and_then(Color::packed)
            .map(Color::Rgba),
        (1, "clear" | "none") => Some(Color::Rgba(0)),
        _ => Color::parse(text),
    };
    color.is_some_and(|color| encode(&mut output, &color).is_ok())
}

fn unpack<'a>(value: Input<'a>) -> Option<Color<'a>> {
    use Color::*;
    Some(match value {
        Input::Text(token) => Token(token),
        Input::Int(_) => Rgba(integer(value)?),
        Input::List([a, b]) => Pair(Box::new((unpack(*a)?, unpack(*b)?))),
        Input::List([op, a, n]) => Adjust(Box::new(unpack(*a)?), adjustment(*op)?, number(*n)?),
        Input::List([op, a, b, n]) => Mix(
            Box::new((unpack(*a)?, unpack(*b)?)),
            blend(*op)?,
            number(*n)?,
        ),
        _ => return None,
    })
}

fn adjustment(op: Input<'_>) -> Option<Adjustment> {
    match text(op)? {
        "shade" => Some(Adjustment::Shade),
        "alpha" => Some(Adjustment::Opacity),
        "fixed" => Some(Adjustment::Fixed),
        _ => None,
    }
}

fn blend(op: Input<'_>) -> Option<Blend> {
    match text(op)? {
        "mix" => Some(Blend::Premultiplied),
        "rgb" => Some(Blend::Rgb),
        "hsb" => Some(Blend::Hsb),
        _ => None,
    }
}

pub(crate) fn transform(_: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| {
        packet(input, |args| {
            let result = match list(args)? {
                [color] => {
                    let mut text = String::new();
                    unpack(*color)?.write(&mut text);
                    return Some(text.into_bytes());
                }
                [op, a, n] => unpack(*a)?.adjust(adjustment(*op)?, number(*n)?)?,
                [op, a, b, n] => unpack(*a)?.blend(unpack(*b)?, blend(*op)?, number(*n)?)?,
                [op, h, s, l, a] if text(*op)? == "hsl" => {
                    Color::Rgba(hsl(number(*h)?, number(*s)?, number(*l)?, number(*a)?))
                }
                _ => return None,
            };
            let mut out = Vec::new();
            encode(&mut out, &result).ok()?;
            Some(out)
        })
    })
}

#[test]
fn packed_colors_check_every_byte_and_preserve_the_last_alpha_digit() {
    for base in [b"0aBcDe".as_slice(), b"0aBcDeF1".as_slice()] {
        let start = 8 - base.len();
        let mut bytes = [0; 8];
        bytes[start..].copy_from_slice(base);
        for i in start..8 {
            for digit in 0..=255 {
                bytes[i] = digit;
                let expected = if digit.is_ascii_hexdigit() {
                    let n =
                        u64::from_str_radix(str::from_utf8(&bytes[start..]).unwrap(), 16).unwrap();
                    if start == 2 { (n << 8) | 255 } else { n }
                } else {
                    u64::MAX
                };
                assert_eq!(packed(u64::from_be_bytes(bytes), base.len()), expected);
            }
            bytes[i] = base[i - start];
        }
    }
    assert_eq!(packed(0, 3), u64::MAX);
    assert_eq!(packed(0, usize::MAX), u64::MAX);
}

#[test]
fn short_colors_agree_with_the_full_parser_in_each_mode() {
    for mode in 0..=2 {
        for text in [
            "",
            "a",
            "clear",
            "none",
            "a_B.c-9",
            "12345678",
            "123456789",
            "1234567890123456",
            "#ff8822",
            "#24ff2280",
            "#01020300",
            "#FFFFFFFF",
            "é",
            "#fff",
            "red@0.8",
            "red|green",
            "#+1234567",
            "a-b.c_d\0",
            "abcdefgh\0ijklmn",
            "#0000000g",
            "𝓐1234",
        ] {
            let bytes = text.as_bytes();
            let n = bytes.len();
            let word = |bytes: &[u8]| bytes.iter().fold(0u64, |v, &b| v << 8 | u64::from(b));
            let result = short(
                mode,
                word(&bytes[..n.min(8)]),
                word(&bytes[n.saturating_sub(8)..]),
                n,
            );
            let mut buffer = [0; 256];
            let valid = parse(mode, bytes, &mut buffer);
            if result == TOKEN {
                assert!(valid && buffer[0] == 0);
                assert_eq!(&buffer[5..5 + n], bytes);
            } else if result != u64::MAX {
                assert!(valid && buffer[0] == 1);
                assert_eq!(&buffer[1..5], &(result as u32).to_le_bytes());
            }
            if matches!(text, "#ff8822" | "#24ff2280" | "#01020300" | "#FFFFFFFF") {
                assert!(result <= u32::MAX as u64);
            }
            if mode != 2
                && matches!(
                    text,
                    "a_B.c-9" | "12345678" | "123456789" | "1234567890123456"
                )
            {
                assert_eq!(result, TOKEN);
            }
        }
    }
}
