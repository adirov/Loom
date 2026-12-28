use super::{Error, TableRange, desktop_highlights::Shape, resources};
use loom_render::page_text::TextRequest;
use loom_render::text::{Value, for_each_run};
use safer_ffi::prelude::*;

pub(super) use loom_render::page_font::weight;

pub(super) fn feature_flags(request: &TextRequest<'_>) -> Result<u32, Error> {
    let Some(features) = request.font.features else {
        return Ok(0);
    };
    let mut tags = Vec::new();
    let mut add = |tag| {
        if tags.len() < 64 && !tags.contains(&tag) {
            tags.push(tag);
        }
    };
    let valid = |tag: &&str| tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_alphanumeric());
    let values = request.values;
    match features {
        Value::String(id) => {
            for tag in values
                .string(id)
                .map_err(|_| Error::Index)?
                .split(',')
                .map(str::trim)
                .filter(valid)
            {
                add(tag);
            }
        }
        Value::List(range) => {
            for &value in values.list(range).map_err(|_| Error::Index)? {
                let tag = named(value, values)?;
                if valid(&tag) {
                    add(tag);
                }
            }
        }
        _ => {}
    }
    if tags.is_empty() {
        return Ok(0);
    }
    Ok(crate::desktop::text::batch::feature_set(&tags) << 16)
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PageFont {
    pub size: f64,
    pub weight: f64,
}

type FontSource = extern "C" fn(char_p::Raw) -> PageFont;
thread_local! { static FONTS: std::cell::Cell<Option<FontSource>> = const { std::cell::Cell::new(None) }; }

#[ffi_export]
pub fn loom_host_page_font_source(source: Option<FontSource>) {
    FONTS.set(source);
}

pub(super) fn style(name: &str) -> Option<(f32, f32)> {
    if let Some(source) = FONTS.get()
        && let Ok(key) = char_p::Box::try_from(name.to_owned())
    {
        let font = source(key.as_ref().into());
        if (1.0..=200.0).contains(&font.size) && (1.0..=1000.0).contains(&font.weight) {
            return Some((font.size as f32, font.weight as f32));
        }
    }
    Some(match name {
        "largeTitle" => (26., 700.),
        "title" => (20., 600.),
        "title2" => (17., 600.),
        "headline" => (15., 600.),
        "body" => (13., 400.),
        "callout" | "subheadline" => (12., 400.),
        "caption" => (11., 400.),
        "footnote" => (10., 400.),
        _ => return None,
    })
}

pub(super) fn monospaced() -> &'static str {
    if cfg!(target_os = "windows") {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        ".AppleSystemUIFontMonospaced"
    } else {
        "DejaVu Sans Mono"
    }
}

fn named(value: Value, values: loom_render::text::Values<'_>) -> Result<&str, Error> {
    match value {
        Value::String(id) => values.string(id).map_err(|_| Error::Index),
        _ => Ok(""),
    }
}

pub(super) fn kerning(request: &TextRequest<'_>) -> f32 {
    request
        .values
        .double(super::desktop_counter::property(request, 271))
        .filter(|x| x.is_finite())
        .unwrap_or(0.)
        .clamp(-100., 100.) as f32
}

type EmojiAsk = extern "C" fn(char_p::Raw, u64);
thread_local! {
    static EMOJI: std::cell::Cell<Option<EmojiAsk>> = const { std::cell::Cell::new(None) };
    static HELD: std::cell::RefCell<Option<HostEmoji>> = const { std::cell::RefCell::new(None) };
}

/// The host is asked for the emoji of the registered text `host` of one generation; it
/// answers by calling `loom_host_page_text_emoji` before it returns.
#[ffi_export]
pub fn loom_host_page_text_emoji_source(source: Option<EmojiAsk>) {
    EMOJI.set(source);
}

/// The answer of the host to the question that it is asked now: the size and the tint (0
/// for none) of the text, the names of its emoji joined by newlines, and for each emoji
/// five numbers: its frame in the text and 1 when a spoiler covers it.
#[ffi_export]
pub fn loom_host_page_text_emoji(
    width: f64,
    height: f64,
    tint: u32,
    names: char_p::Ref<'_>,
    places: c_slice::Ref<'_, f64>,
) {
    let items = names
        .to_str()
        .split('\n')
        .zip(places.chunks_exact(5))
        .take(1024)
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, place)| {
            let frame = loom_render::Frame { x: place[0], y: place[1], width: place[2], height: place[3] };
            (name.to_owned(), frame, place[4] != 0.)
        })
        .filter(|(_, frame, _)| {
            [frame.x, frame.y, frame.width, frame.height].iter().all(|n| n.is_finite()) && frame.width >= 0. && frame.height >= 0.
        })
        .collect();
    HELD.with_borrow_mut(|held| {
        *held = Some(HostEmoji { size: [width, height], tint: (tint != 0).then_some(tint), items });
    });
}

