use loom_runtime::session::Input;

pub(super) fn packet<T>(bytes: &[u8], work: impl FnOnce(Input<'_>) -> Option<T>) -> Option<T> {
    loom_runtime::session::packet::page(bytes, work)?
}

pub(super) fn list(value: Input<'_>) -> Option<&[Input<'_>]> {
    match value {
        Input::List(items) => Some(items),
        _ => None,
    }
}

pub(super) fn number(value: Input<'_>) -> Option<f64> {
    match value {
        Input::Int(n) => Some(n as f64),
        Input::Double(n) => Some(n),
        _ => None,
    }
}

pub(super) fn integer<T: TryFrom<i64>>(value: Input<'_>) -> Option<T> {
    match value {
        Input::Int(n) => n.try_into().ok(),
        _ => None,
    }
}

pub(super) fn text(value: Input<'_>) -> Option<&str> {
    match value {
        Input::Text(s) => Some(s),
        _ => None,
    }
}

fn read_side(field: &[u8]) -> Option<f64> {
    let data = field[1..9].try_into().ok()?;
    let n = match field[0] {
        3 => i64::from_le_bytes(data) as f64,
        4 => f64::from_le_bytes(data),
        _ => return None,
    };
    (0.0..=1e7).contains(&n).then_some(n)
}

pub(super) fn size(bytes: &[u8]) -> Option<[f64; 2]> {
    let rest = bytes.strip_prefix(b"LPI1\x06\x02\0\0\0")?;
    if rest.len() != 18 {
        return None;
    }
    Some([read_side(&rest[0..9])?, read_side(&rest[9..18])?])
}

pub(super) fn text_size(bytes: &[u8]) -> Option<([f64; 2], Option<bool>)> {
    if let Some(pair) = size(bytes) {
        return Some((pair, None));
    }
    let rest = bytes.strip_prefix(b"LPI1\x06\x03\0\0\0")?;
    if rest.len() != 19 {
        return None;
    }
    let pair = [read_side(&rest[0..9])?, read_side(&rest[9..18])?];
    let broke = match rest[18] {
        0 => None,
        1 => Some(false),
        2 => Some(true),
        _ => return None,
    };
    Some((pair, broke))
}

#[cfg(test)]
#[test]
fn size_agrees_with_a_packet_of_two_numbers() {
    fn check(bytes: &[u8]) {
        let expected = packet(bytes, |value| {
            let &[w, h] = list(value)? else { return None };
            let pair = [number(w)?, number(h)?];
            pair.iter().all(|n| (0.0..=1e7).contains(n)).then_some(pair)
        });
        assert_eq!(size(bytes).map(|p| p.map(f64::to_bits)), expected.map(|p| p.map(f64::to_bits)));
    }
    let mut bytes = b"LPI1\x06\x02\0\0\0".to_vec();
    for width in [-0.0, 0.25, 1e7, 1e7 + 1., -1., f64::NAN, f64::INFINITY] {
        bytes.truncate(9);
        bytes.push(4);
        bytes.extend(width.to_le_bytes());
        bytes.push(3);
        bytes.extend(17i64.to_le_bytes());
        check(&bytes);
    }
    bytes[10..18].copy_from_slice(&0.5f64.to_le_bytes());
    for end in 0..=bytes.len() {
        check(&bytes[..end]);
    }
    for i in 0..bytes.len() {
        bytes[i] ^= 1;
        check(&bytes);
        bytes[i] ^= 1;
    }
    bytes.push(0);
    check(&bytes);
}

#[cfg(test)]
#[test]
fn text_size_reads_optional_broke_flag() {
    let mut bytes = b"LPI1\x06\x03\0\0\0".to_vec();
    bytes.push(4);
    bytes.extend(12.5f64.to_le_bytes());
    bytes.push(4);
    bytes.extend(20.0f64.to_le_bytes());
    for (tag, expected) in [(0u8, None), (1, Some(false)), (2, Some(true))] {
        bytes.truncate(27);
        bytes.push(tag);
        assert_eq!(text_size(&bytes), Some(([12.5, 20.0], expected)));
    }
    bytes.truncate(27);
    bytes.push(3);
    assert_eq!(text_size(&bytes), None);
}

pub(super) fn appearance<'a>(
    mut env: loom_runtime::environment::Environment<'a>,
    entries: &[(&str, Input<'_>)],
) -> Option<loom_runtime::environment::Environment<'a>> {
    let mut colors = Vec::with_capacity(entries.len());
    for &(name, value) in entries {
        match *list(value)? {
            [r, g, b, a] => colors.push((name, [number(r)?, number(g)?, number(b)?, number(a)?])),
            [h, f, m, i, s, d, rtl] if name == "segments.compact" => {
                let metrics = [h, f, m, i, s, d, rtl].map(number);
                if metrics.contains(&None) {
                    return None;
                }
                env = env.with_compact_segments(metrics.map(Option::unwrap_or_default));
            }
            _ => return None,
        }
    }
    env.with_palette(colors).ok()
}
