use super::{Rng, corpora};
use loom_gltf::Options;
use loom_model_payload::{Limits, decode};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const EXTREME_U32: [u32; 22] = [
    0, 1, 2, 3, 4, 7, 16, 255, 256, 257, 65535, 65536, 1_000_000, 0x7fff_ffff, 0x8000_0000, 0xffff_fffe, 0xffff_ffff,
    0x3f80_0000, 0xbf80_0000, 0x7f80_0000, 0xff80_0000, 0x7fc0_0000,
];

fn write_word(word: u32, bytes: &mut [u8], at: usize) {
    bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap_or(0)).collect()
}

fn model_corpus() -> &'static [Vec<u8>] {
    static CORPUS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    CORPUS.get_or_init(|| corpora::MODELS.iter().map(|text| hex(text)).collect())
}

fn gltf_corpus() -> &'static [Vec<u8>] {
    static CORPUS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    CORPUS.get_or_init(|| corpora::GLTFS.iter().map(|text| hex(text)).collect())
}

pub fn model_input(rng: &mut Rng) -> Vec<u8> {
    if rng.chance(8) {
        let len = rng.below(512);
        return (0..len).map(|_| rng.below(256) as u8).collect();
    }
    let corpus = model_corpus();
    let data = corpus[rng.below(corpus.len())].clone();
    if rng.chance(2) {
        return data;
    }
    let mut bytes = data;
    let ops = 1 + rng.below(6);
    for _ in 0..ops {
        if bytes.is_empty() {
            break;
        }
        match rng.below(8) {
            0 => {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            1 => {
                let at = rng.below(bytes.len());
                bytes[at] = rng.below(256) as u8;
            }
            2 => {
                if bytes.len() >= 4 {
                    let at = if rng.chance(60) { rng.below(bytes.len() / 4) * 4 } else { rng.below(bytes.len() - 3) };
                    write_word(rng.pick(&EXTREME_U32), &mut bytes, at);
                }
            }
            3 => {
                if bytes.len() >= 32 {
                    let field = rng.below(8) * 4;
                    write_word(rng.pick(&EXTREME_U32), &mut bytes, field);
                }
            }
            4 => {
                if bytes.len() > 4 {
                    let cut = rng.below(bytes.len());
                    bytes.truncate(cut);
                }
            }
            5 => {
                let extra = 1 + rng.below(32);
                for _ in 0..extra {
                    bytes.push(rng.below(256) as u8);
                }
            }
            6 => {
                let at = rng.below(bytes.len());
                let n = (bytes.len() - at).min(1 + rng.below(24));
                let slice = bytes[at..at + n].to_vec();
                let to = rng.below(bytes.len());
                bytes.splice(to..to, slice);
            }
            _ => {
                if bytes.len() > 8 {
                    let a = rng.below(bytes.len());
                    let b = bytes.len().min(a + 1 + rng.below(16));
                    bytes.drain(a..b);
                }
            }
        }
    }
    bytes
}

#[derive(Clone, Debug)]
enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    Text(String),
    List(Vec<Json>),
    Dict(BTreeMap<String, Json>),
}

