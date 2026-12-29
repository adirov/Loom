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

pub(crate) fn leaf(mode: u64, text: &str) -> u64 {
    const TOKEN: u64 = 1 << 32;
    const COMPOUND: u64 = 2 << 32;
    const ABSENT: u64 = 3 << 32;
    if let Some(hex) = text.strip_prefix('#')
        && matches!(hex.len(), 3 | 6 | 8)
        && hex.as_bytes().first().is_some_and(u8::is_ascii_hexdigit)
        && let Some(value) = Color::packed(hex)
        && (mode != 2 || hex.len() != 3)
    {
        return value as u64;
    }
    match (mode, text) {
        (2, _) | (_, "") => ABSENT,
        (1, "none" | "clear") => 0,
        (_, "none" | "clear") => ABSENT,
        _ if text.len() <= 64 && text.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-')) => TOKEN,
        _ => COMPOUND,
    }
}

pub(crate) fn parse(_: u64, input: &[u8], mut output: &mut [u8]) -> bool {
    let Some(color) = std::str::from_utf8(input).ok().and_then(Color::parse) else {
        return false;
    };
    encode(&mut output, &color).is_ok()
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
