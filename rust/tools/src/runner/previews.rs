use super::shot::{
    HostedShot, PreviewRaster, check_output, output_path, prepare_source, protected_inputs,
    write_png,
};
use crate::{
    Record, Value,
    arguments::{Arguments, OPTIONS},
    check::Environment,
    elements, files, json,
    protocol::{Fields, encode, object},
    scenario::{Scenario, Scenarios},
    theme_export,
};
use loom_render::picture_layer::PictureLayer;
use loom_runtime::{display::Theme, model::Frame};
use loom_strings::characters;
use std::{
    collections::{HashMap, hash_map::Entry},
    fs,
    path::Path,
};

mod input;
mod sheet;

const PIXEL_BUDGET: u64 = 16_000_000;
const MAX_TILES: usize = 12;
const MAX_LABEL_CHARACTERS: usize = 48;
const MAX_REPORTED_CHANGES: usize = 25;
const GUTTER: u32 = 16;
const ROW_GUTTER: u32 = 50;

const LABEL_SOURCE: &str = r##"
state caption = ""
state cellWidth = 0
Text(caption).font(size: 12, weight: .medium).lineLimit(1).color("#ffffff")
    .frame(width: cellWidth, height: 18, alignment: .leading)
"##;

pub fn command_with_host(
    args: &[String],
    mut capture: impl FnMut(HostedShot<'_>) -> Result<PreviewRaster, String>,
) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.push("--overrides");
    let parsed = Arguments::parse("previews", args, &options, &[])?;
    parsed.require("previews", 3..=3)?;
    let screen = parsed.words[0];
    let variant_input = parsed.words[1];
    let destination = parsed.words[2];
    let output = output_path(destination)?;
    if output.extension().and_then(|extension| extension.to_str()) != Some("png") {
        return Err("Use a PNG destination".into());
    }
    let variants = decode_variants(variant_input)?;
    let configured = parsed.runtime_environment()?;
    let target;
    let source;
    let scenarios;
    if let Some(component) = screen.strip_prefix('@') {
        target = None;
        source = input::component(configured.profile.as_ref(), component)?;
        scenarios = None;
    } else {
        let file = files::screen(configured.root.as_deref(), screen)
            .ok_or_else(|| format!("screen or path not found: {screen}"))?;
        let override_file = parsed
            .values
            .get("--overrides")
            .map(|folder| Path::new(folder).join(format!("{screen}.loom")))
            .filter(|path| path.is_file());
        source = fs::read_to_string(override_file.as_ref().unwrap_or(&file))
            .map_err(|error| error.to_string())?;
        scenarios = Some(Scenarios::load(&file)?);
        target = Some(file);
    }
    let mut inputs = protected_inputs(target.as_deref(), &parsed, &configured);
    if let Some(folder) = parsed.values.get("--overrides") {
        let path = Path::new(folder).join(format!("{screen}.loom"));
        if let Ok(path) = path.canonicalize() {
            inputs.push(path);
        }
    }
    inputs.extend(variant_file(variant_input).and_then(|file| file.canonicalize().ok()));
    check_output(&output, &inputs)?;
    let candidates = candidates(&variants, &source, scenarios.as_ref(), &[], input::edit)?;
    let env = &configured.env;
    let libraries = match target {
        Some(ref file) => super::registry(file, env)?,
        None => std::borrow::Cow::Borrowed(&env.libraries),
    };
    let mut remaining = PIXEL_BUDGET;
    let mut tiles = Vec::with_capacity(candidates.len());
    let mut pictures = Vec::with_capacity(candidates.len());
    let mut entries = Vec::with_capacity(candidates.len());
    let mut pages = HashMap::new();
    let [light, dark] = [false, true].map(|is_dark| {
        let project = theme_export::for_appearance(&env.themes, is_dark);
        let mut colors = project.map(|theme| theme.palette()).unwrap_or_default();
        colors.retain(|(name, _)| name == "background");
        let own = colors.pop().map(|(_, color)| color);
        own.unwrap_or_else(|| Theme::standard(is_dark).token("background"))
            .map(|channel| channel as f32)
    });
    for candidate in &candidates {
        let page = match pages.entry(candidate.source.as_str()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let mut page = prepare_source(
                    target.as_deref(),
                    &candidate.source,
                    env,
                    &libraries,
                    false,
                )?;
                page.simulate_mocks = true;
                entry.insert(page)
            }
        };
        let background = if candidate.scenario.theme.as_deref() == Some("dark") {
            dark
        } else {
            light
        };
        let raster = capture(HostedShot::preview(
            page,
            &candidate.scenario,
            candidate.scale,
            remaining,
            Some(background),
        ))?;
        let tile = Tile::from_layer(&raster.pixels)?;
        remaining = remaining
            .checked_sub(u64::from(tile.width) * u64::from(tile.height))
            .ok_or("Preview exceeds 16 megapixels")?;
        tiles.push(tile);
        let scale = candidate.scale;
        let scale = if scale.fract() == 0. {
            format!("{scale:.1}")
        } else {
            scale.to_string()
        };
        let label = format!(
            "{} · {}×{} @{scale}x",
            candidate.label, raster.width as u32, raster.height as u32
        );
        entries.push((label, raster.rows));
        pictures.push(raster.pixels);
    }
    let layout = SheetLayout::new(&tiles).ok_or("Empty sheet")?;
    let labels = raster_labels(&entries, &layout, &mut capture)?;
    write_png(&output, &sheet::compose(&layout, &pictures, &labels)?)?;
    let entries: Vec<_> = entries
        .iter()
        .map(|(label, rows)| (label.as_str(), rows.as_slice()))
        .collect();
    let fields = [
        ("variants", Value::list(variant_reports(&entries))),
        ("width", Value::Int(i64::from(layout.width))),
        ("height", Value::Int(i64::from(layout.height))),
        ("png", Value::string(&output.to_string_lossy())),
    ];
    let result = Record::from_pairs(
        fields
            .into_iter()
            .chain(parsed.json.then_some(("ok", Value::Bool(true))))
            .map(|(key, value)| (key.into(), value)),
    );
    Ok(encode(&Value::Record(result)))
}

