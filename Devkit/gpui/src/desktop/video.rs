mod cut;
mod tag;

use loom_win32_shell::{hello::ensure_apartment, nv12};
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    fs,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    thread,
};
use windows::{
    Foundation::{IClosable, PropertyValue, TimeSpan, TypedEventHandler},
    Media::{
        Core::{
            MediaStreamSample, MediaStreamSource, MediaStreamSourceErrorStatus,
            MediaStreamSourceSampleRequest, MediaStreamSourceSampleRequestDeferral,
            MediaStreamSourceSampleRequestedEventArgs, MediaStreamSourceStartingEventArgs,
            VideoStreamDescriptor,
        },
        MediaProperties::{
            MediaEncodingProfile, MediaEncodingSubtypes, MediaRatio, VideoEncodingProperties,
            VideoEncodingQuality,
        },
        Transcoding::{MediaTranscoder, PrepareTranscodeResult},
    },
    Storage::{
        FileAccessMode, StorageOpenOptions,
        Streams::{DataWriter, FileOpenDisposition, FileRandomAccessStream, IRandomAccessStream},
    },
    Win32::{
        Foundation::{E_ABORT, E_FAIL, E_INVALIDARG},
        Media::MediaFoundation::{
            CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
            MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES,
            MF_MT_YUV_MATRIX, MFNominalRange_16_235, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
            MFVideoTransferMatrix_BT709,
        },
    },
    core::{HSTRING, Interface, Ref, Result},
};

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomVideoFormat {
    width: u32,
    height: u32,
    rate: u32,
    rate_base: u32,
    bit_rate: u32,
    key_interval: u32,
    hevc: bool,
}

struct Export {
    width: usize,
    height: usize,
    cancelled: bool,
    source: Option<MediaStreamSource>,
    waiting: Option<Waiting>,
}

struct Waiting {
    request: MediaStreamSourceSampleRequest,
    deferral: MediaStreamSourceSampleRequestDeferral,
}

const COLORS: [u32; 4] = [
    MFVideoPrimaries_BT709.0.cast_unsigned(),
    MFVideoTransFunc_709.0.cast_unsigned(),
    MFVideoTransferMatrix_BT709.0.cast_unsigned(),
    MFNominalRange_16_235.0.cast_unsigned(),
];

static EXPORTS: LazyLock<Mutex<HashMap<u32, Export>>> = LazyLock::new(Mutex::default);

fn exports() -> MutexGuard<'static, HashMap<u32, Export>> {
    EXPORTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_cancelled(id: u32) -> bool {
    exports().get(&id).is_none_or(|export| export.cancelled)
}

fn set_rate(ratio: &MediaRatio, format: LoomVideoFormat) -> Result<()> {
    ratio.SetNumerator(format.rate)?;
    ratio.SetDenominator(format.rate_base)
}

fn stream_source(
    id: u32,
    format: LoomVideoFormat,
    wanted: extern "C" fn(u32),
) -> Result<MediaStreamSource> {
    let pictures = VideoEncodingProperties::CreateUncompressed(
        &MediaEncodingSubtypes::Nv12()?,
        format.width,
        format.height,
    )?;
    set_rate(&pictures.FrameRate()?, format)?;
    let source =
        MediaStreamSource::CreateFromDescriptor(&VideoStreamDescriptor::Create(&pictures)?)?;
    source.SetBufferTime(TimeSpan::default())?;
    source.Starting(&TypedEventHandler::new(
        |_, event: Ref<MediaStreamSourceStartingEventArgs>| {
            event
                .ok()?
                .Request()?
                .SetActualStartPosition(TimeSpan::default())
        },
    ))?;
    source.SampleRequested(&TypedEventHandler::new(
        move |_, event: Ref<MediaStreamSourceSampleRequestedEventArgs>| {
            let request = event.ok()?.Request()?;
            let deferral = request.GetDeferral()?;
            let waiting = Waiting { request, deferral };
            let refused = match exports().get_mut(&id) {
                Some(export) if !export.cancelled => export.waiting.replace(waiting),
                _ => Some(waiting),
            };
            match refused {
                Some(waiting) => waiting.deferral.Complete(),
                None => {
                    wanted(id);
                    Ok(())
                }
            }
        },
    ))?;
    Ok(source)
}

fn profile(format: LoomVideoFormat) -> Result<MediaEncodingProfile> {
    let profile = if format.hevc {
        MediaEncodingProfile::CreateHevc(VideoEncodingQuality::HD720p)?
    } else {
        MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD720p)?
    };
    profile.SetAudio(None)?;
    let video = profile.Video()?;
    video.SetWidth(format.width)?;
    video.SetHeight(format.height)?;
    video.SetBitrate(format.bit_rate)?;
    set_rate(&video.FrameRate()?, format)?;
    let properties = video.Properties()?;
    for (key, value) in [
        (CODECAPI_AVEncMPVGOPSize, format.key_interval),
        (CODECAPI_AVEncMPVDefaultBPictureCount, 0),
        (MF_MT_VIDEO_PRIMARIES, COLORS[0]),
        (MF_MT_TRANSFER_FUNCTION, COLORS[1]),
        (MF_MT_YUV_MATRIX, COLORS[2]),
        (MF_MT_VIDEO_NOMINAL_RANGE, COLORS[3]),
    ] {
        properties.Insert(key, &PropertyValue::CreateUInt32(value)?)?;
    }
    Ok(profile)
}

