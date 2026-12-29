use super::{
    Prepared, Screen,
    drive::{bounds, everything, validation},
    prepare, registry, sites,
};
use crate::{
    Record, Value,
    arguments::{Arguments, Configured, OPTIONS},
    check::Environment,
    files,
    protocol::{encode, object, printed},
    scenario::{Scenario, Scenarios},
};
use loom_render::{
    Frame,
    list::Surface,
    picture_layer::PictureLayer,
    runtime::{Display, Grid},
    scene_drawing::SceneDrawing,
    software::{PaintError, paint},
};
pub use loom_runtime::page::Snapshot as PageSnapshot;
use loom_runtime::{display::Scene, layout::page::TextHost};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
};

mod png;

pub struct Snapshot {
    pub width: u32,
    pub height: u32,
    pub layers: usize,
    pub png: Vec<u8>,
    inspection: Option<Inspection>,
}

struct Inspection {
    tree: String,
    layout: String,
}

pub fn capture(file: &Path, env: &Environment, scenario: &Scenario) -> Result<Snapshot, String> {
    let libraries = registry(file, env)?;
    let page = prepare_capture(file, env, &libraries, false)?;
    capture_page(&page, scenario, false)
}

fn prepare_capture<'a>(
    file: &Path,
    env: &'a Environment,
    libraries: &'a loom_compiler::libraries::Libraries,
    include_tree: bool,
) -> Result<Prepared<'a>, String> {
    let source = fs::read_to_string(file).map_err(|error| error.to_string())?;
    prepare_source(Some(file), &source, env, libraries, include_tree)
}

pub(super) fn prepare_source<'a>(
    file: Option<&Path>,
    source: &str,
    env: &'a Environment,
    libraries: &'a loom_compiler::libraries::Libraries,
    include_tree: bool,
) -> Result<Prepared<'a>, String> {
    let root = file.map(files::module_root);
    let resolve = |name: &str, from: Option<&str>| match root {
        Some(root) => env.resolve(root, name, from),
        None => env
            .modules
            .get(name)
            .map(|text| loom_compiler::ModuleSource {
                id: name.into(),
                text: text.clone(),
            })
            .ok_or_else(|| format!("module {name} not found")),
    };
    let options = loom_compiler::Options {
        libraries,
        trust: env.trust,
        prelude: env.prelude.as_ref(),
        resolver: Some(&resolve),
        source_id: file.and_then(Path::to_str),
        lints: false,
        pixels: false,
    };
    let source = source.trim_start_matches('\u{feff}');
    let symbols_file = file.filter(|_| include_tree);
    let compiled = match symbols_file {
        Some(file) => files::compile_symbols(file, source, &options),
        None => files::compile_file(source, &options, false),
    }
    .map_err(|error| error.to_string())?;
    let source_sites = symbols_file.map(|file| {
        sites(&compiled, |module| {
            let path = module.map_or(file, Path::new);
            let relative = file
                .parent()
                .and_then(|folder| path.strip_prefix(folder).ok());
            relative.unwrap_or(path).display().to_string()
        })
    });
    let mut page = prepare(
        compiled.document,
        libraries,
        env,
        compiled.document_functions,
    )?;
    if let Some(sites) = source_sites {
        page.sites = sites;
    }
    Ok(page)
}

fn capture_page(
    page: &Prepared<'_>,
    scenario: &Scenario,
    include_tree: bool,
) -> Result<Snapshot, String> {
    scenario.validate(&page.compiled, page.registry)?;
    Screen::run(page, scenario, |screen| {
        for action in &scenario.actions {
            screen.action(action)?;
        }
        let size = screen.viewport.size;
        let frame = Frame {
            width: size.width,
            height: size.height,
            ..Frame::default()
        };
        let surface = Surface {
            width: size.width as f32,
            height: size.height as f32,
            scale: 2.,
            effects: true,
        };
        let grid = Grid {
            backing: f64::from(surface.scale),
            ..Grid::default()
        };
        let mut scene = Scene::default();
        screen.snapshot_scene(grid, &mut scene);
        let drawing = SceneDrawing::new(&scene, frame, &(), &Display::default())
            .map_err(|error| format!("could not prepare screenshot: {error:?}"))?;
        let image =
            paint(surface, drawing.list(), &drawing.content).map_err(|error| match error {
                PaintError::Unsupported(feature) => format!("screenshot cannot draw {feature}"),
                PaintError::Invalid(error) => format!("could not draw screenshot: {error:?}"),
            })?;
        let mut display = Display::default();
        screen.draw_at(grid, &mut display);
        snapshot(&image, screen, display.layers.len(), include_tree)
    })
}

