use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, Bounds, DevicePixels, Font, FontData, FontFallbacks, FontId, FontMetrics, FontRun, FontWeight, GenericFontFamily, GlyphId, Hsla, LineLayout, MissingGlyphSink, Pixels, PlatformTextSystem,
    Point, RenderGlyphParams, ShapedRun, SharedString, Size, TextRenderingMode, font, px,
};
use gpui_renderer_wgpu::CosmicTextSystem;
use icu_locale_core::Locale;
use icu_locale_fallback::{LocaleFallbackConfig, LocaleFallbackPriority, LocaleFallbacker};
use memmap2::MmapOptions;
use skrifa::{FontRef, MetadataProvider, charmap::Charmap, raw::FileRef, string::StringId};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, ThreadId},
};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

const FOLDER: &str = "/system/fonts";
const FAMILY: &str = "Roboto";
const MONOSPACED: &str = "Droid Sans Mono";
const SERIF: &str = "Noto Serif";
const FIRST: [&str; 5] = ["Roboto-Regular.ttf", "DroidSansMono.ttf", "NotoSerif-Regular.ttf", "NotoColorEmoji.ttf", "NotoColorEmojiFlags.ttf"];
const FIRST_OF_OTHER_SCRIPTS: char = '\u{590}';
const MOST_KEPT: usize = 4096;

pub struct AndroidTextSystem {
    system: CosmicTextSystem,
    files: Vec<FontFile>,
    asked: Mutex<HashSet<String>>,
    opening: Mutex<()>,
    choices: RwLock<HashMap<String, Option<usize>>>,
    fonts: RwLock<HashMap<FontId, Font>>,
    fallbacks: RwLock<HashMap<(FontId, Vec<usize>), FontId>>,
    listener: Mutex<Option<(ThreadId, Arc<dyn MissingGlyphSink>)>>,
}

struct FontFile {
    path: PathBuf,
    name: String,
    face: &'static str,
    font: OnceLock<Option<(&'static [u8], Charmap<'static>)>>,
    is_added: AtomicBool,
}

impl PlatformTextSystem for AndroidTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        self.system.add_fonts(fonts)
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = sink.map(|sink| (thread::current().id(), sink));
    }

    fn all_font_names(&self) -> Vec<String> {
        self.system.all_font_names()
    }

    fn font_id(&self, font: &Font) -> anyhow::Result<FontId> {
        let named = |family: SharedString| {
            let font = Font { family, ..font.clone() };
            let id = self.system.font_id(&font)?;
            self.fonts.write().unwrap_or_else(PoisonError::into_inner).entry(id).or_insert(font);
            Ok(id)
        };
        match font.family.as_ref() {
            ".AppleSystemUIFontMonospaced" => named(MONOSPACED.into()),
            ".AppleSystemUIFontSerif" => named(SERIF.into()),
            _ => named(font.family.clone()),
        }
        .or_else(|_: anyhow::Error| named(FAMILY.into()))
    }

    fn generic_font_family(&self, family: GenericFontFamily) -> Option<SharedString> {
        self.system.generic_font_family(family)
    }

    fn font_data(&self, font: FontId) -> Option<FontData> {
        self.system.font_data(font)
    }

    fn fallback_font(&self, font: FontId, character: char, excluded: &[FontId]) -> Option<FontId> {
        let text = character.to_string();
        let run = self.with_fonts(&text, &[FontRun { len: text.len(), font_id: font }]).pop()?;
        self.system.fallback_font(run.font_id, character, excluded)
    }

    fn prewarm_fonts(&self, fonts: &[FontId]) {
        self.system.prewarm_fonts(fonts);
    }

    fn font_metrics(&self, font: FontId) -> FontMetrics {
        self.system.font_metrics(font)
    }

    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> anyhow::Result<Bounds<f32>> {
        self.system.typographic_bounds(font, glyph)
    }

    fn advance(&self, font: FontId, glyph: GlyphId) -> anyhow::Result<Size<f32>> {
        self.system.advance(font, glyph)
    }

    fn glyph_for_char(&self, font: FontId, character: char) -> Option<GlyphId> {
        self.system.glyph_for_char(font, character)
    }

    fn glyph_raster_size(&self, params: &RenderGlyphParams) -> Pixels {
        self.system.glyph_raster_size(params)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> anyhow::Result<Bounds<DevicePixels>> {
        self.system.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(&self, params: &RenderGlyphParams, bounds: Bounds<DevicePixels>) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.system.rasterize_glyph(params, bounds)
    }

    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        if text.chars().all(|character| character < FIRST_OF_OTHER_SCRIPTS) {
            let layout = self.system.layout_line(text, size, runs);
            let is_drawn = |shaped: &ShapedRun| runs.iter().any(|run| run.font_id == shaped.font_id) && shaped.glyphs.iter().all(|glyph| glyph.id != GlyphId(0));
            if layout.runs.iter().all(is_drawn) {
                return layout;
            }
        }
        let chosen = self.with_fonts(text, runs);
        let mut layout = self.system.layout_line(text, size, &chosen);
        for shaped in &mut layout.runs {
            if let Some((run, _)) = runs.iter().zip(&chosen).find(|(_, chosen)| chosen.font_id == shaped.font_id) {
                shaped.font_id = run.font_id;
            }
        }
        layout
    }

    fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
        self.system.recommended_rendering_mode(font, size)
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.system.glyph_dilation_for_color(color)
    }
}

