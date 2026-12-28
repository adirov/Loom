use super::{LoomVideoFormat, profile, tag, to_new_file};
use loom_win32_shell::hello::ensure_apartment;
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    thread,
};
use tiny_skia::{Color, FilterQuality, IntSize, Pixmap, PixmapMut, PixmapPaint, Transform};
use windows::{
    Foundation::{IPropertyValue, PropertyValue, Rect, Size, TimeSpan},
    Media::{
        Editing::MediaClip,
        Effects::VideoTransformEffectDefinition,
        MediaProperties::{
            ContainerEncodingProperties, MediaEncodingProfile, MediaEncodingSubtypes, MediaMirroringOptions,
            MediaPropertySet, MediaRotation, VideoEncodingProperties,
        },
        Transcoding::{MediaTranscoder, PrepareTranscodeResult},
    },
    Storage::{
        FileAccessMode, StorageFile,
        FileProperties::VideoOrientation,
        Streams::{DataReader, FileRandomAccessStream, IRandomAccessStream, InMemoryRandomAccessStream},
    },
    Win32::{
        Foundation::{E_ABORT, E_FAIL, E_INVALIDARG},
        Media::MediaFoundation::{
            MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
            MFNominalRange_0_255, MFNominalRange_16_235, MFVideoPrimaries_BT709, MFVideoPrimaries_SMPTE170M,
            MFVideoTransFunc_709, MFVideoTransferMatrix, MFVideoTransferMatrix_BT601,
            MFVideoTransferMatrix_BT709, MFVideoTransferMatrix_BT2020_10, MFVideoTransferMatrix_BT2020_12,
        },
    },
    core::{GUID, HSTRING, Interface, Ref, Result},
};
use windows_future::{AsyncActionProgressHandler, IAsyncActionWithProgress};

