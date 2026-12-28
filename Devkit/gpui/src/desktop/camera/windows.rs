use super::{ACCESS, Camera, FAILED, LoomCameraFrame, REMOVED, STALL, WAIT};
use ::windows::{
    Foundation::{IPropertyValue, TypedEventHandler},
    Graphics::Imaging::BitmapPixelFormat,
    Media::{
        Capture::{
            Frames::{
                MediaFrameReader, MediaFrameReaderStartStatus, MediaFrameReference, MediaFrameSource,
                MediaFrameSourceKind,
            },
            MediaCapture, MediaCaptureFailedEventHandler, MediaCaptureInitializationSettings,
            MediaCaptureMemoryPreference, MediaCaptureSharingMode, MediaStreamType, StreamingCaptureMode,
        },
        MediaProperties::MediaEncodingSubtypes,
    },
    Storage::Streams::{Buffer, DataReader},
    Win32::{
        Foundation::{E_ACCESSDENIED, E_BOUNDS, E_FAIL},
        Media::MediaFoundation::{
            MF_E_NO_CAPTURE_DEVICES_AVAILABLE, MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED, MF_MT_VIDEO_NOMINAL_RANGE,
            MF_MT_VIDEO_ROTATION, MF_MT_YUV_MATRIX, MFNominalRange_0_255, MFVideoTransferMatrix_BT601,
        },
    },
    core::{Error, GUID, HRESULT, HSTRING, Interface, Result, RuntimeType},
};
use loom_win32_shell::webcam::{Picture, Webcam};
use safer_ffi::prelude::*;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicI32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
use windows_future::{IAsyncAction, IAsyncOperation};

const OPENING: Duration = Duration::from_secs(10);

thread_local! {
    static PIXELS: Cell<Option<Pixels>> = const { Cell::new(None) };
}

pub(super) enum Pixels {
    Buffer(Buffer),
    Bytes(Vec<u8>),
}

#[ffi_export]
pub fn loom_camera_read(mut bytes: c_slice::Mut<'_, u8>) -> bool {
    PIXELS.take().is_some_and(|pixels| match pixels {
        Pixels::Buffer(buffer) => {
            buffer.Length().is_ok_and(|size| size as usize == bytes.len())
                && DataReader::FromBuffer(&buffer)
                    .and_then(|reader| reader.ReadBytes(&mut bytes))
                    .is_ok()
        }
        Pixels::Bytes(pixels) => {
            let fits = pixels.len() == bytes.len();
            if fits {
                bytes.copy_from_slice(&pixels);
            }
            fits
        }
    })
}

#[ffi_export]
pub fn loom_camera_start(
    id: u32,
    link: char_p::Ref<'_>,
    active: extern "C" fn(u32) -> bool,
    frame: extern "C" fn(u32, LoomCameraFrame),
    finish: extern "C" fn(u32, u32),
) {
    let camera = Camera { id, active, frame };
    let link = link.to_str();
    let started = if link.is_empty() || link.starts_with(r"\\?\") {
        camera.start(link.to_owned(), finish)
    } else {
        camera.start_webcam(link.to_owned(), finish)
    };
    if let Err(error) = started {
        finish(id, status(error.code()));
    }
}

fn status(error: HRESULT) -> u32 {
    match error {
        E_ACCESSDENIED => ACCESS,
        MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED | MF_E_NO_CAPTURE_DEVICES_AVAILABLE => REMOVED,
        _ => FAILED,
    }
}

fn byte_count(width: u32, height: u32) -> Option<u32> {
    let edge = |n: u32| (2..=4096).contains(&n) && n.is_multiple_of(2);
    (edge(width) && edge(height)).then(|| width * height / 2 * 3)
}

fn color_source(capture: &MediaCapture) -> Result<MediaFrameSource> {
    let sources = capture.FrameSources()?.First()?;
    let mut record = None;
    while sources.HasCurrent()? {
        let source = sources.Current()?.Value()?;
        let info = source.Info()?;
        if info.SourceKind()? == MediaFrameSourceKind::Color {
            let format = source.CurrentFormat()?.VideoFormat()?;
            if byte_count(format.Width()?, format.Height()?).is_some() {
                match info.MediaStreamType()? {
                    MediaStreamType::VideoPreview => return Ok(source),
                    MediaStreamType::VideoRecord => record = Some(source),
                    _ => {}
                }
            }
        }
        sources.MoveNext()?;
    }
    record.ok_or_else(|| E_FAIL.into())
}