fn raster_labels(
    entries: &[(String, Vec<Value>)],
    layout: &SheetLayout<'_>,
    capture: &mut impl FnMut(HostedShot<'_>) -> Result<PreviewRaster, String>,
) -> Result<Vec<PictureLayer>, String> {
    let env = Environment::default();
    let page = prepare_source(None, LABEL_SOURCE, &env, &env.libraries, false)?;
    entries
        .iter()
        .enumerate()
        .map(|(index, (label, _))| {
            let frame = layout.label(index).ok_or("Invalid preview label frame")?;
            let mut scenario = Scenario {
                width: Some(frame.width),
                height: Some(frame.height),
                ..Scenario::default()
            };
            scenario
                .state
                .insert("caption".into(), Value::string(label));
            scenario
                .state
                .insert("cellWidth".into(), Value::Int(frame.width as i64));
            let raster = capture(HostedShot::preview(
                &page,
                &scenario,
                1.,
                frame.width as u64 * frame.height as u64,
                None,
            ))?;
            Ok(raster.pixels)
        })
        .collect()
}

#[derive(Debug)]
pub struct Candidate {
    pub source: String,
    pub skin: String,
    pub scenario: Scenario,
    pub label: String,
    pub scale: f64,
}

fn object_list(value: &Value) -> Option<&[Value]> {
    value
        .as_list()
        .filter(|items| items.iter().all(|item| item.as_record().is_some()))
}

pub fn decode_variants(input: &str) -> Result<Vec<Value>, String> {
    let value = if let Some(path) = variant_file(input) {
        let bytes = files::bytes(path, json::BYTE_LIMIT, true)?;
        std::str::from_utf8(&bytes).ok().and_then(json::parse)
    } else {
        json::parse(input)
    };
    value
        .as_ref()
        .and_then(object_list)
        .map(<[Value]>::to_vec)
        .ok_or_else(|| "Expected a JSON array of preview variants".into())
}

fn variant_file(input: &str) -> Option<&Path> {
    let path = Path::new(input);
    (!input.trim_start().starts_with('[') && path.exists()).then_some(path)
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(_) | Value::Double(_) | Value::Bool(_) => value.as_double(),
        _ => None,
    }
}

pub fn candidates(
    variants: &[Value],
    source: &str,
    scenarios: Option<&Scenarios>,
    skins: &[&str],
    mut edit: impl FnMut(&str, &[Value]) -> Result<String, String>,
) -> Result<Vec<Candidate>, String> {
    if !(1..=MAX_TILES).contains(&variants.len()) {
        return Err("Expected 1 to 12 variants".into());
    }
    let mut all_skins = Vec::with_capacity(skins.len() + 1);
    all_skins.push("builtin");
    all_skins.extend_from_slice(skins);
    all_skins[1..].sort_unstable();
    let mut result = Vec::new();
    for item in variants {
        if item.as_record().is_none() {
            return Err("Expected a JSON array of preview variants".into());
        }
        let skin = item.string("skin").unwrap_or("builtin");
        let theme = item.string("theme");
        if (!matches!(skin, "builtin" | "all") && !skins.contains(&skin))
            || theme.is_some_and(|name| !matches!(name, "light" | "dark" | "both"))
        {
            return Err("Unknown skin or theme".into());
        }
        let scale = number(item.field("scale")).unwrap_or(1.);
        let mut scenario = match scenarios {
            Some(file) => file
                .resolve(item.string("scenario").unwrap_or("default"))?
                .clone(),
            None => Scenario::default(),
        };
        scenario.width = number(item.field("width")).or(scenario.width);
        scenario.height = number(item.field("height")).or(scenario.height);
        if !(0.5..=3.).contains(&scale)
            || !(1. ..=2048.).contains(&scenario.width.unwrap_or(400.))
            || !(1. ..=2048.).contains(&scenario.height.unwrap_or(700.))
        {
            return Err("Scale must be 0.5–3 and dimensions 1–2048".into());
        }
        let edited;
        let text = if item.contains("edits") {
            let changes = object_list(item.field("edits"))
                .filter(|changes| !changes.is_empty())
                .ok_or("Expected candidate edits")?;
            edited = edit(source, changes)?;
            edited.as_str()
        } else {
            source
        };
        let themes: &[_] = if theme == Some("both") {
            &["light", "dark"]
        } else {
            &[theme.or(scenario.theme.as_deref()).unwrap_or("light")]
        };
        let selected_skins = if skin == "all" {
            &all_skins[..]
        } else {
            std::slice::from_ref(&skin)
        };
        let title: String = characters(item.string("label").unwrap_or(""))
            .take(MAX_LABEL_CHARACTERS)
            .collect();
        for &skin in selected_skins {
            for &theme in themes {
                if result.len() == MAX_TILES {
                    return Err("Expanded sheet exceeds 12 variants".into());
                }
                let scenario = Scenario {
                    theme: Some(theme.into()),
                    ..scenario.clone()
                };
                let label = [title.as_str(), skin, theme]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                result.push(Candidate {
                    source: text.into(),
                    skin: skin.into(),
                    scenario,
                    label,
                    scale,
                });
            }
        }
    }
    Ok(result)
}