fn snapshot(
    image: &PictureLayer,
    screen: &mut Screen<'_>,
    layers: usize,
    include_tree: bool,
) -> Result<Snapshot, String> {
    let area = image.area();
    let width = (area.columns.end - area.columns.start) as u32;
    let height = (area.rows.end - area.rows.start) as u32;
    let png = png::encode(width, height, image.bgra()).ok_or("could not encode screenshot PNG")?;
    let inspection = include_tree.then(|| inspect(screen)).transpose()?;
    Ok(Snapshot {
        width,
        height,
        layers,
        png,
        inspection,
    })
}

pub(super) enum CaptureError {
    EmptyArea,
    Failed(String),
}

pub(super) fn capture_screen(
    screen: &mut Screen<'_>,
    scale: f32,
    crop: Option<Frame>,
) -> Result<(u32, u32, Vec<u8>), CaptureError> {
    let size = screen.viewport.size;
    let frame = Frame {
        width: size.width,
        height: size.height,
        ..Frame::default()
    };
    let surface = Surface {
        width: size.width as f32,
        height: size.height as f32,
        scale,
        effects: true,
    };
    let grid = Grid {
        backing: f64::from(surface.scale),
        ..Grid::default()
    };
    let mut scene = Scene::default();
    screen.snapshot_scene(grid, &mut scene);
    let drawing = SceneDrawing::new(&scene, frame, &(), &Display::default())
        .map_err(|error| CaptureError::Failed(format!("could not prepare screenshot: {error:?}")))?;
    let image = paint(surface, drawing.list(), &drawing.content).map_err(|error| match error {
        PaintError::Unsupported(feature) => {
            CaptureError::Failed(format!("screenshot cannot draw {feature}"))
        }
        PaintError::Invalid(error) => {
            CaptureError::Failed(format!("could not draw screenshot: {error:?}"))
        }
    })?;
    let area = image.area();
    let img_w = area.columns.end - area.columns.start;
    let img_h = area.rows.end - area.rows.start;
    if img_w <= 0 || img_h <= 0 {
        return Err(CaptureError::EmptyArea);
    }
    if let Some(f) = crop {
        if !f.x.is_finite()
            || !f.y.is_finite()
            || !f.width.is_finite()
            || !f.height.is_finite()
            || f.width <= 0.
            || f.height <= 0.
        {
            return Err(CaptureError::EmptyArea);
        }
        let scale = f64::from(scale);
        let ox = area.columns.start as f64;
        let oy = area.rows.start as f64;
        let x0 = ((f.x * scale).floor() - ox).clamp(0., img_w as f64) as usize;
        let y0 = ((f.y * scale).floor() - oy).clamp(0., img_h as f64) as usize;
        let x1 = (((f.x + f.width) * scale).ceil() - ox).clamp(0., img_w as f64) as usize;
        let y1 = (((f.y + f.height) * scale).ceil() - oy).clamp(0., img_h as f64) as usize;
        if x1 <= x0 || y1 <= y0 {
            return Err(CaptureError::EmptyArea);
        }
        let crop_w = x1 - x0;
        let crop_h = y1 - y0;
        let stride = usize::try_from(img_w)
            .ok()
            .and_then(|width| width.checked_mul(4))
            .ok_or_else(|| CaptureError::Failed("screenshot dimensions overflow".into()))?;
        let bgra = image.bgra();
        let mut cropped = Vec::with_capacity(crop_w * crop_h * 4);
        for row in y0..y1 {
            let start = row * stride + x0 * 4;
            let end = row * stride + x1 * 4;
            let Some(slice) = bgra.get(start..end) else {
                return Err(CaptureError::Failed("screenshot buffer is truncated".into()));
            };
            cropped.extend_from_slice(slice);
        }
        let w = u32::try_from(crop_w)
            .map_err(|_| CaptureError::Failed("screenshot dimensions overflow".into()))?;
        let h = u32::try_from(crop_h)
            .map_err(|_| CaptureError::Failed("screenshot dimensions overflow".into()))?;
        let png = png::encode(w, h, &cropped)
            .ok_or_else(|| CaptureError::Failed("could not encode screenshot PNG".into()))?;
        Ok((w, h, png))
    } else {
        let w = u32::try_from(img_w)
            .map_err(|_| CaptureError::Failed("screenshot dimensions overflow".into()))?;
        let h = u32::try_from(img_h)
            .map_err(|_| CaptureError::Failed("screenshot dimensions overflow".into()))?;
        let png = png::encode(w, h, image.bgra())
            .ok_or_else(|| CaptureError::Failed("could not encode screenshot PNG".into()))?;
        Ok((w, h, png))
    }
}