const SECOND: i64 = 10_000_000;
const MAX_RATE: u32 = 30;
const BITS_PER_PIXEL: f64 = 0.12;
const MIN_BIT_RATE: f64 = 64_000.;
const ROOM: f64 = 0.9;
const TRIES: usize = 3;
const SLACK: f32 = 0.01;
const SHOTS: [i64; 4] = [SECOND / 100, SECOND / 10, SECOND / 2, 3 * SECOND];
const TALLEST_BT601: u32 = 576;
const COLORS: [(GUID, i32, i32); 4] = [
    (MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0, MFVideoPrimaries_SMPTE170M.0),
    (MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0, MFVideoTransFunc_709.0),
    (MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0, MFVideoTransferMatrix_BT601.0),
    (MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0, MFNominalRange_16_235.0),
];

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoomVideoInfo {
    width: u32,
    height: u32,
    duration: i64,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct LoomVideoView {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    turns: u32,
    mirrored: bool,
    out_width: u32,
    out_height: u32,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomVideoRange {
    start: i64,
    end: i64,
    max_bytes: i64,
}

#[derive(Default)]
struct Cut {
    cancelled: bool,
    progress: f64,
    running: Option<IAsyncActionWithProgress<f64>>,
}

struct Movie {
    width: f32,
    height: f32,
    rate: [u32; 2],
    duration: i64,
    colors: [u32; 4],
    is_sideways: bool,
    is_vp: bool,
}

static CUTS: LazyLock<Mutex<HashMap<u32, Cut>>> = LazyLock::new(Mutex::default);

fn cuts() -> MutexGuard<'static, HashMap<u32, Cut>> {
    CUTS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Movie {
    fn frame_start(&self, time: i64) -> i64 {
        let [rate, base] = self.rate.map(i64::from);
        if rate <= 0 || base <= 0 {
            return time;
        }
        let index = (time.saturating_mul(rate) + rate - 1) / (SECOND * base);
        (index * SECOND * base + rate - 1) / rate
    }

    fn asked(&self, width: u32, height: u32) -> (u32, u32) {
        if self.is_sideways { (height, width) } else { (width, height) }
    }

    fn color(&self, properties: &MediaPropertySet) -> Result<()> {
        for ((key, ..), value) in COLORS.into_iter().zip(self.colors) {
            properties.Insert(key, &PropertyValue::CreateUInt32(value)?)?;
        }
        Ok(())
    }
}

impl LoomVideoView {
    fn is_valid(&self, movie: &Movie) -> bool {
        self.left >= 0.
            && self.top >= 0.
            && self.width >= 1.
            && self.height >= 1.
            && self.left + self.width <= movie.width + SLACK
            && self.top + self.height <= movie.height + SLACK
            && self.out_width > 0
            && self.out_height > 0
    }

    fn turned(&self, [width, height]: [f32; 2]) -> [f32; 2] {
        if self.turns.is_multiple_of(2) { [width, height] } else { [height, width] }
    }

    fn zoom(&self) -> [f32; 2] {
        let [width, height] = self.turned([self.width, self.height]);
        [self.out_width as f32 / width, self.out_height as f32 / height]
    }

    fn transform(&self) -> Transform {
        let [across, down] = self.zoom();
        Transform::from_translate(-self.left - self.width / 2., -self.top - self.height / 2.)
            .post_scale(if self.mirrored { -1. } else { 1. }, 1.)
            .post_rotate(self.turns as f32 * 90.)
            .post_scale(across, down)
            .post_translate(self.out_width as f32 / 2., self.out_height as f32 / 2.)
    }

    fn effect(&self, movie: &Movie) -> Result<VideoTransformEffectDefinition> {
        let whole = LoomVideoView { left: 0., top: 0., width: movie.width, height: movie.height, ..*self };
        let [width, height] = self.turned([movie.width, movie.height]);
        let placed = LoomVideoView { out_width: width as u32, out_height: height as u32, ..whole };
        let part = tiny_skia::Rect::from_xywh(self.left, self.top, self.width, self.height)
            .and_then(|part| part.transform(placed.transform()))
            .ok_or(E_INVALIDARG)?;
        let effect = VideoTransformEffectDefinition::new()?;
        effect.SetMirror(match (self.mirrored, self.turns.is_multiple_of(2)) {
            (false, _) => MediaMirroringOptions::None,
            (true, true) => MediaMirroringOptions::Horizontal,
            (true, false) => MediaMirroringOptions::Vertical,
        })?;
        effect.SetRotation(MediaRotation((self.turns % 4).cast_signed()))?;
        effect.SetCropRectangle(Rect { X: part.x(), Y: part.y(), Width: part.width(), Height: part.height() })?;
        effect.SetOutputSize(Size { Width: self.out_width as f32, Height: self.out_height as f32 })?;
        Ok(effect)
    }
}

fn movie(path: &str) -> Result<Movie> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let clip = MediaClip::CreateFromFileAsync(&file)?.join()?;
    let video = clip.GetVideoEncodingProperties()?;
    let (rate, tags) = (video.FrameRate()?, video.Properties()?);
    let is_small = video.Height()? <= TALLEST_BT601;
    let mut told = tag::told_colors(path).unwrap_or_default().into_iter();
    let orientation = file.Properties()?.GetVideoPropertiesAsync()?.join()?.Orientation()?;
    let movie = Movie {
        width: video.Width()? as f32,
        height: video.Height()? as f32,
        rate: [rate.Numerator()?, rate.Denominator()?],
        duration: clip.OriginalDuration()?.Duration,
        colors: COLORS.map(|(key, large, small)| {
            let tag = tags.Lookup(key).and_then(|tag| tag.cast::<IPropertyValue>()?.GetUInt32());
            let tags = [tag.unwrap_or_default(), told.next().unwrap_or_default()];
            tags.into_iter().find(|tag| *tag > 0).unwrap_or(if is_small { small } else { large }.cast_unsigned())
        }),
        is_sideways: matches!(orientation, VideoOrientation::Rotate90 | VideoOrientation::Rotate270),
        is_vp: video.Subtype()?.to_string_lossy().starts_with("VP"),
    };
    if movie.width > 0. && movie.height > 0. && movie.duration > 0 { Ok(movie) } else { Err(E_FAIL.into()) }
}

fn pictures(film: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = film.get(12..).unwrap_or_default();
    std::iter::from_fn(move || {
        loop {
            let size = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
            let (name, body) = (&rest[..4], rest.get(8..8 + size)?);
            let is_list = name == b"LIST" && body.starts_with(b"movi");
            rest = if is_list { &body[4..] } else { rest.get(8 + size.next_multiple_of(2)..).unwrap_or_default() };
            if name[2] == b'd' && size > 0 {
                return Some(body);
            }
        }
    })
}

fn rgba(nv12: &[u8], (width, height): (usize, usize), step: usize, colors: [u32; 4]) -> Option<Vec<u8>> {
    let stride = nv12.len() / (height / 2 * 3);
    let matrix = MFVideoTransferMatrix(colors[2].cast_signed());
    let (red, blue) = if matrix == MFVideoTransferMatrix_BT601 {
        (0.299, 0.114)
    } else if matrix == MFVideoTransferMatrix_BT2020_10 || matrix == MFVideoTransferMatrix_BT2020_12 {
        (0.2627, 0.0593)
    } else {
        (0.2126, 0.0722)
    };
    let is_full = colors[3] == MFNominalRange_0_255.0.cast_unsigned();
    let (black, luma, chroma) = if is_full { (0., 1., 1.) } else { (16., 255. / 219., 255. / 224.) };
    let (from_red, from_blue) = ((2. - 2. * red) * chroma, (2. - 2. * blue) * chroma);
    let pairs = nv12.get(stride * height..)?;
    let columns = width.div_ceil(step);
    let mut sums = vec![[0u32; 4]; columns];
    let mut pixels = Vec::with_capacity(columns * height.div_ceil(step) * 4);
    for (row, line) in nv12.chunks_exact(stride).take(height).enumerate() {
        let tones = pairs.get(row / 2 * stride..)?.get(..width)?.as_chunks::<2>().0;
        for (values, tone) in line.get(..width)?.chunks(step).zip(&mut sums) {
            tone[0] += values.iter().copied().map(u32::from).sum::<u32>();
            tone[3] += values.len() as u32;
        }
        for (x, [u, v]) in tones.iter().enumerate() {
            for place in [2 * x, 2 * x + 1] {
                let sum = &mut sums[place / step];
                sum[1] += u32::from(*u);
                sum[2] += u32::from(*v);
            }
        }
        if (row + 1) % step == 0 || row + 1 == height {
            for sum in &mut sums {
                let [y, u, v, count] = std::mem::take(sum).map(|value| value as f32);
                let light = (y / count - black) * luma;
                let (r, b) = (from_red * (v / count - 128.), from_blue * (u / count - 128.));
                let g = -(red * r + blue * b) / (1. - red - blue);
                pixels.extend([r, g, b].map(|tint| (light + tint).round() as u8));
                pixels.push(255);
            }
        }
    }
    Some(pixels)
}

fn film(movie: &Movie, source: &str, (start, end): (i64, i64), profile: &MediaEncodingProfile) -> Result<Vec<u8>> {
    let film: IRandomAccessStream = InMemoryRandomAccessStream::new()?.cast()?;
    let transcoder = transcoder(start, end.min(movie.duration))?;
    if movie.is_vp {
        let [out_width, out_height] = [movie.width, movie.height].map(|side| (side as u32).next_multiple_of(2));
        let whole = LoomVideoView { left: 0., top: 0., width: movie.width, height: movie.height, turns: 0, mirrored: false, out_width, out_height };
        show(&transcoder, movie, whole)?;
    }
    ready(&transcoder, source, &film, profile)?.TranscodeAsync()?.join()?;
    let size = u32::try_from(film.Size()?).map_err(|_| E_FAIL)?;
    let reader = DataReader::CreateDataReader(&film.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut data = vec![0; size as usize];
    reader.ReadBytes(&mut data)?;
    Ok(data)
}

fn shot(movie: &Movie, source: &str, time: i64, step: usize) -> Result<Pixmap> {
    let (width, height) = ((movie.width as u32).next_multiple_of(2), (movie.height as u32).next_multiple_of(2));
    let asked = movie.asked(width, height);
    let container = ContainerEncodingProperties::new()?;
    container.SetSubtype(&HSTRING::from("AVI"))?;
    let video = VideoEncodingProperties::CreateUncompressed(&MediaEncodingSubtypes::Nv12()?, asked.0, asked.1)?;
    video.FrameRate()?.SetNumerator(movie.rate[0])?;
    video.FrameRate()?.SetDenominator(movie.rate[1])?;
    movie.color(&video.Properties()?)?;
    let profile = MediaEncodingProfile::new()?;
    profile.SetContainer(&container)?;
    profile.SetAudio(None)?;
    profile.SetVideo(&video)?;
    let start = movie.frame_start(time.min(movie.duration - SHOTS[0]).max(0));
    for length in SHOTS {
        let data = film(movie, source, (start, start + length), &profile)?;
        let (width, height) = (width as usize, height as usize);
        let mut pictures = pictures(&data);
        let asked = if movie.is_vp && length == SHOTS[0] { pictures.last() } else { pictures.next() };
        let Some(pixels) = asked.and_then(|nv12| rgba(nv12, (width, height), step, movie.colors)) else { continue };
        let size = IntSize::from_wh(width.div_ceil(step) as u32, height.div_ceil(step) as u32);
        return size.and_then(|size| Pixmap::from_vec(pixels, size)).ok_or_else(|| E_FAIL.into());
    }
    Err(E_FAIL.into())
}

fn still(path: &str, time: i64, view: LoomVideoView, rgba: &mut [u8]) -> Result<()> {
    let movie = movie(path)?;
    let mut target = PixmapMut::from_bytes(rgba, view.out_width, view.out_height).ok_or(E_INVALIDARG)?;
    if !view.is_valid(&movie) {
        return Err(E_INVALIDARG.into());
    }
    let step = (1. / view.zoom().into_iter().fold(0f32, f32::max)).max(1.) as usize;
    let source = shot(&movie, path, time, step)?;
    let placed = view.transform().pre_scale(step as f32, step as f32);
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    target.fill(Color::BLACK);
    target.draw_pixmap(0, 0, source.as_ref(), &paint, placed, None);
    Ok(())
}

fn transcoder(start: i64, end: i64) -> Result<MediaTranscoder> {
    let transcoder = MediaTranscoder::new()?;
    transcoder.SetHardwareAccelerationEnabled(false)?;
    transcoder.SetAlwaysReencode(true)?;
    transcoder.SetTrimStartTime(TimeSpan { Duration: start })?;
    transcoder.SetTrimStopTime(TimeSpan { Duration: end })?;
    Ok(transcoder)
}

fn show(transcoder: &MediaTranscoder, movie: &Movie, view: LoomVideoView) -> Result<()> {
    let effect = view.effect(movie)?;
    transcoder.AddVideoEffectWithSettings(&effect.ActivatableClassId()?, true, &effect.Properties()?)
}

fn ready(transcoder: &MediaTranscoder, source: &str, output: &IRandomAccessStream, profile: &MediaEncodingProfile) -> Result<PrepareTranscodeResult> {
    let source = FileRandomAccessStream::OpenAsync(&HSTRING::from(source), FileAccessMode::Read)?.join()?;
    let prepared = transcoder.PrepareStreamTranscodeAsync(&source, output, profile)?.join()?;
    if prepared.CanTranscode()? { Ok(prepared) } else { Err(E_FAIL.into()) }
}

fn prepare(movie: &Movie, source: &str, output: &IRandomAccessStream, format: LoomVideoFormat, view: LoomVideoView, range: LoomVideoRange) -> Result<PrepareTranscodeResult> {
    let transcoder = transcoder(range.start, range.end)?;
    show(&transcoder, movie, view)?;
    let (width, height) = movie.asked(format.width, format.height);
    let profile = profile(LoomVideoFormat { width, height, ..format })?;
    movie.color(&profile.Video()?.Properties()?)?;
    ready(&transcoder, source, output, &profile)
}

fn is_stopped(id: u32) -> bool {
    cuts().get(&id).is_none_or(|cut| cut.cancelled)
}

fn rewind(output: &IRandomAccessStream) -> Result<()> {
    output.SetSize(0)?;
    output.Seek(0)
}

fn run(id: u32, prepared: &PrepareTranscodeResult) -> Result<()> {
    let running = prepared.TranscodeAsync()?;
    running.SetProgress(&AsyncActionProgressHandler::new(move |_, percent: Ref<'_, f64>| {
        if let Some(cut) = cuts().get_mut(&id) {
            cut.progress = (*percent / 100.).clamp(0., 1.);
        }
        Ok(())
    }))?;
    match cuts().get_mut(&id) {
        Some(cut) if !cut.cancelled => cut.running = Some(running.clone()),
        _ => running.Cancel()?,
    }
    running.join()?;
    if is_stopped(id) { Err(E_ABORT.into()) } else { Ok(()) }
}

fn cut(id: u32, source: &str, output: &IRandomAccessStream, view: LoomVideoView, range: LoomVideoRange) -> Result<[u32; 4]> {
    let movie = movie(source)?;
    let length = range.end - range.start;
    if !view.is_valid(&movie) || range.start < 0 || length <= 0 || range.end > movie.duration || range.max_bytes <= 0 {
        return Err(E_INVALIDARG.into());
    }
    let [rate, rate_base] = if movie.rate[1] > 0 && (1..=MAX_RATE * movie.rate[1]).contains(&movie.rate[0]) { movie.rate } else { [MAX_RATE, 1] };
    let wanted = f64::from(view.out_width) * f64::from(view.out_height) * f64::from(rate) / f64::from(rate_base) * BITS_PER_PIXEL;
    let limit = range.max_bytes as f64 * 8. * SECOND as f64 / length as f64;
    let mut bit_rate = wanted.min(limit * ROOM).max(MIN_BIT_RATE);
    for _ in 0..TRIES {
        let format = LoomVideoFormat { width: view.out_width, height: view.out_height, rate, rate_base, bit_rate: bit_rate as u32, key_interval: (rate / rate_base).max(1), hevc: false };
        run(id, &prepare(&movie, source, output, format, view, range)?)?;
        let size = output.Size()?;
        if size + tag::SIZE <= range.max_bytes.cast_unsigned() {
            return Ok(movie.colors);
        }
        bit_rate *= range.max_bytes as f64 / size as f64 * ROOM;
        rewind(output)?;
    }
    Err(E_FAIL.into())
}

fn apart<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Option<T> {
    thread::scope(|scope| {
        let worker = thread::Builder::new().name("loom-video".into()).spawn_scoped(scope, || {
            ensure_apartment();
            work()
        });
        worker.ok()?.join().ok()?.ok()
    })
}

#[ffi_export]
pub fn loom_video_info(path: char_p::Ref<'_>) -> LoomVideoInfo {
    let path = path.to_str();
    apart(|| {
        let movie = movie(path)?;
        Ok(LoomVideoInfo { width: movie.width as u32, height: movie.height as u32, duration: movie.duration })
    })
    .unwrap_or_default()
}

#[ffi_export]
pub fn loom_video_still(path: char_p::Ref<'_>, time: i64, view: LoomVideoView, mut rgba: c_slice::Mut<'_, u8>) -> bool {
    let (path, rgba) = (path.to_str(), &mut rgba[..]);
    apart(|| still(path, time, view, rgba)).is_some()
}

#[ffi_export]
pub fn loom_video_cut(id: u32, source: char_p::Ref<'_>, output: char_p::Ref<'_>, view: LoomVideoView, range: LoomVideoRange, finished: extern "C" fn(u32, bool)) -> bool {
    let (source, output) = (source.to_string(), output.to_string());
    cuts().insert(id, Cut::default());
    let started = thread::Builder::new()
        .name("loom-video".into())
        .spawn(move || {
            let result = to_new_file(&output, |stream| cut(id, &source, stream, view, range));
            cuts().remove(&id);
            finished(id, result.is_ok());
        })
        .is_ok();
    if !started {
        cuts().remove(&id);
    }
    started
}

#[ffi_export]
pub fn loom_video_cut_progress(id: u32) -> f64 {
    cuts().get(&id).map_or(0., |cut| cut.progress)
}

#[ffi_export]
pub fn loom_video_cut_stop(id: u32) {
    let running = cuts().get_mut(&id).and_then(|cut| {
        cut.cancelled = true;
        cut.running.take()
    });
    if let Some(running) = running {
        let _ = running.Cancel();
    }
}

#[cfg(test)]
mod tests;
