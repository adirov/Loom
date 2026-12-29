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

pub(crate) fn parse(mode: u64, input: &[u8], mut output: &mut [u8]) -> bool {
    let Ok(s) = std::str::from_utf8(input) else {
        return false;
    };
    let Some(color) = (match mode {
        0 => Color::parse(s),
        1 => Color::or_clear(s),
        2 if matches!(s.len(), 7 | 9)
            && s.starts_with('#')
            && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) =>
        {
            Color::parse(s)
        }
        _ => None,
    }) else {
        return false;
    };
    if matches!(color, Color::Token(_)) {
        return output.write_all(&[9]).is_ok();
    }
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
