use super::{Error, TableRange, desktop_highlights::Shape, resources};
use loom_render::{
    Frame,
    list::TextLine,
    page_text::{
        OUTSET, TextBackground, TextOutput, TextPart, TextRequest,
        host_text::{self, HostTextEntry, HostTextLayout, HostTextPiece, HostTextStep},
    },
    runtime::{Align, packed},
    text::{TextStyles, Value, for_each_run},
};
use safer_ffi::prelude::*;

fn place_host_text(layout: &HostTextLayout, request: &TextRequest<'_>, output: &mut TextOutput<'_>) -> [f64; 2] {
    let room = (request.inner.width - layout.size.width).max(0.);
    let lead = match request.alignment {
        Align::Center => room / 2.,
        Align::End => room,
        _ => 0.,
    };
    let origin = [
        request.inner.x + lead.round(),
        request.inner.y + ((request.inner.height - layout.size.height) / 2.).round().max(0.),
    ];
    let view = output.view();
    if view.width <= 0. || view.height <= 0. {
        output.set_clip(Some(Frame::default()));
    } else {
        let bounds = layout.drawn_bounds();
        let (min_x, min_y) = (origin[0] + bounds.x, origin[1] + bounds.y);
        let (max_x, max_y) = (min_x + bounds.width, min_y + bounds.height);
        if min_x < view.x - OUTSET[0]
            || min_y < view.y - OUTSET[1]
            || max_x > view.x + view.width + OUTSET[0]
            || max_y > view.y + view.height + OUTSET[1]
        {
            output.set_clip(Some(Frame {
                x: view.x - OUTSET[0],
                y: view.y - OUTSET[1],
                width: view.width + 2. * OUTSET[0],
                height: view.height + 2. * OUTSET[1],
            }));
        }
    }
    origin
}

fn host_face(piece: &HostTextPiece, default_color: u32) -> resources::Face<'_> {
    let mut flags = piece.flags;
    if !piece.font.features.is_empty() {
        let tags: Vec<&str> = piece
            .font
            .features
            .split(',')
            .map(str::trim)
            .filter(|t| t.len() == 4 && t.bytes().all(|b| b.is_ascii_alphanumeric()))
            .take(64)
            .collect();
        if !tags.is_empty() {
            flags |= crate::desktop::text::batch::feature_set(&tags) << 16;
        }
    }
    resources::Face {
        family: if piece.font.family.is_empty() {
            ".SystemUIFont"
        } else {
            &piece.font.family
        },
        size: piece.font.size as f32,
        weight: piece.font.weight as f32,
        flags,
        color: piece.color.map_or(default_color, |c| packed(c, 1.)),
    }
}

pub(super) struct HostLetters<'a> {
    pub text: String,
    pub block: resources::ShapedText,
    pub spans: Vec<resources::Span<'a>>,
    pub lines: Vec<usize>,
    pub starts: Vec<usize>,
}

pub(super) fn host_letters<'a>(
    layout: &'a HostTextLayout,
    request: &TextRequest<'_>,
    output: &mut TextOutput<'_>,
) -> Result<Option<HostLetters<'a>>, Error> {
    if request.marked.is_some() {
        return Ok(None);
    }
    let mut pieces = Vec::with_capacity(layout.steps.len());
    for step in &layout.steps {
        let HostTextStep::Letters(piece) = step else {
            return Ok(None);
        };
        if piece.text.contains(['\n', '\r', '\0']) {
            return Ok(None);
        }
        if !piece.text.is_empty() {
            pieces.push(piece);
        }
    }
    if pieces.is_empty() || pieces.iter().map(|piece| piece.text.len() + 1).sum::<usize>() > host_text::MAX_TEXT_BYTES {
        return Ok(None);
    }
    let (origin, color) = (place_host_text(layout, request, output), packed(request.color, 1.));
    let is_right_to_left = |piece: &HostTextPiece| loom_render::drawing::contains_right_to_left(&piece.text);
    let (mut text, mut source) = (String::new(), String::new());
    let (mut spans, mut rows, mut lines, mut starts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (index, piece) in pieces.iter().enumerate() {
        let last = index.checked_sub(1).map(|last| pieces[last]);
        if last.is_some_and(|last| is_right_to_left(last) || is_right_to_left(piece)) {
            text.push(' ');
        }
        let is_last = index + 1 == pieces.len();
        let start = u32::try_from(source.len()).map_err(|_| Error::Limit)?;
        let count = u32::try_from(piece.text.len()).map_err(|_| Error::Limit)?;
        starts.push(text.len());
        text.push_str(&piece.text);
        source.push_str(&piece.text);
        if !is_last {
            source.push('\n');
        }
        rows.push(resources::Row { bytes: TableRange { start, count }, cut: None });
        spans.push(resources::Span {
            bytes: TableRange { start, count: count + u32::from(!is_last) },
            face: host_face(piece, color),
            gap: 0.,
            kern: piece.kern as f32,
            attachment: None,
        });
        let line = lines.last().map_or(0, |line| line + usize::from(last.is_some_and(|last| last.baseline != piece.baseline)));
        lines.push(line);
    }
    let block = resources::ShapedText::prepare(&source, spans[0].face, &spans, &rows)?;
    for (line, piece) in (0..).zip(&pieces) {
        output.line(TextLine {
            block: block.handle(),
            line,
            x: (origin[0] + piece.x) as f32,
            baseline: (origin[1] + piece.baseline) as f32,
            scale: 1.,
            opacity: 1.,
            tint: None,
        })?;
    }
    for ((span, row), &start) in spans.iter_mut().zip(&rows).zip(&starts) {
        span.bytes = TableRange { start: start as u32, count: row.bytes.count };
    }
    Ok(Some(HostLetters { text, block, spans, lines, starts }))
}