pub(super) struct HostEmoji {
    pub size: [f64; 2],
    pub tint: Option<u32>,
    pub items: Vec<(String, loom_render::Frame, bool)>,
}

/// The name and the generation of a registered text of the host that a text shows.
pub(super) fn host_text(request: &TextRequest<'_>) -> Option<(String, u64)> {
    let Value::List(range) = request.spans else {
        return None;
    };
    let values = request.span_values;
    let [Value::Record(id)] = *values.list(range).ok()? else {
        return None;
    };
    let (keys, fields) = values.record(id).ok()?;
    let (mut host, mut generation) = (None, None);
    for (&key, &value) in keys.iter().zip(fields) {
        match (values.string(key).ok()?, value) {
            ("host", Value::String(id)) => host = values.string(id).ok().filter(|s| !s.is_empty()),
            ("gen", Value::Int(n)) => generation = u64::try_from(n).ok(),
            _ => {}
        }
    }
    Some((host?.to_owned(), generation?))
}

pub(super) fn host_emoji(host: &str, generation: u64) -> Option<HostEmoji> {
    let ask = EMOJI.get()?;
    let key = char_p::Box::try_from(host.to_owned()).ok()?;
    HELD.with_borrow_mut(|held| *held = None);
    ask(key.as_ref().into(), generation);
    HELD.with_borrow_mut(Option::take).filter(|held| !held.items.is_empty())
}

/// The request for the picture of an emoji of a registered text of the host.
pub(super) fn host_emoji_request(
    request: &TextRequest<'_>,
    name: &str,
    frame: loom_render::Frame,
    ink: u32,
) -> loom_render::page_paint::ImageRequest<'static> {
    loom_render::page_paint::ImageRequest {
        identity: request.identity,
        name: name.to_owned().into(),
        shape: loom_render::list::BoxShape {
            frame: loom_render::Frame { x: 0., y: 0., ..frame },
            ..Default::default()
        },
        placement: Default::default(),
        sampling: Default::default(),
        mode: "stretch".into(),
        tint_rgba: None,
        accent_rgba: ink,
        current_rgba: ink,
        tint: Value::Null,
        symbol: Value::Null,
        grayscale: false,
        inline_emoji: true,
        original_colors: true,
        asked: None,
        optional: false,
        bitmap: false,
        placeholder_gradient: None,
        first: None,
    }
}

pub(super) struct Inline {
    pub span: usize,
    pub emoji: bool,
    pub request: loom_render::page_paint::ImageRequest<'static>,
}

