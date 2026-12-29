use super::{Candidate, Row, sheet_layout::{Pixels, SheetLayout}};
use crate::{Record, Value, elements, protocol::object};
use std::{fs, path::Path};

pub fn variant_reports(tiles: &[(String, Vec<Row>)]) -> Vec<Row> {
    let Some(first) = tiles.first() else { return vec![] };
    tiles
        .iter()
        .enumerate()
        .map(|(index, tile)| {
            let changes = if index == 0 { Value::list(vec![]) } else { elements::compare(&first.1, &tile.1, 0.0, 0, 25) };
            object([("label", Value::string(&tile.0)), ("changes", changes)])
        })
        .collect()
}

pub struct CapturedTile<Image> {
    pub image: Image,
    pub pixels: Pixels,
    pub label: String,
    pub rows: Vec<Row>,
}

pub fn assemble<Image>(
    candidates: &[Candidate],
    output: Option<&Path>,
    mut capture: impl FnMut(usize, &Candidate, &[Pixels]) -> Result<CapturedTile<Image>, String>,
    compose: impl FnOnce(&[CapturedTile<Image>], &SheetLayout) -> Result<Option<Vec<u8>>, String>,
) -> Result<Row, String> {
    let mut tiles = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let earlier: Vec<Pixels> = tiles.iter().map(|t: &CapturedTile<Image>| t.pixels).collect();
        tiles.push(capture(index, candidate, &earlier)?);
    }
    let pixels: Vec<Pixels> = tiles.iter().map(|t| t.pixels).collect();
    let layout = SheetLayout::new(&pixels).ok_or("Empty sheet")?;
    let png = compose(&tiles, &layout)?.filter(|data| !data.is_empty()).ok_or("Failed to encode the contact sheet")?;
    let labels: Vec<(String, Vec<Row>)> = tiles.into_iter().map(|t| (t.label, t.rows)).collect();
    reply(variant_reports(&labels), &layout, output, &png)
}

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ALPHABET[(group >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

pub fn reply(reports: Vec<Row>, layout: &SheetLayout, output: Option<&Path>, png: &[u8]) -> Result<Row, String> {
    let mut result = Record::from_pairs([
        ("variants".into(), Value::list(reports)),
        ("width".into(), Value::Int(layout.width)),
        ("height".into(), Value::Int(layout.height)),
    ]);
    if let Some(output) = output {
        let mut partial = output.as_os_str().to_owned();
        partial.push(".partial");
        let partial = Path::new(&partial);
        fs::write(partial, png)
            .and_then(|()| fs::rename(partial, output))
            .map_err(|e| e.to_string())?;
        result.set("png", Value::string(&output.to_string_lossy()));
    } else {
        if png.len() > 2 << 20 {
            return Err("Reduce the preview size or number of variants".into());
        }
        result.set("images", Value::list(vec![object([("base64", Value::string(&base64(png)))])]));
    }
    Ok(Value::Record(result))
}