pub(super) fn shape_host_text(
    layout: &HostTextLayout,
    request: &TextRequest<'_>,
    output: &mut TextOutput<'_>,
    blocks: &mut Vec<resources::ShapedText>,
) -> Result<bool, Error> {
    let origin = place_host_text(layout, request, output);
    let default_color = packed(request.color, 1.);
    let mut seen_letters = false;
    let mut seen_post_fill = false;
    let mut interleaved = false;
    for step in &layout.steps {
        match step {
            HostTextStep::Letters(_) => {
                if seen_post_fill {
                    interleaved = true;
                    break;
                }
                seen_letters = true;
            }
            HostTextStep::Fill { .. } => {
                if seen_letters {
                    seen_post_fill = true;
                }
            }
        }
    }
    let emit_fill = |output: &mut TextOutput<'_>, rect: Frame, color: Option<[f64; 4]>, covers_text: bool| -> Result<(), Error> {
        let color = color.map_or(default_color, |c| packed(c, 1.));
        if rect.width <= 0. || rect.height <= 0. || color & 255 == 0 {
            return Ok(());
        }
        output.background(TextBackground {
            frame: Frame {
                x: origin[0] + rect.x,
                y: origin[1] + rect.y,
                width: rect.width,
                height: rect.height,
            },
            radius: 0.,
            color,
            covers_text,
            block: None,
        })
    };
    let emit_piece = |piece: &HostTextPiece, output: &mut TextOutput<'_>, blocks: &mut Vec<resources::ShapedText>| -> Result<(), Error> {
        let raw = piece.text.split(['\n', '\r']).next().unwrap_or("");
        if raw.is_empty() {
            return Ok(());
        }
        let clean: std::borrow::Cow<'_, str> = if raw.as_bytes().contains(&0) {
            std::borrow::Cow::Owned(raw.replace('\0', " "))
        } else {
            std::borrow::Cow::Borrowed(raw)
        };
        let face = host_face(piece, default_color);
        let bytes = TableRange {
            start: 0,
            count: u32::try_from(clean.len()).map_err(|_| Error::Limit)?,
        };
        let span = resources::Span {
            bytes,
            face,
            gap: 0.,
            kern: piece.kern as f32,
            attachment: None,
        };
        let row = resources::Row { bytes, cut: None };
        let block = resources::ShapedText::prepare(&clean, face, &[span], &[row])?;
        output.line(TextLine {
            block: block.handle(),
            line: 0,
            x: (origin[0] + piece.x) as f32,
            baseline: (origin[1] + piece.baseline) as f32,
            scale: 1.,
            opacity: 1.,
            tint: None,
        })?;
        blocks.push(block);
        Ok(())
    };
    let emit_selection = |output: &mut TextOutput<'_>| -> Result<(), Error> {
        if let Some(marked) = request.marked
            && !request.marked_rects.is_empty()
        {
            let frames: Vec<Frame> = request
                .marked_rects
                .iter()
                .map(|&r| Frame { x: origin[0] + r.x, y: origin[1] + r.y, width: r.width, height: r.height })
                .collect();
            loom_render::selection_shape::corners(&frames, marked.color, |corner| output.background(corner))?;
        }
        Ok(())
    };
    if !interleaved {
        emit_selection(output)?;
        let mut after_letters = false;
        for step in &layout.steps {
            match step {
                HostTextStep::Fill { rect, color } => emit_fill(output, *rect, *color, after_letters)?,
                HostTextStep::Letters(piece) => {
                    after_letters = true;
                    emit_piece(piece, output, blocks)?;
                }
            }
        }
        return Ok(false);
    }
    let mut i = 0;
    while i < layout.steps.len() {
        let start = i;
        while i < layout.steps.len() && matches!(layout.steps[i], HostTextStep::Fill { .. }) {
            i += 1;
        }
        let letters_start = i;
        while i < layout.steps.len() && matches!(layout.steps[i], HostTextStep::Letters(_)) {
            i += 1;
        }
        let letters_end = i;
        let post_end = if i < layout.steps.len() && layout.steps[i..].iter().all(|s| matches!(s, HostTextStep::Fill { .. })) {
            i = layout.steps.len();
            i
        } else {
            letters_end
        };
        output.part(TextPart { opacity: 1., ..Default::default() }, |output| {
            if start == 0 {
                emit_selection(output)?;
            }
            for step in &layout.steps[start..letters_start] {
                if let HostTextStep::Fill { rect, color } = *step {
                    emit_fill(output, rect, color, false)?;
                }
            }
            for step in &layout.steps[letters_start..letters_end] {
                if let HostTextStep::Letters(piece) = step {
                    emit_piece(piece, output, blocks)?;
                }
            }
            for step in &layout.steps[letters_end..post_end] {
                if let HostTextStep::Fill { rect, color } = *step {
                    emit_fill(output, rect, color, true)?;
                }
            }
            Ok(())
        })?;
    }
    Ok(true)
}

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
type FamilySource = extern "C" fn(f64, bool);
thread_local! {
    static FONTS: std::cell::Cell<Option<FontSource>> = const { std::cell::Cell::new(None) };
    static STYLES: std::cell::RefCell<Option<TextStyles>> = const { std::cell::RefCell::new(None) };
    static FAMILIES: std::cell::Cell<Option<FamilySource>> = const { std::cell::Cell::new(None) };
    static TAKEN: std::cell::Cell<&'static str> = const { std::cell::Cell::new(SYSTEM) };
    static NAMES: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

const SYSTEM: &str = ".SystemUIFont";
const MAX_FAMILIES: usize = 64;
const MAX_FAMILY_BYTES: usize = 128;

#[ffi_export]
pub fn loom_host_page_font_source(source: Option<FontSource>) {
    FONTS.set(source);
}

#[ffi_export]
pub fn loom_host_page_family_source(source: Option<FamilySource>) {
    FAMILIES.set(source);
}

#[ffi_export]
pub fn loom_host_page_family(name: char_p::Ref<'_>) {
    let name = name.to_str();
    if name.is_empty() || name.len() > MAX_FAMILY_BYTES {
        return;
    }
    NAMES.with_borrow_mut(|names| {
        if let Some(known) = names.iter().find(|known| **known == name) {
            TAKEN.set(known);
        } else if names.len() < MAX_FAMILIES {
            let kept: &'static str = Box::leak(name.into());
            names.push(kept);
            TAKEN.set(kept);
        }
    });
}

pub(super) fn design<'a>(font: &loom_render::page_font::PageFont<'a>) -> Option<&'a str> {
    match font.design {
        design @ Some("rounded" | "serif") => design,
        _ if font.monospaced == Some(true) => Some("monospaced"),
        design => design,
    }
}