impl AndroidTextSystem {
    pub fn open(folder: &Path, locale: &str) -> Self {
        let listed = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
        let mut names: Vec<String> = listed.filter(|name| !FIRST.contains(&name.as_str())).collect();
        names.sort_by_cached_key(|name| (!is_fallback(name), name.clone()));
        let face = face_ending(locale);
        let file = |name: &str| FontFile { path: folder.join(name), name: name.to_lowercase(), face, font: OnceLock::new(), is_added: AtomicBool::new(false) };
        let files: Vec<_> = FIRST.into_iter().chain(names.iter().map(String::as_str)).map(file).collect();
        let system = CosmicTextSystem::new_without_system_fonts(FAMILY);
        let own = script_of(locale).map(file_part).and_then(|script| files.iter().find(|file| file.name.contains(&script))).map(FontFile::group);
        add(&system, files.iter().enumerate().filter(|(index, file)| *index < FIRST.len() || own == Some(file.group())).map(|(_, file)| file));
        Self { system, files, asked: Mutex::default(), opening: Mutex::default(), choices: RwLock::default(), fonts: RwLock::default(), fallbacks: RwLock::default(), listener: Mutex::default() }
    }

    pub fn open_missing(&self) -> Vec<String> {
        let mut graphemes: Vec<_> = self.asked.lock().unwrap_or_else(PoisonError::into_inner).drain().collect();
        self.open_fonts(&graphemes);
        graphemes.retain(|grapheme| self.choice(grapheme).flatten().is_some());
        graphemes
    }

    fn with_fonts(&self, text: &str, runs: &[FontRun]) -> Vec<FontRun> {
        let (chosen, unknown) = self.choose(text, runs);
        if unknown.is_empty() {
            return chosen;
        }
        let (places, graphemes): (Vec<_>, Vec<_>) = unknown.into_iter().map(|(place, grapheme)| (place, grapheme.to_owned())).unzip();
        if let Some(sink) = self.sink_of_this_thread() {
            self.asked.lock().unwrap_or_else(PoisonError::into_inner).extend(graphemes);
            sink.report(self.system.missing_glyphs(text, runs, places));
            return chosen;
        }
        self.open_fonts(&graphemes);
        self.choose(text, runs).0
    }

