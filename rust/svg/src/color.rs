use std::f64::consts::PI;

use crate::geometry::{max, min};
use crate::text;

#[rustfmt::skip]
const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
    ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
    ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700),
    ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xadff2f),
    ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff), ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6), ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000),
    ("olivedrab", 0x6b8e23), ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb),
    ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072), ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d), ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd),
    ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3),
    ("white", 0xffffff), ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
];

fn rgba(r: f64, g: f64, b: f64, a: f64) -> u32 {
    let byte = |v: f64| max(0.0, min(255.0, v.round())) as u32;
    byte(r) << 24 | byte(g) << 16 | byte(b) << 8 | byte(a * 255.0)
}

pub(crate) fn mixed(r: f64, g: f64, b: f64, a: f64) -> u32 {
    rgba(r, g, b, a)
}

fn expand(n: u32, digits: u32) -> u32 {
    (0..digits).rev().fold(0, |out, k| {
        let d = (n >> (k * 4)) & 0xf;
        out << 8 | (d << 4 | d)
    })
}

fn hexadecimal(raw: &str) -> Option<u32> {
    let digits = &raw.as_bytes()[1..];
    if !matches!(digits.len(), 3 | 4 | 6 | 8) {
        return None;
    }
    let mut n = 0u32;
    for &byte in digits {
        n = (n << 4) | char::from(byte).to_digit(16)?;
    }
    Some(match digits.len() {
        3 => expand(n, 3) << 8 | 0xff,
        4 => expand(n, 4),
        6 => n << 8 | 0xff,
        _ => n,
    })
}

pub(crate) fn color(raw: &str, current: Option<u32>) -> Option<u32> {
    let v = text::trimmed(raw);
    if v.is_empty() {
        return None;
    }
    if v.starts_with('#') {
        return hexadecimal(v);
    }
    let lower = v.to_ascii_lowercase();
    match lower.as_str() {
        "currentcolor" => return current,
        "transparent" => return Some(0),
        _ => {}
    }
    if text::ends_with(&lower, ")")
        && let Some(open) = text::find_char(&lower, '(')
    {
        return function(&lower[..open], &lower[open + 1..lower.len() - 1]);
    }
    NAMED
        .binary_search_by_key(&lower.as_str(), |&(name, _)| name)
        .ok()
        .map(|at| NAMED[at].1 << 8 | 0xff)
}

fn function(name: &str, body: &str) -> Option<u32> {
    let mut items: [&str; 7] = [""; 7];
    let mut count = 0;
    let mut commas = false;
    let mut start = 0;
    let mut push = |item| {
        if count < items.len() {
            items[count] = item;
        }
        count += 1;
    };
    for (at, c) in body.char_indices() {
        if matches!(c, ',' | '/' | ' ' | '\t' | '\n' | '\r' | '\u{c}') {
            if at > start {
                push(&body[start..at]);
            }
            if c == ',' || c == '/' {
                commas |= c == ',';
                push(&body[at..at + 1]);
            }
            start = at + c.len_utf8();
        }
    }
    if body.len() > start {
        push(&body[start..]);
    }
    if count > items.len() {
        return None;
    }
    let items = &items[..count];
    let value = |item: &&str| *item != "," && *item != "/";
    let mut parts: [&str; 4] = [""; 4];
    let length = if commas {
        if count != 5 && count != 7 {
            return None;
        }
        if !items.iter().enumerate().all(|(index, item)| {
            if index % 2 == 1 {
                *item == ","
            } else {
                value(item)
            }
        }) {
            return None;
        }
        for (slot, item) in parts.iter_mut().zip(items.iter().step_by(2)) {
            *slot = item;
        }
        count / 2 + 1
    } else if let Some(slash) = items.iter().position(|item| *item == "/") {
        if slash != 3 || count != 5 || !value(&items[4]) || !items[..3].iter().all(value) {
            return None;
        }
        parts = [items[0], items[1], items[2], items[4]];
        4
    } else {
        if count != 3 {
            return None;
        }
        parts[..3].copy_from_slice(items);
        3
    };
    let legacy = text::contains_char(body, ',');
    let decimal = |s: &str| {
        if let Some(dot) = s.find('.')
            && !s.as_bytes().get(dot + 1).is_some_and(u8::is_ascii_digit)
        {
            return None;
        }
        s.parse::<f64>().ok().filter(|n| n.is_finite())
    };
    let channel = |s: &str, scale: f64| {
        if !legacy && s == "none" {
            return Some(0.0);
        }
        if text::ends_with(s, "%") {
            return decimal(&s[..s.len() - 1]).map(|value| value / 100.0 * scale);
        }
        decimal(s)
    };
    let alpha = if length == 4 {
        channel(parts[3], 1.0)?
    } else {
        1.0
    };
    let part = |s: &str| {
        if !legacy && s == "none" {
            return Some(0.0);
        }
        let percent = text::ends_with(s, "%");
        if legacy && !percent {
            return None;
        }
        decimal(if percent { &s[..s.len() - 1] } else { s }).map(|value| value / 100.0)
    };
    let hue = |s: &str| {
        if !legacy && s == "none" {
            return Some(0.0);
        }
        for (unit, period) in [
            ("deg", 360.0),
            ("grad", 400.0),
            ("rad", 2.0 * PI),
            ("turn", 1.0),
        ] {
            if text::ends_with(s, unit) {
                return text::finite(&s[..s.len() - unit.len()])
                    .map(|value| value % period * (360.0 / period));
            }
        }
        text::finite(s)
    };
    match name {
        "rgb" | "rgba" => {
            if legacy {
                let percent = parts[..3]
                    .iter()
                    .filter(|s| text::ends_with(s, "%"))
                    .count();
                if percent != 0 && percent != 3 {
                    return None;
                }
            }
            let (r, g, b) = (
                channel(parts[0], 255.0)?,
                channel(parts[1], 255.0)?,
                channel(parts[2], 255.0)?,
            );
            Some(rgba(r, g, b, max(0.0, min(1.0, alpha))))
        }
        "hsl" | "hsla" => {
            let (h, s, l) = (hue(parts[0])?, part(parts[1])?, part(parts[2])?);
            let (r, g, b) = hsl(h, s, l);
            Some(rgba(
                r * 255.0,
                g * 255.0,
                b * 255.0,
                max(0.0, min(1.0, alpha)),
            ))
        }
        _ => None,
    }
}

fn hsl(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let turn = (h % 360.0 + 360.0) % 360.0 / 360.0;
    let s = max(0.0, s);
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        channel(turn + 1.0 / 3.0),
        channel(turn),
        channel(turn - 1.0 / 3.0),
    )
}
