use super::{super::video::to_new_file, LoomMovieFormat};
use loom_win32_shell::hello::ensure_apartment;
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    thread,
};
use windows::{
    Foundation::TimeSpan,
    Media::{
        Editing::{MediaClip, MediaComposition},
        Transcoding::MediaTranscoder,
    },
    Storage::{StorageFile, Streams::IRandomAccessStream},
    Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG},
    core::{HSTRING, Result},
};
use windows_future::IAsyncActionWithProgress;

const SMALLEST_BIT_RATE: u32 = 1_000_000;
const TALLEST_BT601: u32 = 576;

#[derive(Default)]
struct Join {
    is_cancelled: bool,
    running: Option<IAsyncActionWithProgress<f64>>,
}

static JOINS: LazyLock<Mutex<HashMap<u32, Join>>> = LazyLock::new(Mutex::default);

fn joins() -> MutexGuard<'static, HashMap<u32, Join>> {
    JOINS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn clip(path: &str) -> Result<MediaClip> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    MediaClip::CreateFromFileAsync(&file)?.join()
}

fn format(clip: &MediaClip) -> Result<LoomMovieFormat> {
    let video = clip.GetVideoEncodingProperties()?;
    let format = LoomMovieFormat {
        width: video.Width()?,
        height: video.Height()?,
        turn: 0,
        sound_rate: u32::from(clip.EmbeddedAudioTracks()?.Size()? > 0),
        bit_rate: video.Bitrate()?.max(SMALLEST_BIT_RATE),
        bt601: video.Height()? <= TALLEST_BT601,
        full_range: false,
    };
    if format.is_valid() { Ok(format) } else { Err(E_INVALIDARG.into()) }
}

fn compose(paths: &str, start: i64, end: i64) -> Result<(MediaComposition, LoomMovieFormat)> {
    let clips = paths.split('\n').map(clip).collect::<Result<Vec<_>>>()?;
    let format = format(clips.first().ok_or(E_INVALIDARG)?)?;
    let film = MediaComposition::new()?;
    let mut place = 0;
    for clip in clips {
        let length = clip.OriginalDuration()?.Duration;
        let (first, last) = ((start - place).max(0), (end - place).min(length));
        place += length;
        if first < last {
            clip.SetTrimTimeFromStart(TimeSpan { Duration: first })?;
            clip.SetTrimTimeFromEnd(TimeSpan { Duration: length - last })?;
            film.Clips()?.Append(&clip)?;
        }
    }
    if film.Duration()?.Duration > 0 { Ok((film, format)) } else { Err(E_INVALIDARG.into()) }
}

fn write(id: u32, film: &MediaComposition, format: LoomMovieFormat, stream: &IRandomAccessStream, hardware: bool) -> Result<()> {
    let profile = format.profile()?;
    let source = film.GenerateMediaStreamSourceWithProfile(&profile)?;
    let transcoder = MediaTranscoder::new()?;
    transcoder.SetHardwareAccelerationEnabled(hardware)?;
    let prepared = transcoder.PrepareMediaStreamSourceTranscodeAsync(&source, stream, &profile)?.join()?;
    if !prepared.CanTranscode()? {
        return Err(E_FAIL.into());
    }
    let running = prepared.TranscodeAsync()?;
    match joins().get_mut(&id) {
        Some(join) if !join.is_cancelled => join.running = Some(running.clone()),
        _ => return running.Cancel().and(Err(E_ABORT.into())),
    }
    running.join()
}

fn is_cancelled(id: u32) -> bool {
    joins().get(&id).is_none_or(|join| join.is_cancelled)
}

fn join(id: u32, paths: &str, stream: &IRandomAccessStream, start: i64, end: i64) -> Result<(i64, [u32; 4])> {
    let (film, format) = compose(paths, start, end)?;
    if write(id, &film, format, stream, true).is_err() && !is_cancelled(id) {
        stream.SetSize(0)?;
        stream.Seek(0)?;
        write(id, &film, format, stream, false)?;
    }
    if is_cancelled(id) { Err(E_ABORT.into()) } else { Ok((film.Duration()?.Duration, format.colors())) }
}

#[ffi_export]
pub fn loom_movie_join(id: u32, paths: char_p::Ref<'_>, output: char_p::Ref<'_>, start: i64, end: i64, finished: extern "C" fn(u32, i64)) -> bool {
    let (paths, output) = (paths.to_string(), output.to_string());
    joins().insert(id, Join::default());
    let started = thread::Builder::new()
        .name("loom-movie-join".into())
        .spawn(move || {
            ensure_apartment();
            let mut length = 0;
            let result = to_new_file(&output, |stream| {
                let (joined, colors) = join(id, &paths, stream, start, end)?;
                length = joined;
                Ok(colors)
            });
            joins().remove(&id);
            finished(id, if result.is_ok() { length } else { 0 });
        })
        .is_ok();
    if !started {
        joins().remove(&id);
    }
    started
}

#[ffi_export]
pub fn loom_movie_join_stop(id: u32) {
    let running = joins().get_mut(&id).and_then(|join| {
        join.is_cancelled = true;
        join.running.take()
    });
    if let Some(running) = running {
        let _ = running.Cancel();
    }
}