pub(super) fn spans<'a>(
    request: &TextRequest<'a>,
    base: resources::Face<'a>,
    whole: TableRange,
    theme: &mut loom_render::runtime::Theme,
    inline: &mut Vec<Inline>,
    highlights: &mut Vec<super::desktop_highlights::Highlight>,
    spoilers: &mut Vec<TableRange>,
    links: &mut Vec<super::desktop_highlights::Link<'a>>,
    quotes: &mut Vec<super::desktop_quotes::Quoted<'a>>,
    mut missing: impl FnMut(&str, &str) -> Result<(), Error>,
) -> Result<Vec<resources::Span<'a>>, Error> {
    let values = request.span_values;
    let mut result: Vec<resources::Span> = Vec::with_capacity(match request.spans {
        Value::List(range) => range.count as usize,
        Value::Spans(id) => values.spans(id).map_or(1, |s| s.runs.len().max(1)),
        _ => 1,
    });
    let prop = |key| {
        request
            .properties
            .iter()
            .rev()
            .find(|p| p.key == key && p.action.is_none())
            .map_or(Value::Null, |p| p.value)
    };
    let has_markdown = matches!(request.spans, Value::Spans(_))
        && !matches!(prop(67), Value::Null | Value::Bool(false));
    let base_kern = kerning(request);
    let has_legacy_strike = named(prop(215), request.values)? == "legacy";
    let mut append = |range: TableRange, attrs| {
        let mut face = base;
        let mut kern = base_kern;
        let mut ink = "";
        let mut background = "";
        let mut padding = None;
        let (mut badge, mut pill, mut block) = (false, false, false);
        let mut concealed = false;
        let mut link = None;
        let mut mono = false;
        let mut rounded = false;
        let mut code = false;
        let mut name = "";
        let mut size = None;
        let mut role = None;
        let mut run_weight = None;
        let (mut image, mut emoji) = ("", "");
        match attrs {
            Value::Null | Value::String(_) => {}
            Value::Record(id) => {
                let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
                let host = if matches!(request.spans, Value::List(range) if range.count == 1) {
                    named(values.lookup(attrs, "host").map_err(|_| Error::Index)?, values)?
                } else { "" };
                if !host.is_empty() && request.host_texts.is_some_and(|names| names.contains(host)) {
                    missing("span", "host")?;
                    return Err(Error::Effect);
                }
                for (&key, &value) in keys.iter().zip(fields) {
                    if value == Value::Null {
                        continue;
                    }
                    match values.string(key).map_err(|_| Error::Index)? {
                        "text" => {}
                        "host" | "gen" if !host.is_empty() => {}
                        "image" => image = named(value, values)?,
                        "emoji" => emoji = named(value, values)?,
                        "style" => role = style(named(value, values)?),
                        "name" => name = named(value, values)?,
                        "kern" => {
                            if let Some(n) = values.double(value).filter(|n| n.is_finite()) {
                                kern = n.clamp(-100., 100.) as f32;
                            }
                        }
                        "size" => {
                            size = values
                                .double(value)
                                .filter(|n| n.is_finite())
                                .map(|n| n.clamp(1., 200.) as f32)
                        }
                        "mono" => mono = values.truth(value).map_err(|_| Error::Index)?,
                        "rounded" => rounded = values.truth(value).map_err(|_| Error::Index)?,
                        "code" => code = values.truth(value).map_err(|_| Error::Index)?,
                        "color" => ink = named(value, values)?,
                        "background" => background = named(value, values)?,
                        "backgroundPadding" => {
                            padding = values
                                .double(value)
                                .filter(|x| x.is_finite())
                                .map(|x| x.clamp(0., 16.))
                        }
                        "pill" => pill = values.truth(value).map_err(|_| Error::Index)?,
                        "badge" => badge = values.truth(value).map_err(|_| Error::Index)?,
                        "block" => block = values.truth(value).map_err(|_| Error::Index)?,
                        "link" => {
                            link = Some(named(value, values)?).filter(|target| !target.is_empty() || has_markdown);
                        }
                        "quote" => {
                            if let Some(style) = super::desktop_quotes::Quote::read(
                                values,
                                value,
                                theme,
                                &mut missing,
                            )? {
                                super::desktop_quotes::Quoted::add(quotes, range, style);
                            }
                        }
                        "spoiler" => {
                            concealed = values.truth(value).map_err(|_| Error::Index)?;
                        }
                        "weight" => {
                            let Value::String(id) = value else {
                                return Err(Error::Resource);
                            };
                            run_weight = Some(
                                weight(values.string(id).map_err(|_| Error::Index)?)
                                    .unwrap_or(400.),
                            );
                        }
                        attr @ ("italic" | "strike" | "underline") => {
                            if values.truth(value).map_err(|_| Error::Resource)? {
                                face.flags |= match attr {
                                    "italic" => 1,
                                    "underline" => 2,
                                    _ => 4,
                                };
                            }
                        }
                        attr @ ("host" | "gen") => missing("span", attr)?,
                        _ => {}
                    }
                }
            }
            _ => return Err(Error::Resource),
        }
        if let Some((size, weight)) = role {
            face.size = size;
            face.weight = weight;
        }
        face.weight = run_weight.unwrap_or(face.weight);
        if mono {
            if !matches!(request.font.design, Some("rounded" | "serif")) {
                face.family = monospaced();
            }
            face.flags &= !8;
        }
        if !name.is_empty() && name.len() <= 128 {
            face.family = name;
        }
        if rounded {
            face.family = if cfg!(target_os = "macos") {
                ".AppleSystemUIFontRounded"
            } else {
                ".SystemUIFont"
            };
        }
        face.size = size.unwrap_or_else(|| {
            if code {
                (face.size - 1.).max(1.)
            } else {
                face.size
            }
        });
        let shown = if concealed { request.uncovered } else { 1. };
        if let Some(target) = link.filter(|_| shown > 0.) {
            links.push(super::desktop_highlights::Link { bytes: range, target });
        }
        if shown < 1. {
            spoilers.push(range);
        }
        if !ink.is_empty() || link.is_some() {
            let own = !ink.is_empty();
            if !own {
                if let Value::Record(id) = prop(67) {
                    let values = request.values;
                    let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
                    for (&k, &v) in keys.iter().zip(fields) {
                        if values.string(k).map_err(|_| Error::Index)? == "linkColor" {
                            ink = named(v, values)?;
                        }
                    }
                }
                if ink.is_empty() {
                    ink = "link";
                }
            }
            let color = theme.ink(ink, true);
            face.color = loom_render::runtime::packed(
                theme.color(color, if own { "text" } else { "accent" }),
                1.,
            );
        }
        if shown == 0. {
            face.color &= 0xffffff00;
        }
        if !image.is_empty() || !emoji.is_empty() {
            let is_emoji = image.is_empty();
            let points = f64::from(face.size);
            inline.push(Inline {
                span: result.len(),
                emoji: is_emoji,
                request: loom_render::page_paint::ImageRequest {
                    identity: request.identity,
                    name: (if is_emoji { emoji } else { image }).to_owned().into(),
                    shape: loom_render::list::BoxShape {
                        frame: loom_render::Frame {
                            width: points,
                            height: points,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    placement: Default::default(),
                    sampling: Default::default(),
                    mode: if is_emoji { "stretch" } else { "fit" }.into(),
                    tint_rgba: None,
                    accent_rgba: face.color,
                    current_rgba: face.color,
                    tint: Value::Null,
                    symbol: Value::Null,
                    grayscale: false,
                    inline_emoji: is_emoji,
                    original_colors: is_emoji,
                    asked: None,
                    optional: false,
                    bitmap: false,
                    placeholder_gradient: None,
                    first: None,
                },
            });
        }
        let mut gap = 0.;
        if !background.is_empty() {
            let token = theme.ink(background, false);
            let color = loom_render::runtime::packed(theme.color(token, "surface"), 1.);
            if color & 255 != 0 {
                let shape = if pill {
                    Shape::Pill
                } else if block {
                    Shape::Block
                } else if badge {
                    Shape::Badge
                } else {
                    Shape::Plain
                };
                let padding = padding.unwrap_or(if pill { 10. } else { 4. });
                let metrics = face.metrics()?;
                if shape == Shape::Plain {
                    gap = padding as f32;
                }
                if let Some(previous) = result.last_mut() {
                    previous.gap += gap;
                }
                highlights.push(super::desktop_highlights::Highlight {
                    shape,
                    bytes: range,
                    color: if shown == 0. { 0 } else { super::faded(color, shown) },
                    padding,
                    ascent: metrics.ascent.into(),
                    descent: metrics.descent.into(),
                });
            }
        }
        face.color = super::faded(face.color, shown);
        if has_legacy_strike && face.flags & 4 != 0 {
            face.flags &= !4;
            highlights.push(super::desktop_highlights::Highlight {
                shape: Shape::Strike,
                bytes: range,
                color: face.color,
                padding: 0.,
                ascent: face.metrics()?.cap_height.into(),
                descent: 0.,
            });
        }
        result.push(resources::Span {
            bytes: range,
            face,
            gap,
            kern,
            attachment: None,
        });
        Ok(())
    };
    match request.spans {
        Value::Null => match request.suffix {
            Some((at, color)) if at <= whole.count as usize => {
                let start = at as u32;
                append(TableRange { count: start, ..whole }, Value::Null)?;
                append(TableRange { start, count: whole.count - start }, Value::Null)?;
                if let Some(last) = result.last_mut() {
                    last.face.color = super::packed(color, 1.);
                }
            }
            _ => append(whole, Value::Null)?,
        },
        Value::Spans(id) => {
            let parsed = values.spans(id).map_err(|_| Error::Index)?;
            for_each_run(&request.text, parsed.runs, &mut append)?;
        }
        Value::List(range) => {
            let mut offset = 0usize;
            let items = values.list(range).map_err(|_| Error::Index)?;
            for &part in items.iter().take(512) {
                let (text, attrs) = if let Value::Record(id) = part {
                    let (keys, fields) = values.record(id).map_err(|_| Error::Index)?;
                    let mut text = Value::Null;
                    for (&key, &value) in keys.iter().zip(fields) {
                        if values.string(key).map_err(|_| Error::Index)? == "text" {
                            text = value;
                        }
                    }
                    (text, part)
                } else {
                    (part, Value::Null)
                };
                let formatted;
                let piece = match text {
                    Value::Null => continue,
                    Value::String(id) => values.string(id).map_err(|_| Error::Index)?,
                    _ => {
                        formatted = values.text(text).map_err(|_| Error::Index)?;
                        formatted.as_str()
                    }
                };
                if !request
                    .text
                    .get(offset..)
                    .is_some_and(|tail| tail.starts_with(piece))
                {
                    return Err(Error::Resource);
                }
                append(
                    TableRange {
                        start: offset as u32,
                        count: piece.len() as u32,
                    },
                    attrs,
                )?;
                offset += piece.len();
            }
            if offset != request.text.len() {
                return Err(Error::Resource);
            }
        }
        _ => return Err(Error::Resource),
    }
    Ok(result)
}

#[test]
fn page_styles_follow_host_metrics_when_supplied() {
    extern "C" fn resolve(_: char_p::Raw) -> PageFont {
        PageFont { size: 18., weight: 600. }
    }
    let previous = FONTS.replace(Some(resolve));
    assert_eq!(style("largeTitle"), Some((18., 600.)));
    assert_eq!(style("custom"), Some((18., 600.)));
    loom_host_page_font_source(None);
    assert_eq!(style("largeTitle"), Some((26., 700.)));
    assert_eq!(style("custom"), None);
    FONTS.set(previous);
}