pub fn variant_reports(tiles: &[(&str, &[Value])]) -> Vec<Value> {
    let Some((_, reference)) = tiles.first() else {
        return vec![];
    };
    tiles
        .iter()
        .enumerate()
        .map(|(index, (label, rows))| {
            let changes = if index == 0 {
                Value::list(vec![])
            } else {
                elements::compare(reference, rows, 0., 0, MAX_REPORTED_CHANGES)
            };
            object([("label", Value::string(label)), ("changes", changes)])
        })
        .collect()
}

#[derive(Clone, Copy)]
pub struct Tile {
    pub width: u32,
    pub height: u32,
}

impl Tile {
    fn from_layer(layer: &PictureLayer) -> Result<Self, String> {
        let area = layer.area();
        let width = u32::try_from(area.columns.end - area.columns.start);
        let height = u32::try_from(area.rows.end - area.rows.start);
        match (width, height) {
            (Ok(width), Ok(height)) if width > 0 && height > 0 => Ok(Self { width, height }),
            _ => Err("Invalid preview image size".into()),
        }
    }
}

pub struct SheetLayout<'a> {
    pub width: u32,
    pub height: u32,
    columns: u32,
    cell: Tile,
    tiles: &'a [Tile],
}

impl<'a> SheetLayout<'a> {
    pub fn new(tiles: &'a [Tile]) -> Option<Self> {
        if tiles.is_empty()
            || tiles.len() > MAX_TILES
            || tiles.iter().any(|tile| tile.width == 0 || tile.height == 0)
        {
            return None;
        }
        let count = tiles.len() as u32;
        let columns = if count == 4 { 2 } else { count.min(3) };
        let cell = Tile {
            width: tiles.iter().map(|tile| tile.width).max()?.clamp(290, 520),
            height: tiles.iter().map(|tile| tile.height).max()?.min(760),
        };
        Some(Self {
            width: columns * (cell.width + GUTTER) + GUTTER,
            height: count.div_ceil(columns) * (cell.height + ROW_GUTTER) + 12,
            columns,
            cell,
            tiles,
        })
    }

    fn origin(&self, index: usize) -> Option<(u32, u32)> {
        self.tiles.get(index)?;
        let index = index as u32;
        Some((
            GUTTER + index % self.columns * (self.cell.width + GUTTER),
            self.height - index / self.columns * (self.cell.height + ROW_GUTTER),
        ))
    }

    pub fn label(&self, index: usize) -> Option<Frame> {
        let (x, top) = self.origin(index)?;
        Some(Frame {
            x: f64::from(x),
            y: f64::from(self.height - (top - 13)),
            width: f64::from(self.cell.width),
            height: 18.,
        })
    }

    pub fn picture(&self, index: usize) -> Option<Frame> {
        let (x, top) = self.origin(index)?;
        let tile = self.tiles[index];
        let cell_width = f64::from(self.cell.width);
        let scale = (cell_width / f64::from(tile.width))
            .min(f64::from(self.cell.height) / f64::from(tile.height))
            .min(1.);
        let width = f64::from(tile.width) * scale;
        let height = f64::from(tile.height) * scale;
        let bottom_up_y = f64::from(top - 40) - height;
        Some(Frame {
            x: f64::from(x) + (cell_width - width) / 2.,
            y: f64::from(self.height) - (bottom_up_y + height),
            width,
            height,
        })
    }

    pub fn fits(width: f64, height: f64, scale: f64, after: &[Tile]) -> bool {
        let area = width * height * scale * scale;
        let free = after.iter().try_fold(PIXEL_BUDGET, |budget, tile| {
            budget.checked_sub(u64::from(tile.width) * u64::from(tile.height))
        });
        area.is_finite() && area > 0. && free.is_some_and(|budget| area <= budget as f64)
    }
}