    fn choose<'a>(&self, text: &'a str, runs: &[FontRun]) -> (Vec<FontRun>, Vec<(usize, &'a str)>) {
        let (mut chosen, mut unknown, mut start) = (runs.to_vec(), Vec::new(), 0);
        for run in &mut chosen {
            let part = text.get(start..start + run.len).unwrap_or_default();
            let is_drawn = |character| is_invisible(character) || self.system.glyph_for_char(run.font_id, character).is_some();
            if !part.chars().all(is_drawn) {
                let missing = part.grapheme_indices(true).filter(|(_, grapheme)| !grapheme.chars().all(is_drawn) && !grapheme.contains(is_private));
                let (letters, signs): (Vec<_>, Vec<_>) = missing.partition(|(_, grapheme)| grapheme.chars().any(|character| script(character).is_some()));
                let mut files: Vec<usize> = (0..FIRST.len()).collect();
                for (index, grapheme) in letters.into_iter().chain(signs) {
                    if !files.iter().rev().any(|&file| self.files[file].has(grapheme)) {
                        match self.choice(grapheme) {
                            Some(file) => files.extend(file),
                            None => unknown.push((start + index, grapheme)),
                        }
                    }
                }
                run.font_id = self.with_fallbacks(run.font_id, files);
            }
            start += run.len;
        }
        (chosen, unknown)
    }

    fn with_fallbacks(&self, font_id: FontId, files: Vec<usize>) -> FontId {
        let key = (font_id, files);
        if let Some(&known) = self.fallbacks.read().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return known;
        }
        let Some(font) = self.fonts.read().unwrap_or_else(PoisonError::into_inner).get(&font_id).cloned() else { return font_id };
        let own = font.fallbacks.iter().flat_map(|own| own.fallback_list().iter().cloned());
        let fallbacks = Some(FontFallbacks::from_fonts(own.chain(key.1.iter().filter_map(|&file| self.files[file].family())).collect()));
        let made = self.system.font_id(&Font { fallbacks, ..font }).unwrap_or(font_id);
        self.fallbacks.write().unwrap_or_else(PoisonError::into_inner).insert(key, made);
        made
    }

    fn choice(&self, grapheme: &str) -> Option<Option<usize>> {
        if let Some(&known) = self.choices.read().unwrap_or_else(PoisonError::into_inner).get(grapheme) {
            return Some(known);
        }
        let file = self.find(grapheme, false)?;
        if file.is_some_and(|file| !self.files[file].is_added.load(Ordering::Acquire)) {
            return None;
        }
        self.keep([(grapheme.to_owned(), file)]);
        Some(file)
    }

    fn keep(&self, found: impl IntoIterator<Item = (String, Option<usize>)>) {
        let mut choices = self.choices.write().unwrap_or_else(PoisonError::into_inner);
        if choices.len() > MOST_KEPT {
            choices.clear();
        }
        choices.extend(found);
    }

    fn open_fonts(&self, graphemes: &[String]) {
        let _opening = self.opening.lock().unwrap_or_else(PoisonError::into_inner);
        let found: Vec<_> = graphemes.iter().map(|grapheme| self.find(grapheme, true).flatten()).collect();
        let is_wanted = |file: &&FontFile| found.iter().flatten().any(|&found| self.files[found].group() == file.group());
        let new: Vec<_> = self.files.iter().filter(|file| !file.is_added.load(Ordering::Acquire)).filter(is_wanted).collect();
        if !new.is_empty() {
            read_ahead(self.files[..1].iter().chain(new.iter().copied()), &graphemes.concat());
            add(&self.system, new);
        }
        self.keep(graphemes.iter().cloned().zip(found));
    }

    fn find(&self, grapheme: &str, opens: bool) -> Option<Option<usize>> {
        let script = grapheme.chars().find_map(script).map(file_part);
        let is_named = |file: &usize| script.as_ref().is_some_and(|script| self.files[*file].name.contains(script));
        for file in (0..self.files.len()).filter(is_named).chain(0..self.files.len()) {
            if !opens && self.files[file].font.get().is_none() {
                return None;
            }
            if self.files[file].has(grapheme) {
                return Some(Some(file));
            }
        }
        Some(None)
    }

    fn sink_of_this_thread(&self) -> Option<Arc<dyn MissingGlyphSink>> {
        let listener = self.listener.lock().unwrap_or_else(PoisonError::into_inner);
        listener.as_ref().filter(|(thread, _)| *thread == thread::current().id()).map(|(_, sink)| sink.clone())
    }
}

impl FontFile {
    fn group(&self) -> &str {
        self.name.split(['-', '.']).next().unwrap_or(&self.name)
    }

    fn family(&self) -> Option<String> {
        let font = FontRef::from_index(self.font()?.0, 0).ok()?;
        let names = [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME].map(|id| font.localized_strings(id).english_or_first());
        names.into_iter().flatten().next().map(|name| name.to_string())
    }

    fn font(&self) -> Option<&(&'static [u8], Charmap<'static>)> {
        let open = || {
            let bytes = map(&self.path, self.face).ok()?;
            Some((bytes, FontRef::from_index(bytes, 0).ok()?.charmap()))
        };
        self.font.get_or_init(open).as_ref()
    }

    fn has(&self, grapheme: &str) -> bool {
        let Some((_, letters)) = self.font() else { return false };
        let mut drawn = grapheme.chars().filter(|&character| !is_invisible(character)).peekable();
        drawn.peek().is_some() && drawn.all(|character| !is_private(character) && letters.map(character).is_some())
    }
}

fn is_invisible(character: char) -> bool {
    character.is_control() || matches!(character, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e0fff}')
}

fn is_private(character: char) -> bool {
    matches!(character, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}')
}

fn script(character: char) -> Option<Script> {
    Some(character.script()).filter(|script| !matches!(script, Script::Common | Script::Inherited | Script::Unknown))
}

fn file_part(script: Script) -> String {
    let name = match script {
        Script::Bopomofo | Script::Han | Script::Hangul | Script::Hiragana | Script::Katakana => "cjk",
        script => script.full_name(),
    };
    name.replace('_', "").to_lowercase()
}

fn script_of(locale: &str) -> Option<Script> {
    let mut config = LocaleFallbackConfig::default();
    config.priority = LocaleFallbackPriority::Script;
    let mut steps = LocaleFallbacker::new().for_config(config).fallback_for(Locale::try_from_str(locale).ok()?.into());
    while steps.get().script.is_none() && !steps.get().is_unknown() {
        steps.step();
    }
    match steps.get().script?.as_str() {
        "Hans" | "Hant" | "Jpan" | "Kore" => Some(Script::Han),
        name => Script::from_short_name(name),
    }
}