impl Camera {
    fn wait_action(&self, action: &IAsyncAction, timeout: Duration, check_active: bool) -> Result<()> {
        let (sender, done) = mpsc::channel();
        action.when(move |result| {
            let _ = sender.send(result);
        })?;
        let started = Instant::now();
        loop {
            if (check_active && !self.active()) || started.elapsed() >= timeout {
                let _ = action.Cancel();
                return Err(E_FAIL.into());
            }
            match done.recv_timeout(WAIT) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = action.Cancel();
                    return Err(E_FAIL.into());
                }
            }
        }
    }

    fn wait_operation<T: RuntimeType + Send + 'static>(&self, operation: &IAsyncOperation<T>, timeout: Duration) -> Result<T> {
        let (sender, done) = mpsc::channel();
        operation.when(move |result| {
            let _ = sender.send(result);
        })?;
        let started = Instant::now();
        loop {
            if !self.active() || started.elapsed() >= timeout {
                let _ = operation.Cancel();
                return Err(E_FAIL.into());
            }
            match done.recv_timeout(WAIT) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = operation.Cancel();
                    return Err(E_FAIL.into());
                }
            }
        }
    }

    fn start(self, link: String, finish: extern "C" fn(u32, u32)) -> Result<()> {
        if link.is_empty() || !self.active() {
            return Err(E_FAIL.into());
        }
        std::thread::Builder::new()
            .spawn(move || {
                let result = (|| -> Result<()> {
                    let _apartment = winsafe::CoInitializeEx(winsafe::co::COINIT::MULTITHREADED).map_err(|_| E_FAIL)?;
                    if !self.active() {
                        return Ok(());
                    }
                    let settings = MediaCaptureInitializationSettings::new()?;
                    settings.SetVideoDeviceId(&HSTRING::from(link.as_str()))?;
                    settings.SetStreamingCaptureMode(StreamingCaptureMode::Video)?;
                    settings.SetSharingMode(MediaCaptureSharingMode::SharedReadOnly)?;
                    settings.SetMemoryPreference(MediaCaptureMemoryPreference::Cpu)?;
                    let capture = MediaCapture::new()?;
                    let opening = capture.InitializeWithSettingsAsync(&settings)?;
                    let result = self.wait_action(&opening, OPENING, true).and_then(|()| self.stream(&capture));
                    let _ = capture.Close();
                    result
                })();
                finish(self.id, result.map_or_else(|error| status(error.code()), |()| 0));
            })
            .map_err(|_| E_FAIL)?;
        Ok(())
    }

    fn start_webcam(self, link: String, finish: extern "C" fn(u32, u32)) -> Result<()> {
        std::thread::Builder::new()
            .spawn(move || {
                let result = winsafe::CoInitializeEx(winsafe::co::COINIT::MULTITHREADED)
                    .map_err(|_| E_FAIL.into())
                    .and_then(|_apartment| self.watch(&link));
                finish(self.id, result.map_or_else(|error: Error| status(error.code()), |()| 0));
            })
            .map_err(|_| E_FAIL)?;
        Ok(())
    }

    fn watch(&self, link: &str) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        let webcam = Webcam::open(link)?;
        let mut delivered = super::Instant::now();
        while self.active() {
            if let Some(picture) = webcam.next(WAIT)? {
                self.show(picture);
                delivered = super::Instant::now();
            } else if delivered.elapsed() >= STALL {
                return Err(E_FAIL.into());
            }
        }
        Ok(())
    }

    fn show(&self, picture: Picture) {
        if picture.time.checked_mul(100).is_none_or(|time| time < 0) || !self.active() {
            return;
        }
        let look = LoomCameraFrame {
            width: picture.width,
            height: picture.height,
            rotation: 0,
            bt601: picture.bt601,
            full: false,
            time: picture.time,
        };
        self.send(Pixels::Bytes(picture.nv12), look);
    }

    pub(super) fn send(&self, pixels: Pixels, frame: LoomCameraFrame) {
        PIXELS.set(Some(pixels));
        (self.frame)(self.id, frame);
        PIXELS.set(None);
    }

    fn stream(&self, capture: &MediaCapture) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        let source = color_source(capture)?;
        let creating = capture.CreateFrameReaderWithSubtypeAsync(&source, &MediaEncodingSubtypes::Nv12()?)?;
        let reader = self.wait_operation(&creating, STALL)?;
        let result = self.read(capture, &reader);
        let _ = reader.Close();
        result
    }

    fn read(&self, capture: &MediaCapture, reader: &MediaFrameReader) -> Result<()> {
        let (wake, events) = mpsc::sync_channel(1);
        let failure = Arc::new(AtomicI32::new(0));
        let status = failure.clone();
        let notify = wake.clone();
        capture.Failed(&MediaCaptureFailedEventHandler::new(move |_, args| {
            let code = args
                .as_ref()
                .and_then(|event| event.Code().ok())
                .map_or(E_FAIL.0, u32::cast_signed);
            status.store(code, Ordering::Release);
            let _ = notify.try_send(());
            Ok(())
        }))?;
        reader.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = wake.try_send(());
            Ok(())
        }))?;
        if !self.active() {
            return Ok(());
        }
        let starting = reader.StartAsync()?;
        match self.wait_operation(&starting, STALL)? {
            MediaFrameReaderStartStatus::Success => {}
            MediaFrameReaderStartStatus::DeviceNotAvailable => {
                return Err(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED.into());
            }
            _ => return Err(E_FAIL.into()),
        }
        let mut delivered = super::Instant::now();
        while self.active() {
            if delivered.elapsed() >= STALL {
                return Err(E_FAIL.into());
            }
            match events.recv_timeout(WAIT) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(E_FAIL.into()),
            }
            let code = failure.load(Ordering::Acquire);
            if code != 0 {
                return Err(HRESULT(code).into());
            }
            let frame = match reader.TryAcquireLatestFrame() {
                Ok(frame) => frame,
                Err(error) if error.code().is_ok() => continue,
                Err(error) => return Err(error),
            };
            let result = self.deliver(&frame);
            let _ = frame.Close();
            result?;
            delivered = super::Instant::now();
        }
        let stopping = reader.StopAsync()?;
        self.wait_action(&stopping, STALL, false)
    }

    fn deliver(&self, frame: &MediaFrameReference) -> Result<()> {
        let time = frame.SystemRelativeTime()?.Value()?.Duration;
        if time < 0 || time.checked_mul(100).is_none() || !self.active() {
            return Ok(());
        }
        let pixels = frame.VideoMediaFrame()?.SoftwareBitmap()?;
        let width = pixels.PixelWidth()?.cast_unsigned();
        let height = pixels.PixelHeight()?.cast_unsigned();
        let count = byte_count(width, height).ok_or(E_BOUNDS)?;
        if pixels.BitmapPixelFormat()? != BitmapPixelFormat::Nv12 {
            return Err(E_FAIL.into());
        }
        let properties = frame.Format()?.Properties()?;
        let attribute = |key: GUID| {
            properties
                .Lookup(key)
                .and_then(|v| v.cast::<IPropertyValue>())
                .and_then(|value| value.GetUInt32())
                .ok()
        };
        let rotation = attribute(MF_MT_VIDEO_ROTATION).unwrap_or(0);
        if !matches!(rotation, 0 | 90 | 180 | 270) {
            return Err(E_FAIL.into());
        }
        let bt601 = attribute(MF_MT_YUV_MATRIX).map_or(height <= 576, |matrix| {
            matrix == MFVideoTransferMatrix_BT601.0.cast_unsigned()
        });
        let full = attribute(MF_MT_VIDEO_NOMINAL_RANGE) == Some(MFNominalRange_0_255.0.cast_unsigned());
        let buffer = Buffer::Create(count)?;
        pixels.CopyToBuffer(&buffer)?;
        if buffer.Length()? != count {
            return Err(E_BOUNDS.into());
        }
        self.send(Pixels::Buffer(buffer), LoomCameraFrame { width, height, rotation, bt601, full, time });
        Ok(())
    }
}