pub(super) fn encode_picture(image: &PictureLayer) -> Option<Vec<u8>> {
    let area = image.area();
    let width = u32::try_from(area.columns.end - area.columns.start).ok()?;
    let height = u32::try_from(area.rows.end - area.rows.start).ok()?;
    png::encode(width, height, image.bgra())
}

fn inspect(screen: &mut Screen<'_>) -> Result<Inspection, String> {
    let rows = everything(screen, true)?;
    let layout = validation::validate(screen, &rows, bounds(screen));
    let tree = rows.into_iter().map(|row| snapshot_row(&row.fields));
    Ok(Inspection {
        tree: printed(&Value::list(tree.collect())),
        layout: printed(&Value::list(
            layout.iter().map(|issue| issue.value()).collect(),
        )),
    })
}

fn snapshot_row(row: &Value) -> Value {
    let Some(fields) = row.as_record() else {
        return Value::Record(Record::empty());
    };
    let mut selected = Record::from_pairs(
        fields
            .iter()
            .filter(|(name, _)| {
                matches!(
                    name.as_ref(),
                    "id" | "kind"
                        | "path"
                        | "frame"
                        | "text"
                        | "visible"
                        | "label"
                        | "role"
                        | "more"
                )
            })
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    if let Some(style) = fields.get("style").and_then(Value::as_record) {
        let details = style
            .iter()
            .filter(|(name, _)| !name.ends_with("From"))
            .map(|(name, value)| (name.clone(), value.clone()));
        selected.set("style", Value::Record(Record::from_pairs(details)));
    }
    Value::Record(selected)
}

pub fn command(args: &[String]) -> Result<String, String> {
    command_using(args, capture_page)
}

pub fn command_with_host(
    args: &[String],
    mut capture: impl FnMut(HostedShot<'_>) -> Result<Snapshot, String>,
) -> Result<String, String> {
    command_using(args, |page, scenario, include_tree| {
        capture(HostedShot {
            page,
            scenario,
            include_tree,
            backing: HostedShot::BACKING,
            pixel_limit: None,
            background: None,
        })
    })
}

pub struct HostedShot<'a> {
    page: &'a Prepared<'a>,
    pub scenario: &'a Scenario,
    include_tree: bool,
    backing: f64,
    pixel_limit: Option<u64>,
    background: Option<[f32; 4]>,
}

pub struct PreviewRaster {
    pub pixels: PictureLayer,
    pub width: f64,
    pub height: f64,
    pub rows: Vec<Value>,
}

impl<'a> HostedShot<'a> {
    pub const BACKING: f64 = 2.;

    pub(super) fn preview(
        page: &'a Prepared<'a>,
        scenario: &'a Scenario,
        backing: f64,
        remaining_pixels: u64,
        background: Option<[f32; 4]>,
    ) -> Self {
        Self {
            page,
            scenario,
            include_tree: false,
            backing,
            pixel_limit: Some(remaining_pixels),
            background,
        }
    }

    pub fn backing(&self) -> f64 {
        self.backing
    }

    pub fn background(&self) -> Option<[f32; 4]> {
        self.background
    }

    pub fn capture(
        self,
        host: &mut impl TextHost,
        paint: impl FnOnce(Surface, PageSnapshot<'_, '_>) -> Result<PictureLayer, String>,
    ) -> Result<Snapshot, String> {
        let include_tree = self.include_tree;
        self.rasterize(host, paint, |screen, layers, image| {
            snapshot(&image, screen, layers, include_tree)
        })
    }

    pub fn preview_raster(
        self,
        host: &mut impl TextHost,
        paint: impl FnOnce(Surface, PageSnapshot<'_, '_>) -> Result<PictureLayer, String>,
    ) -> Result<PreviewRaster, String> {
        self.rasterize(host, paint, |screen, _, pixels| {
            let size = screen.viewport.size;
            Ok(PreviewRaster {
                pixels,
                width: size.width,
                height: size.height,
                rows: everything(screen, true)?
                    .into_iter()
                    .map(|row| row.fields)
                    .collect(),
            })
        })
    }

    fn rasterize<T>(
        self,
        host: &mut impl TextHost,
        paint: impl FnOnce(Surface, PageSnapshot<'_, '_>) -> Result<PictureLayer, String>,
        finish: impl FnOnce(&mut Screen<'_>, usize, PictureLayer) -> Result<T, String>,
    ) -> Result<T, String> {
        let Self {
            page,
            scenario,
            backing,
            pixel_limit,
            ..
        } = self;
        scenario.validate(&page.compiled, page.registry)?;
        Screen::run_measured(page, scenario, host, backing, |screen| {
            for action in &scenario.actions {
                screen.action(action)?;
            }
            let (layers, image) = rasterize_screen(screen, backing, pixel_limit, paint)?;
            finish(screen, layers, image)
        })
    }
}

pub type Paint<'a> = dyn Fn(Surface, PageSnapshot<'_, '_>) -> Result<PictureLayer, String> + 'a;

pub(super) fn rasterize_screen(
    screen: &mut Screen<'_>,
    backing: f64,
    pixel_limit: Option<u64>,
    paint: impl FnOnce(Surface, PageSnapshot<'_, '_>) -> Result<PictureLayer, String>,
) -> Result<(usize, PictureLayer), String> {
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let size = screen.viewport.size;
    let mut surface = Surface {
        width: size.width as f32,
        height: size.height as f32,
        scale: backing as f32,
        effects: true,
    };
    if let Some(limit) = pixel_limit {
        if size.width * size.height * backing * backing > limit as f64 {
            return Err("Preview exceeds 16 megapixels".into());
        }
        surface.width = preview_extent(size.width, backing);
        surface.height = preview_extent(size.height, backing);
    }
    surface
        .validate()
        .map_err(|error| format!("invalid screenshot surface: {error:?}"))?;
    let grid = Grid {
        backing,
        ..Grid::default()
    };
    let mut display = Display::default();
    screen.draw_at(grid, &mut display);
    if !display.is_complete() {
        return Err("could not prepare complete screenshot display".into());
    }
    display
        .append_field_labels(&screen.viewport.page, &screen.runtime)
        .map_err(|error| format!("could not prepare screenshot: {error:?}"))?;
    let session_id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let frame = PageSnapshot {
        session_id,
        seconds: screen.seconds(),
        moves_on: false,
        pager_turns: &[],
        resources: 0,
        revision: screen.runtime.revision(),
        session: &screen.runtime,
        layout: &screen.viewport.page,
        display: &display,
        access: &[],
        effects: &[],
        viewport: size,
        tooltip: None,
        edit_menus: Default::default(),
    };
    Ok((display.layers.len(), paint(surface, frame)?))
}

fn preview_extent(points: f64, backing: f64) -> f32 {
    let pixels = (points * backing).floor();
    let extent = (pixels / backing) as f32;
    if extent * backing as f32 > pixels as f32 {
        extent.next_down()
    } else {
        extent
    }
}

fn command_using(
    args: &[String],
    mut capture: impl FnMut(&Prepared<'_>, &Scenario, bool) -> Result<Snapshot, String>,
) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend(["--scenario", "--all"]);
    let parsed = Arguments::parse("shot", args, &options, &["--dark", "--rtl", "--tree"])?;
    let all = parsed.values.get("--all");
    let selected = parsed.values.get("--scenario").copied();
    let dark = parsed.flags.contains("--dark");
    let rtl = parsed.flags.contains("--rtl");
    parsed.require("shot", if all.is_some() { 1..=1 } else { 2..=2 })?;
    if all.is_some() && (selected.is_some() || dark) {
        return Err(
            "--all renders every scenario in both themes; leave out --scenario and --dark".into(),
        );
    }
    let include_tree =
        parsed.flags.contains("--tree") || std::env::var("LOOM_SHOT_TREE").as_deref() == Ok("1");
    let configured = parsed.runtime_environment()?;
    let file = files::screen(configured.root.as_deref(), parsed.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", parsed.words[0]))?;
    let protected = if include_tree {
        protected_inputs(Some(&file), &parsed, &configured)
    } else {
        Vec::new()
    };
    let scenarios = Scenarios::load(&file)?;
    let render = |name, dark| -> Result<Scenario, String> {
        let mut scenario = scenarios.resolve(name)?.clone();
        if dark {
            scenario.theme = Some("dark".into());
        }
        if rtl {
            scenario.direction = Some("rtl".into());
        }
        Ok(scenario)
    };
    if let Some(folder) = all {
        let folder = output_path(folder)?;
        let stem = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or("invalid screen name")?;
        let mut outputs = Vec::new();
        for scenario_name in scenarios.names() {
            let scenario = render(scenario_name, false)?;
            let themes = if scenario.theme.is_some() {
                &[false][..]
            } else {
                &[false, true][..]
            };
            for &dark in themes {
                let filename = format!(
                    "{stem}-{scenario_name}{}{}.png",
                    if dark { "-dark" } else { "" },
                    if rtl { "-rtl" } else { "" },
                );
                let path = Path::new(&filename);
                if path.file_name() != Some(path.as_os_str()) || filename.contains(['/', '\\']) {
                    return Err(format!("invalid output name for scenario {scenario_name}"));
                }
                let scenario = render(scenario_name, dark)?;
                let theme = scenario.theme.as_deref().unwrap_or("light");
                let owner = format!("scenario {scenario_name:?} ({theme})");
                outputs.push((filename, scenario, owner));
            }
        }
        let libraries = registry(&file, &configured.env)?;
        let page = prepare_capture(&file, &configured.env, &libraries, include_tree)?;
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        for (filename, _, _) in &outputs {
            for path in output_paths(&folder.join(filename), include_tree) {
                check_output(&path, &protected)?;
            }
        }
        let stage = OutputStage::new(&folder)?;
        for (filename, _, owner) in &outputs {
            let path = stage.0.join(filename);
            match fs::File::create_new(&path) {
                Ok(mut file) => file
                    .write_all(owner.as_bytes())
                    .map_err(|error| format!("{filename}: {error}"))?,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    let previous =
                        fs::read_to_string(path).map_err(|error| format!("{filename}: {error}"))?;
                    return Err(format!(
                        "shot --all would write {filename} for both {previous} and {owner}. Rename one of the scenarios."
                    ));
                }
                Err(error) => return Err(format!("{filename}: {error}")),
            }
        }
        for (filename, scenario, _) in &outputs {
            stage.write_shot(
                Path::new(filename),
                &capture(&page, scenario, include_tree)?,
            )?;
        }
        let mut written = Vec::new();
        for (filename, _, _) in &outputs {
            let path = folder.join(filename);
            stage.publish_shot(Path::new(filename), &path, include_tree)?;
            written.push(Value::string(&path.to_string_lossy()));
        }
        if parsed.json {
            return Ok(encode(&object([
                ("ok", Value::Bool(true)),
                ("png", Value::list(written)),
            ])));
        }
        let names = outputs
            .iter()
            .map(|(name, _, _)| format!("  {name}"))
            .collect::<Vec<_>>();
        return Ok(format!(
            "Rendered {} shots into {}:\n{}",
            outputs.len(),
            folder.display(),
            names.join("\n")
        ));
    }

    let name = selected.unwrap_or("default");
    let scenario = render(name, dark)?;
    let destination = parsed.words[1];
    if matches!(
        destination.rsplit(std::path::is_separator).next(),
        Some("" | "." | "..")
    ) {
        return Err("the output path must name a file".into());
    }
    let path = output_path(destination)?;
    let source = file.canonicalize().ok();
    if source.is_some()
        && output_paths(&path, include_tree).any(|output| output.canonicalize().ok() == source)
    {
        return Err("the output path would overwrite the input source".into());
    }
    if include_tree {
        for output in output_paths(&path, true) {
            check_output(&output, &protected)?;
        }
    }
    let libraries = registry(&file, &configured.env)?;
    let page = prepare_capture(&file, &configured.env, &libraries, include_tree)?;
    let shot = capture(&page, &scenario, include_tree)?;
    let stage = OutputStage::new(path.parent().ok_or("invalid screenshot path")?)?;
    let name_in_stage = Path::new("image.png");
    stage.write_shot(name_in_stage, &shot)?;
    stage.publish_shot(name_in_stage, &path, include_tree)?;
    let theme = scenario.theme.as_deref().unwrap_or("light");
    if parsed.json {
        return Ok(encode(&object([
            ("ok", Value::Bool(true)),
            ("png", Value::string(&path.to_string_lossy())),
            ("width", Value::Int(i64::from(shot.width))),
            ("height", Value::Int(i64::from(shot.height))),
            ("scenario", Value::string(name)),
            ("theme", Value::string(theme)),
            ("layers", Value::Int(shot.layers as i64)),
        ])));
    }
    Ok(format!(
        "Rendered {} ({}×{}, scenario {name}, theme {theme})",
        path.display(),
        shot.width,
        shot.height
    ))
}

pub(super) fn output_path(path: &str) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|error| error.to_string())?;
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                output.pop();
            }
            Component::CurDir => {}
            part => output.push(part),
        }
    }
    Ok(output)
}