fn face_ending(locale: &str) -> &'static str {
    let has = |parts: &[&str]| locale.split(['-', '_']).any(|part| parts.contains(&part));
    match locale.split(['-', '_']).next() {
        Some("ja") => " JP",
        Some("ko") => " KR",
        Some("zh") if has(&["Hans", "CN"]) => " SC",
        Some("zh") if has(&["HK", "MO"]) => " HK",
        Some("zh") if has(&["TW", "Hant"]) => " TC",
        Some("zh") => " SC",
        _ => "",
    }
}

fn is_fallback(name: &str) -> bool {
    name.starts_with("NotoSans") || name.starts_with("NotoNaskhArabicUI") || name.starts_with("NotoNaskhArabic-")
}

fn map(path: &Path, face: &str) -> std::io::Result<&'static [u8]> {
    let file = File::open(path)?;
    let bytes = Box::leak(Box::new(unsafe { MmapOptions::new().map_copy(&file)? }));
    keep_one_face(bytes, face);
    Ok(bytes)
}

fn keep_one_face(bytes: &mut [u8], ending: &str) {
    let Ok(FileRef::Collection(faces)) = FileRef::new(bytes) else { return };
    let is_wanted = |face: FontRef| face.localized_strings(StringId::FAMILY_NAME).any(|name| name.to_string().ends_with(ending));
    if faces.is_empty() {
        return;
    }
    let index = faces.iter().position(|face| face.is_ok_and(is_wanted)).unwrap_or(0);
    bytes.copy_within(12 + index * 4..16 + index * 4, 12);
    bytes[4..12].copy_from_slice(&[0, 1, 0, 0, 0, 0, 0, 1]);
}

fn add<'a>(system: &CosmicTextSystem, files: impl IntoIterator<Item = &'a FontFile>) {
    let files: Vec<_> = files.into_iter().collect();
    let fonts: Vec<_> = files.iter().filter_map(|file| file.font()).map(|(bytes, _)| Cow::Borrowed(*bytes)).collect();
    log::info!("{} fonts", fonts.len());
    if let Err(error) = system.add_fonts(fonts) {
        log::error!("fonts: {error:#}");
    }
    for file in files {
        file.is_added.store(true, Ordering::Release);
    }
}

fn read_ahead<'a>(files: impl IntoIterator<Item = &'a FontFile>, text: &str) {
    let system = CosmicTextSystem::new_without_system_fonts(FAMILY);
    add(&system, files);
    for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
        let Ok(font_id) = system.font_id(&Font { weight, ..font(FAMILY) }) else { return };
        let layout = system.layout_line(text, px(16.), &[FontRun { len: text.len(), font_id }]);
        for (run, glyph) in layout.runs.iter().flat_map(|run| run.glyphs.iter().map(move |glyph| (run, glyph))) {
            let params = RenderGlyphParams {
                font_id: run.font_id,
                glyph_id: glyph.id,
                font_size: layout.font_size,
                subpixel_variant: Point::default(),
                scale_factor: 1.,
                is_emoji: glyph.is_emoji,
                subpixel_rendering: false,
                dilation: 0,
            };
            let _ = system.glyph_raster_bounds(&params).and_then(|bounds| system.rasterize_glyph(&params, bounds));
        }
    }
}

fn shared() -> &'static Arc<AndroidTextSystem> {
    static SYSTEM: OnceLock<Arc<AndroidTextSystem>> = OnceLock::new();
    SYSTEM.get_or_init(|| Arc::new(AndroidTextSystem::open(Path::new(FOLDER), &sys_locale::get_locale().unwrap_or_default())))
}

pub fn system() -> Arc<dyn PlatformTextSystem> {
    shared().clone()
}

pub fn open_missing_fonts(cx: &App, opened: impl Fn(&[String]) + 'static) {
    follow(cx, shared().clone(), opened);
}

pub fn follow(cx: &App, system: Arc<AndroidTextSystem>, opened: impl Fn(&[String]) + 'static) {
    let (ask, mut asked) = mpsc::unbounded();
    cx.on_missing_glyphs(move |_, _| {
        let _ = ask.unbounded_send(());
    })
    .detach();
    cx.spawn(async move |cx| {
        while asked.next().await.is_some() {
            loop {
                let system = system.clone();
                let found = cx.background_executor().spawn(async move { system.open_missing() }).await;
                if found.is_empty() {
                    break;
                }
                cx.update(|cx| {
                    if let Err(error) = cx.text_system().add_fonts(vec![]) {
                        log::error!("fonts: {error:#}");
                    }
                    opened(&found);
                });
            }
        }
    })
    .detach();
}