fn extremes() -> Vec<Json> {
    use Json::*;
    let ints = |values: &[i64]| List(values.iter().map(|&v| Int(v)).collect());
    vec![
        Int(-1),
        Int(0),
        Int(1),
        Int(2),
        Int(3),
        Int(255),
        Int(65535),
        Int(65536),
        Int(2_147_483_647),
        Int(4_294_967_295),
        Double(1e300),
        Double(-1e300),
        Double(0.5),
        Text(String::new()),
        Text("SCALAR".into()),
        Text("MAT4".into()),
        Text("STEP".into()),
        Text("CUBICSPLINE".into()),
        List(Vec::new()),
        Dict(BTreeMap::new()),
        Null,
        Bool(true),
        ints(&[0, 0, 0]),
        List(vec![Double(1e30); 4]),
    ]
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 512 {
            return None;
        }
        self.space();
        match *self.bytes.get(self.at)? {
            b'{' => {
                self.at += 1;
                let mut map = BTreeMap::new();
                self.space();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Some(Json::Dict(map));
                }
                loop {
                    self.space();
                    let Json::Text(key) = self.string()? else { return None };
                    self.space();
                    if self.bytes.get(self.at) != Some(&b':') {
                        return None;
                    }
                    self.at += 1;
                    let value = self.value(depth + 1)?;
                    map.insert(key, value);
                    self.space();
                    match self.bytes.get(self.at)? {
                        b',' => self.at += 1,
                        b'}' => {
                            self.at += 1;
                            return Some(Json::Dict(map));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut list = Vec::new();
                self.space();
                if self.bytes.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Some(Json::List(list));
                }
                loop {
                    list.push(self.value(depth + 1)?);
                    self.space();
                    match self.bytes.get(self.at)? {
                        b',' => self.at += 1,
                        b']' => {
                            self.at += 1;
                            return Some(Json::List(list));
                        }
                        _ => return None,
                    }
                }
            }
            b'"' => self.string(),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'n' => self.word("null", Json::Null),
            _ => self.number(),
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Option<Json> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Some(value)
        } else {
            None
        }
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.at;
        while matches!(self.bytes.get(self.at), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        if text.is_empty() {
            return None;
        }
        if !text.contains(['.', 'e', 'E'])
            && let Ok(int) = text.parse::<i64>()
        {
            return Some(Json::Int(int));
        }
        text.parse::<f64>().ok().filter(|d| d.is_finite()).map(Json::Double)
    }

    fn string(&mut self) -> Option<Json> {
        if self.bytes.get(self.at) != Some(&b'"') {
            return None;
        }
        self.at += 1;
        let mut out: Vec<u16> = Vec::new();
        loop {
            let byte = *self.bytes.get(self.at)?;
            self.at += 1;
            match byte {
                b'"' => return Some(Json::Text(String::from_utf16_lossy(&out))),
                b'\\' => {
                    let escape = *self.bytes.get(self.at)?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push(0x22),
                        b'\\' => out.push(0x5c),
                        b'/' => out.push(0x2f),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(10),
                        b'r' => out.push(13),
                        b't' => out.push(9),
                        b'u' => {
                            let digits = std::str::from_utf8(self.bytes.get(self.at..self.at + 4)?).ok()?;
                            out.push(u16::from_str_radix(digits, 16).ok()?);
                            self.at += 4;
                        }
                        _ => return None,
                    }
                }
                _ => {
                    let start = self.at - 1;
                    let width = match byte {
                        0..=0x7f => 1,
                        0xc0..=0xdf => 2,
                        0xe0..=0xef => 3,
                        _ => 4,
                    };
                    let text = std::str::from_utf8(self.bytes.get(start..start + width)?).ok()?;
                    out.extend(text.encode_utf16());
                    self.at = start + width;
                }
            }
        }
    }
}

fn parse(bytes: &[u8]) -> Option<Json> {
    let mut parser = Parser { bytes, at: 0 };
    let value = parser.value(0)?;
    parser.space();
    (parser.at == bytes.len()).then_some(value)
}

fn double_text(value: f64) -> String {
    if value == 0.0 && value.is_sign_negative() {
        return "-0".to_string();
    }
    if value == value.trunc() && value.abs() < 1e16 {
        return format!("{}", value as i64);
    }
    let text = format!("{value:e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..16).contains(&exponent) {
        format!("{value}")
    } else {
        format!("{mantissa}e{}{:02}", if exponent < 0 { "-" } else { "+" }, exponent.abs())
    }
}

fn write(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(i) => out.push_str(&i.to_string()),
        Json::Double(d) => out.push_str(&double_text(*d)),
        Json::Text(text) => write_text(text, out),
        Json::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        Json::Dict(map) => {
            out.push('{');
            let mut entries: Vec<(&String, &Json)> = map.iter().collect();
            entries.sort_by(|a, b| collate(a.0, b.0));
            for (i, (key, item)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_text(key, out);
                out.push(':');
                write(item, out);
            }
            out.push('}');
        }
    }
}

fn collate(a: &str, b: &str) -> std::cmp::Ordering {
    fn rank(c: char) -> (u8, u32) {
        if c.is_ascii_digit() {
            (1, c as u32)
        } else if c.is_alphabetic() {
            (2, c.to_lowercase().next().map_or(c as u32, |l| l as u32))
        } else {
            (0, c as u32)
        }
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let x: String = a[si..i].iter().collect::<String>().trim_start_matches('0').to_string();
            let y: String = b[sj..j].iter().collect::<String>().trim_start_matches('0').to_string();
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
            if order != std::cmp::Ordering::Equal {
                return order;
            }
            continue;
        }
        let order = rank(a[i]).cmp(&rank(b[j]));
        if order != std::cmp::Ordering::Equal {
            return order;
        }
        i += 1;
        j += 1;
    }
    (a.len() - i).cmp(&(b.len() - j)).then_with(|| a.cmp(&b).reverse())
}