pub(super) fn family(design: Option<&str>, weight: f32) -> &'static str {
    match design {
        Some("rounded") if cfg!(target_os = "macos") => ".AppleSystemUIFontRounded",
        Some("rounded") => SYSTEM,
        Some("serif") if cfg!(target_os = "macos") => ".AppleSystemUIFontSerif",
        Some("serif") if cfg!(target_os = "windows") => "Georgia",
        Some("serif") => "DejaVu Serif",
        Some("monospaced") => monospaced(),
        _ => {
            TAKEN.set(SYSTEM);
            if let Some(source) = FAMILIES.get() {
                source(f64::from(weight), design == Some("app"));
            }
            TAKEN.get()
        }
    }
}

pub(super) fn set_styles(styles: Option<&TextStyles>) {
    STYLES.set(styles.cloned());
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
    let of_theme = |(size, name): &(f64, String)| (*size as f32, weight(name).unwrap_or(400.));
    if let Some(font) = STYLES.with_borrow(|styles| Some(styles.as_ref()?.get(name).map(of_theme))) {
        return font;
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

type MediaSource = extern "C" fn(u64, u32, u32, u32, char_p::Raw, f64, f64, f64, f64, bool);
type MediaFrame = (u32, Frame, u32);

thread_local! {
    static MEDIA: std::cell::Cell<Option<MediaSource>> = const { std::cell::Cell::new(None) };
    static ANSWERS: std::cell::RefCell<Vec<Option<MediaFrame>>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[ffi_export]
pub fn loom_host_page_inline_media(source: Option<MediaSource>) {
    MEDIA.set(source);
}

#[ffi_export]
pub fn loom_host_page_inline_reply(index: u32, handle: u32, x: f64, y: f64, width: f64, height: f64) {
    let frame = Frame { x, y, width, height };
    if ![x, y, width, height].into_iter().all(f64::is_finite) || width < 0. || height < 0. { return; }
    ANSWERS.with_borrow_mut(|frames| {
        if let Some(slot) = frames.get_mut(index as usize) {
            *slot = Some((handle, frame, if handle == 0 { 0 } else { crate::desktop::media::loom_image_stamp(handle) }));
        }
    });
}

pub(super) struct InlineMedia {
    identity: u64,
    tint: u32,
    items: Vec<(char_p::Box, Frame, bool)>,
    frames: Vec<Option<MediaFrame>>,
    reels: Vec<Reel>,
}

pub(super) struct Reel {
    pub at: usize,
    pub name: String,
    pub frame: Frame,
    pub ink: u32,
}

impl InlineMedia {
    pub(super) fn reels(&self) -> (u64, &[Reel]) {
        (self.identity, &self.reels)
    }

    fn ask(&self, source: MediaSource) -> Vec<Option<MediaFrame>> {
        let count = self.items.len();
        let previous = ANSWERS.replace(vec![None; count]);
        for (index, (name, frame, covered)) in self.items.iter().enumerate() {
            source(self.identity, self.tint, index as u32, count as u32, name.as_ref().into(),
                   frame.x, frame.y, frame.width, frame.height, *covered);
        }
        ANSWERS.replace(previous)
    }

    pub(super) fn changed(&self) -> bool {
        !self.items.is_empty() && MEDIA.get().is_none_or(|source| self.ask(source) != self.frames)
    }

    pub(super) fn resolve(
        mounted: &mut Vec<Self>,
        request: &TextRequest<'_>,
        tint: u32,
        pictures: &mut [loom_render::list::Picture],
        requests: Vec<loom_render::page_paint::ImageRequest<'static>>,
        resolve: impl FnOnce(&mut loom_render::page_images::PageImages) -> Result<(), Error>,
        output: &mut TextOutput<'_>,
    ) -> Result<(), Error> {
        if requests.len() != pictures.len() || requests.len() > loom_render::list::MAX_COMMANDS { return Err(Error::Limit); }
        let mut media = Self { identity: request.identity.0, tint, items: Vec::new(), frames: Vec::new(), reels: Vec::new() };
        let (mut others, mut asked) = (Vec::new(), Vec::new());
        for (image, &picture) in requests.into_iter().zip(pictures.iter()) {
            if !image.name.starts_with("frames:") {
                others.push(picture);
                asked.push(image);
            } else if picture.opacity > 0. {
                let frame = picture.shape.frame;
                let at = output.next_attachment();
                output.emoji(picture)?;
                media.reels.push(Reel { at, name: image.name.into_owned(), frame: Frame { x: frame.x, y: frame.y, width: frame.width, height: frame.height }, ink: image.current_rgba });
            }
        }
        let (pictures, requests) = (&mut others, asked);
        let mut frames = vec![None; pictures.len()];
        if let Some(source) = MEDIA.get().filter(|_| !pictures.is_empty()) {
            let items = requests.iter().zip(pictures.iter()).map(|(image, picture)| {
                let name = char_p::Box::try_from(image.name.to_string()).ok()?;
                let frame = picture.shape.frame;
                let item = Frame { x: frame.x - request.inner.x, y: frame.y - request.inner.y, ..frame };
                Some((name, item, picture.opacity <= 0.))
            }).collect::<Option<_>>();
            if let Some(items) = items {
                media.items = items;
                frames = media.ask(source);
                media.frames = frames.clone();
            }
        }
        if !media.items.is_empty() || !media.reels.is_empty() {
            mounted.push(media);
        }
        let missing = requests.into_iter().zip(&frames).filter_map(|(request, frame)| frame.is_none().then_some(request)).collect();
        let mut answers = loom_render::page_images::PageImages::resolve_inline(missing, resolve)?.into_iter();
        for (picture, frame) in pictures.iter_mut().zip(frames) {
            if let Some((handle, frame, _)) = frame {
                if handle == 0 { continue; }
                picture.handle = handle;
                picture.tint = None;
                picture.image = Frame { x: frame.x + request.inner.x, y: frame.y + request.inner.y, ..frame };
                picture.shape.frame = picture.image;
            } else if let Some(Some(asset)) = answers.next() {
                (picture.handle, picture.tint) = (asset.handle, asset.tint);
            } else {
                continue;
            }
            if picture.opacity > 0. { output.emoji(*picture)?; }
        }
        Ok(())
    }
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
                    let generation = match values.lookup(attrs, "gen").map_err(|_| Error::Index)? {
                        Value::Int(n) => n,
                        Value::Double(n) if n.is_finite() => n as i64,
                        _ => 0,
                    };
                    if !matches!(
                        request.host_text_layouts.and_then(|cache| cache.get(host, generation)),
                        Some(HostTextEntry::Plain)
                    ) {
                        missing("span", "host")?;
                        return Err(Error::Effect);
                    }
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
        if face.weight != base.weight {
            face.family = family(design(&request.font), face.weight);
        }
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

#[test]
fn page_styles_follow_the_theme_of_the_project() {
    let theme = [("title", 15., "medium"), ("row", 14., "nosuch")];
    set_styles(Some(&theme.map(|(name, size, weight)| (name.into(), (size, weight.into()))).into()));
    assert_eq!(["title", "row", "headline"].map(style), [Some((15., 500.)), Some((14., 400.)), None]);
    set_styles(None);
    assert_eq!(["title", "row"].map(style), [Some((20., 600.)), None]);
}

#[test]
fn words_take_the_family_that_the_host_names_for_their_weight() {
    use super::{DesktopMeasurer, desktop_rows, resources::Paragraphs};
    use loom_render::{list::Trust, page_text::PageText, runtime::{Page, PageSurface, Size}};
    extern "C" fn resolve(weight: f64, is_host: bool) {
        let name = if is_host { "Host" } else if weight < 500. { "Own-Regular" } else { "Own-SemiBold" };
        loom_host_page_family(char_p::Box::try_from(name.to_owned()).unwrap().as_ref());
    }
    crate::desktop::text::tests::install_bundled();
    let hex = "4c4f4f4d06000e0005706c61696e0873656d69626f6c6403617070057365726966046d6f6e6f0474657874046f6e6520067765696768740474776f20046e616d65034f776e046f776e2004636f6465040106020608030a06080205060000000000070300010000050100030002000005021a0005020003000200000503ac0005030003000200000504ac0005040003000200000505350002000300017d000604080005070801050905020802050b050c0502080302050d0000000006000102030405060000070000";
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let surface = PageSurface { viewport: Size { width: 300., height: 200. }, ..PageSurface::default() };
    let mut page = Page::open_bytes(&bytes, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap();
    let snapshot = page.snapshot().unwrap();
    let mut read = |source| {
        let previous = FAMILIES.replace(source);
        let (mut families, mut widths, mut cache) = (Vec::new(), Vec::new(), Paragraphs::default());
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let (block, spans) = desktop_rows::shape(
                    &mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()),
                )?;
                families.extend(spans.iter().map(|span| span.face.family.to_owned()));
                widths.push(block.measured_line(0, false)?.width);
                Ok(())
            })
            .unwrap();
        FAMILIES.set(previous);
        (families, widths)
    };
    let serif = family(Some("serif"), 400.);
    let (system, plain) = read(None);
    assert_eq!(system, [SYSTEM, SYSTEM, SYSTEM, serif, monospaced(), SYSTEM, SYSTEM, "Own", monospaced()]);
    let (named, missing) = read(Some(resolve as FamilySource));
    assert_eq!(named, ["Own-Regular", "Own-SemiBold", "Host", serif, monospaced(), "Own-Regular", "Own-SemiBold", "Own", monospaced()]);
    assert!(plain.iter().all(|width| *width > 10.));
    assert_eq!(missing, plain);
}