pub(super) fn write_png(path: &Path, bytes: &[u8]) -> Result<(), String> {
    check_output(path, &[])?;
    let stage = OutputStage::new(path.parent().ok_or("invalid PNG path")?)?;
    let image = stage.0.join("image.png");
    fs::write(&image, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    fs::rename(image, path).map_err(|error| format!("{}: {error}", path.display()))
}

fn sidecar_paths(path: &Path) -> [PathBuf; 2] {
    [
        path.with_added_extension("json"),
        path.with_added_extension("layout"),
    ]
}

fn output_paths(path: &Path, include_tree: bool) -> impl Iterator<Item = PathBuf> {
    std::iter::once(path.to_owned()).chain(
        include_tree
            .then(|| sidecar_paths(path))
            .into_iter()
            .flatten(),
    )
}

pub(super) fn protected_inputs(
    file: Option<&Path>,
    parsed: &Arguments<'_>,
    configured: &Configured,
) -> Vec<PathBuf> {
    let screen = file.into_iter().flat_map(|file| {
        std::iter::once(file.to_owned()).chain(
            ["mock.json", "mock.loom", "libraries.json"]
                .map(|extension| file.with_extension(extension)),
        )
    });
    let prelude = configured
        .prelude
        .as_ref()
        .and_then(|(path, _)| path.clone());
    screen
        .chain(parsed.libraries.iter().copied().map(PathBuf::from))
        .chain(prelude)
        .chain(configured.profile_inputs.iter().cloned())
        .filter_map(|input| input.canonicalize().ok())
        .collect()
}

pub(super) fn check_output(path: &Path, protected: &[PathBuf]) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_)
            if !protected.is_empty()
                && path
                    .canonicalize()
                    .is_ok_and(|resolved| protected.contains(&resolved)) =>
        {
            Err(format!("{}: would overwrite an input file", path.display()))
        }
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(format!(
            "{}: expected a regular output file",
            path.display()
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

struct OutputStage(PathBuf);

impl OutputStage {
    fn new(parent: &Path) -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".loom-shot-{}-{index}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("{}: {error}", path.display())),
            }
        }
    }

    fn write_shot(&self, name: &Path, shot: &Snapshot) -> Result<(), String> {
        let write = |path: &Path, bytes: &[u8]| {
            fs::write(self.0.join(path), bytes)
                .map_err(|error| format!("{}: {error}", path.display()))
        };
        write(name, &shot.png)?;
        if let Some(inspection) = &shot.inspection {
            let [tree, layout] = sidecar_paths(name);
            write(&tree, inspection.tree.as_bytes())?;
            write(&layout, inspection.layout.as_bytes())?;
        }
        Ok(())
    }

    fn publish_shot(&self, name: &Path, path: &Path, include_tree: bool) -> Result<(), String> {
        for (name, path) in output_paths(name, include_tree).zip(output_paths(path, include_tree)) {
            fs::rename(self.0.join(name), &path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
        Ok(())
    }
}

impl Drop for OutputStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
