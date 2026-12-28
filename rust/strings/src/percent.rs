use std::borrow::Cow;

const PARTS: [(&str, &[u8]); 7] = [
    ("path", b"-._~!$&'()*+,;=@/"),
    ("segment", b"-._~!$&'()*+,;=:@"),
    ("query", b"-._~!$&'()*+,;=:@/?"),
    ("fragment", b"-._~!$&'()*+,;=:@/?"),
    ("host", b"-._~!$&'()*+,;="),
    ("unreserved", b"-._~"),
    ("[host]", b"-._~!$&'()*+,;=:"),
];

static STAYS: [u8; 256] = {
    let mut stays = [0; 256];
    let mut part = 0;
    while part < PARTS.len() {
        let mut b = 0;
        while b < stays.len() {
            stays[b] |= ((b as u8).is_ascii_alphanumeric() as u8) << part;
            b += 1;
        }
        let mut i = 0;
        while i < PARTS[part].1.len() {
            stays[PARTS[part].1[i] as usize] |= 1 << part;
            i += 1;
        }
        part += 1;
    }
    stays
};

pub fn percent_encoded<'a>(text: &'a str, part: &str) -> Option<Cow<'a, str>> {
    let is_framed = part == "host" && text.starts_with('[') && text.ends_with(']');
    let place = PARTS[..6].iter().position(|&(name, _)| name == part)?;
    let part = 1 << if is_framed { 6 } else { place };
    if place != 0 && !is_framed {
        return encode(text, |_, b| STAYS[usize::from(b)] & part != 0);
    }
    let slash = if place == 0 { text.find('/').unwrap_or(text.len()) } else { text.len() };
    encode(text, |i, b| {
        STAYS[usize::from(b)] & part != 0 || b == b':' && i > slash || is_framed && (i == 0 || i + 1 == text.len())
    })
}

fn encode(text: &str, stays: impl Fn(usize, u8) -> bool) -> Option<Cow<'_, str>> {
    let changed = text.bytes().enumerate().filter(|&(i, b)| !stays(i, b)).count();
    if changed == 0 {
        return Some(Cow::Borrowed(text));
    }
    let digit = |half: u8| b"0123456789ABCDEF"[usize::from(half)];
    let mut out = Vec::with_capacity(text.len() + 2 * changed);
    for (i, b) in text.bytes().enumerate() {
        if stays(i, b) {
            out.push(b);
        } else {
            out.extend_from_slice(&[b'%', digit(b >> 4), digit(b & 15)]);
        }
    }
    String::from_utf8(out).ok().map(Cow::Owned)
}