fn write_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn mutate_json(value: Json, rng: &mut Rng, depth: usize, extremes: &[Json]) -> Json {
    if depth > 0 && rng.chance(20) {
        return extremes[rng.below(extremes.len())].clone();
    }
    match value {
        Json::Dict(mut map) if !map.is_empty() => {
            let keys: Vec<String> = map.keys().cloned().collect();
            let key = keys[rng.below(keys.len())].clone();
            match rng.below(10) {
                0 => {
                    map.remove(&key);
                }
                1 => {
                    map.insert(key, extremes[rng.below(extremes.len())].clone());
                }
                _ => {
                    let inner = map.remove(&key).unwrap_or(Json::Null);
                    map.insert(key, mutate_json(inner, rng, depth + 1, extremes));
                }
            }
            Json::Dict(map)
        }
        Json::List(mut list) if !list.is_empty() => {
            let i = rng.below(list.len());
            match rng.below(8) {
                0 => {
                    list.remove(i);
                }
                1 => {
                    let copy = list[i].clone();
                    list.push(copy);
                }
                2 => list[i] = extremes[rng.below(extremes.len())].clone(),
                _ => {
                    let inner = std::mem::replace(&mut list[i], Json::Null);
                    list[i] = mutate_json(inner, rng, depth + 1, extremes);
                }
            }
            Json::List(list)
        }
        _ => extremes[rng.below(extremes.len())].clone(),
    }
}

fn split_glb(data: &[u8]) -> Option<(&[u8], &[u8])> {
    if data.len() < 20 {
        return None;
    }
    let length = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    if 20 + length > data.len() {
        return None;
    }
    let json = &data[20..20 + length];
    let bin_start = 20 + length + 8;
    let bin = if bin_start <= data.len() { &data[bin_start..] } else { &[] };
    Some((json, bin))
}

fn join_glb(json: &[u8], bin: &[u8]) -> Vec<u8> {
    let mut padded = json.to_vec();
    while padded.len() % 4 != 0 {
        padded.push(0x20);
    }
    let mut out = Vec::new();
    let total = 12 + 8 + padded.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    for word in [0x4654_6C67u32, 2, total as u32, padded.len() as u32, 0x4E4F_534A] {
        out.extend(word.to_le_bytes());
    }
    out.extend(&padded);
    if !bin.is_empty() {
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004E_4942u32.to_le_bytes());
        out.extend(bin);
    }
    out
}

pub fn gltf_input(rng: &mut Rng) -> Vec<u8> {
    let corpus = gltf_corpus();
    let seed = &corpus[rng.below(corpus.len())];
    if rng.chance(3) {
        return seed.clone();
    }
    if rng.chance(55)
        && let Some((json, bin)) = split_glb(seed)
        && let Some(root) = parse(json)
    {
        let extremes = extremes();
        let mut mutated = root;
        for _ in 0..1 + rng.below(4) {
            mutated = mutate_json(mutated, rng, 0, &extremes);
        }
        if matches!(mutated, Json::Dict(_) | Json::List(_)) {
            let mut text = String::new();
            write(&mutated, &mut text);
            let mut bin = bin.to_vec();
            if rng.chance(20) && !bin.is_empty() {
                let at = rng.below(bin.len());
                bin.truncate(at);
            }
            return join_glb(text.as_bytes(), &bin);
        }
    }
    let mut bytes = seed.clone();
    for _ in 0..1 + rng.below(6) {
        if bytes.is_empty() {
            break;
        }
        match rng.below(6) {
            0 => {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            1 => {
                let at = rng.below(bytes.len());
                bytes[at] = rng.below(256) as u8;
            }
            2 => {
                if bytes.len() >= 4 {
                    let at = rng.below(bytes.len() / 4) * 4;
                    write_word(rng.pick(&EXTREME_U32), &mut bytes, at);
                }
            }
            3 => {
                let at = rng.below(bytes.len());
                bytes.truncate(at);
            }
            4 => {
                let at = rng.below(bytes.len());
                let n = (bytes.len() - at).min(1 + rng.below(24));
                let slice = bytes[at..at + n].to_vec();
                let to = rng.below(bytes.len());
                bytes.splice(to..to, slice);
            }
            _ => {
                let a = rng.below(bytes.len());
                let b = bytes.len().min(a + 1 + rng.below(16));
                bytes.drain(a..b);
            }
        }
    }
    bytes
}

pub fn execute_model(data: &[u8]) {
    let _ = decode(data, Limits::UNTRUSTED);
    let _ = decode(data, Limits::PLUGIN);
    if let Ok(model) = decode(data, Limits::STANDARD) {
        let again = model.encoded();
        let _ = decode(&again, Limits::STANDARD);
    }
}

pub fn execute_gltf(data: &[u8]) {
    let _ = loom_gltf::encoded_payload(data, Options::from(Limits::UNTRUSTED), None);
    let Ok(payload) = loom_gltf::encoded_payload(data, Options::from(Limits::PLUGIN), None) else { return };
    assert!(decode(&payload, Limits::PLUGIN).is_ok(), "glTF import produced a payload that does not decode");
}
