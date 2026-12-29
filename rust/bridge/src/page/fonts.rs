use loom_runtime::session::{Input, packet};

fn truth(input: Input<'_>) -> bool {
    match input {
        Input::Null => false,
        Input::Bool(v) => v,
        Input::Int(n) => n != 0,
        Input::Double(n) => n != 0.,
        Input::Text(s) => !s.is_empty(),
        Input::List(items) => !items.is_empty(),
        Input::Record(items) => !items.is_empty(),
        Input::Rows(_) => true,
    }
}

fn number(input: Input<'_>) -> Option<f64> {
    let n = match input {
        Input::Bool(v) => u8::from(v) as f64,
        Input::Int(n) => n as f64,
        Input::Double(n) => n,
        Input::Text(s) => loom_runtime::number::parse_double(s)?,
        _ => return None,
    };
    Some(n)
}

pub(crate) fn merge(bytes: &[u8], scalar: bool, out: &mut [u32]) -> Option<usize> {
    packet::page(bytes, |packet| merge_fields(packet, scalar, out))?
}

fn merge_fields(packet: Input<'_>, scalar: bool, out: &mut [u32]) -> Option<usize> {
    const RUN: u32 = 1 << 24;
    const FONT: u32 = 2 << 24;
    const MONO: u32 = 3 << 24;
    const ROUNDED: u32 = 4 << 24;
    const SIZE: u32 = 5 << 24;
    const OWN_SIZE: u32 = 6 << 24;
    let Input::Record(fields) = packet else {
        return None;
    };
    let find = |name: &str| fields.iter().enumerate().find(|(_, (key, _))| *key == name);
    let nested = find("font")
        .map(|(_, (_, font))| *font)
        .unwrap_or(Input::Null);
    let count = |v: Input<'_>| {
        if let Input::Record(items) = v {
            items.len()
        } else {
            1
        }
    };
    let capacity = 1usize
        .checked_add(fields.len())?
        .checked_add(count(nested))?;
    if capacity > out.len() || capacity >= RUN as usize {
        return None;
    }
    let mut length = 0;
    let mut set = |index| {
        out[length] = index;
        length += 1;
    };
    if scalar {
        set(SIZE)
    }
    let rounded = find("rounded").is_some_and(|(_, (_, v))| truth(*v));
    loom_render::page_font::span_font(
        |name| {
            find(name)
                .filter(|(_, (_, v))| !matches!(v, Input::Null))
                .map(|(i, _)| i as u32)
        },
        rounded,
        |_, index| {
            set(match index {
                None => ROUNDED,
                Some(i) if fields[i as usize].0 == "mono" => MONO | i,
                Some(i) => RUN | i,
            })
        },
    );
    if let Input::Record(items) = nested {
        for i in 0..items.len() {
            set(FONT | i as u32);
        }
    } else if number(nested).is_some() {
        set(OWN_SIZE)
    }
    Some(length)
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Font {
    size: f64,
    kern: f64,
    design: bool,
    name: bool,
    style: bool,
    markdown: bool,
    truncation: bool,
    sized: bool,
}

pub(crate) fn size(n: f64) -> f64 {
    if n.is_finite() {
        n.clamp(1., 200.)
    } else {
        13.
    }
}

pub(crate) fn font(
    n: f64,
    kern: f64,
    name: usize,
    style: usize,
    markdown: usize,
    design: &[u8],
    truncation: &[u8],
) -> Font {
    Font {
        size: size(n),
        kern: if kern.is_finite() {
            kern.clamp(-100., 100.)
        } else {
            0.
        },
        name: name <= 128,
        style: style <= 64,
        markdown: markdown <= 16,
        design: design != b"default",
        truncation: matches!(truncation, b"middle" | b"start"),
        sized: n.is_finite(),
    }
}

pub(crate) fn features(_: u64, data: &[u8]) -> crate::LoomBridgeAnswer {
    crate::bytes(|| {
        packet::page(data, |packet| {
            let Input::List(tags) = packet else {
                return None;
            };
            let tags = tags
                .iter()
                .filter_map(|t| match t {
                    Input::Text(s)
                        if s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphanumeric()) =>
                    {
                        Some(*s)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            Some(tags.join(",").into_bytes())
        })?
    })
}

pub(crate) fn weights(options: u64, input: &[u8]) -> crate::LoomBridgeAnswer {
    use loom_text_tools::parse_marked_text;
    crate::bytes(|| {
        let text = str::from_utf8(input).ok()?;
        let md = parse_marked_text(text, options & 1 != 0, crate::markdown::search(options));
        let mut parts = Vec::with_capacity(md.bold.len() * 2 + 1);
        let mut bytes = 0usize;
        let mut units = 0usize;
        let mut anchor = |index| {
            while units < index {
                let ch = md.text.get(bytes..)?.chars().next()?;
                units += ch.len_utf16();
                bytes += ch.len_utf8();
            }
            (units == index).then_some(bytes)
        };
        let mut from = 0;
        for range in md.bold {
            let start = anchor(range.start)?;
            let end = anchor(range.end)?;
            if start > from {
                parts.push((false, &md.text[from..start]))
            }
            parts.push((true, &md.text[start..end]));
            from = end;
        }
        if from < md.text.len() {
            parts.push((false, &md.text[from..]))
        }
        let mut w = super::frame::Writer(Vec::with_capacity(md.text.len() + parts.len() * 5 + 4));
        w.count(parts.len())?;
        for (bold, text) in parts {
            w.byte(u8::from(bold))?;
            w.string(text)?;
        }
        Some(w.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Input::{Bool, Int, Null, Record, Text};

    #[test]
    fn inline_then_nested_attributes_override_the_base() {
        let font = [("weight", Text("bold")), ("design", Text("serif"))];
        let span = [
            ("weight", Text("medium")),
            ("rounded", Bool(true)),
            ("mono", Bool(false)),
            ("size", Null),
            ("font", Record(&font)),
        ];
        let mut out = [0; 10];
        assert_eq!(merge_fields(Record(&span), true, &mut out), Some(6));
        assert_eq!(
            out[..6],
            [5 << 24, 1 << 24, 3 << 24 | 2, 4 << 24, 2 << 24, 2 << 24 | 1]
        );
        assert_eq!(merge_fields(Record(&span), true, &mut out[..3]), None);
    }

    #[test]
    fn invalid_font_numbers_keep_defaults_and_explicit_size_is_bounded() {
        let key = font(f64::INFINITY, f64::NAN, 0, 0, 0, b"default", b"end");
        assert_eq!(
            (key.size, key.sized, key.kern, key.design),
            (13., false, 0., false)
        );
        let key = font(234.5, -123., 129, 64, 17, b"round", b"middle");
        assert_eq!((key.size, key.sized, key.kern), (200., true, -100.));
        assert!(!key.name && key.style && !key.markdown && key.truncation);
    }
}