fn prepare(
    id: u32,
    stream: &IRandomAccessStream,
    format: LoomVideoFormat,
    wanted: extern "C" fn(u32),
    hardware: bool,
) -> Result<PrepareTranscodeResult> {
    let source = stream_source(id, format, wanted)?;
    match exports().get_mut(&id) {
        Some(export) if !export.cancelled => export.source = Some(source.clone()),
        _ => return Err(E_ABORT.into()),
    }
    let transcoder = MediaTranscoder::new()?;
    transcoder.SetHardwareAccelerationEnabled(hardware)?;
    let prepared = transcoder
        .PrepareMediaStreamSourceTranscodeAsync(&source, stream, &profile(format)?)?
        .join()?;
    if prepared.CanTranscode()? {
        Ok(prepared)
    } else {
        Err(E_FAIL.into())
    }
}

fn encode(
    id: u32,
    stream: &IRandomAccessStream,
    format: LoomVideoFormat,
    wanted: extern "C" fn(u32),
) -> Result<()> {
    prepare(id, stream, format, wanted, true)
        .or_else(|_| prepare(id, stream, format, wanted, false))?
        .TranscodeAsync()?
        .join()?;
    if is_cancelled(id) {
        Err(E_ABORT.into())
    } else {
        Ok(())
    }
}

pub(super) fn to_new_file(path: &str, fill: impl FnOnce(&IRandomAccessStream) -> Result<[u32; 4]>) -> Result<()> {
    ensure_apartment();
    let stream = FileRandomAccessStream::OpenWithOptionsAsync(
        &HSTRING::from(path),
        FileAccessMode::ReadWrite,
        StorageOpenOptions::None,
        FileOpenDisposition::CreateNew,
    )?
    .join()?;
    let result = fill(&stream);
    let closed = stream.cast::<IClosable>().and_then(|stream| stream.Close());
    match result.and_then(|colors| closed.map(|()| colors)) {
        Ok(colors) => {
            let _ = tag::tell_colors(path, colors);
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(path);
            Err(error)
        }
    }
}

fn sample(rgba: &[u8], width: usize, time: i64, duration: i64) -> Result<MediaStreamSample> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(&nv12(rgba, width))?;
    let sample =
        MediaStreamSample::CreateFromBuffer(&writer.DetachBuffer()?, TimeSpan { Duration: time })?;
    sample.SetDuration(TimeSpan { Duration: duration })?;
    Ok(sample)
}

#[ffi_export]
pub fn loom_video_start(
    id: u32,
    path: char_p::Ref<'_>,
    format: LoomVideoFormat,
    wanted: extern "C" fn(u32),
    finished: extern "C" fn(u32, bool),
) -> bool {
    let path = path.to_string();
    let export = Export {
        width: format.width as usize,
        height: format.height as usize,
        cancelled: false,
        source: None,
        waiting: None,
    };
    exports().insert(id, export);
    let started = thread::Builder::new()
        .name("loom-video".into())
        .spawn(move || {
            let result = to_new_file(&path, |stream| {
                encode(id, stream, format, wanted).map(|()| COLORS)
            });
            exports().remove(&id);
            finished(id, result.is_ok());
        })
        .is_ok();
    if !started {
        exports().remove(&id);
    }
    started
}

#[ffi_export]
pub fn loom_video_frame(id: u32, rgba: c_slice::Ref<'_, u8>, time: i64, duration: i64) {
    let Some((width, height, Some(waiting))) = exports()
        .get_mut(&id)
        .map(|export| (export.width, export.height, export.waiting.take()))
    else {
        return;
    };
    let sent = if rgba.len() == width * height * 4 {
        sample(&rgba, width, time, duration).and_then(|sample| waiting.request.SetSample(&sample))
    } else {
        Err(E_INVALIDARG.into())
    };
    if sent.is_err() {
        loom_video_cancel(id);
    }
    let _ = waiting.deferral.Complete();
}

#[ffi_export]
pub fn loom_video_end(id: u32) {
    let waiting = exports()
        .get_mut(&id)
        .and_then(|export| export.waiting.take());
    if let Some(waiting) = waiting {
        let _ = waiting.deferral.Complete();
    }
}

#[ffi_export]
pub fn loom_video_cancel(id: u32) {
    let Some((source, waiting)) = exports().get_mut(&id).map(|export| {
        export.cancelled = true;
        (export.source.take(), export.waiting.take())
    }) else {
        return;
    };
    if let Some(source) = source {
        let _ = source.NotifyError(MediaStreamSourceErrorStatus::Other);
    }
    if let Some(waiting) = waiting {
        let _ = waiting.deferral.Complete();
    }
}

#[cfg(test)]
mod tests;
