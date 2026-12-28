use super::sounds::stream;
use safer_ffi::prelude::*;
use std::{
    sync::{Mutex, Once, OnceLock, PoisonError},
    thread,
};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, Playback::MediaPlayer, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls,
        SystemMediaTransportControlsButtonPressedEventArgs, SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::RandomAccessStreamReference,
    core::{HSTRING, Result},
};
use winsafe::{GetMessage, MSG};

const PLAYBACK: u32 = 1;
const DISPLAY: u32 = 1 << 1;
const BUTTONS: u32 = 1 << 2;
const TIMELINE: u32 = 1 << 3;

type Event = extern "C" fn(u32, i64);

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LoomTransport {
    status: i32,
    kind: i32,
    rate: f64,
    position: i64,
    end: i64,
    minimum_seek: i64,
    maximum_seek: i64,
    next: bool,
    previous: bool,
}

static START: Once = Once::new();
static CONTROLS: OnceLock<SystemMediaTransportControls> = OnceLock::new();
static EVENT: Mutex<Option<Event>> = Mutex::new(None);

fn emit(kind: u32, value: i64) {
    let event = *EVENT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(event) = event {
        event(kind, value);
    }
}

fn open() -> Result<(MediaPlayer, SystemMediaTransportControls)> {
    let player = MediaPlayer::new()?;
    player.CommandManager()?.SetIsEnabled(false)?;
    let controls = player.SystemMediaTransportControls()?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsStopEnabled(true)?;
    controls.ButtonPressed(&TypedEventHandler::new(|_, pressed: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
        emit(0, pressed.ok()?.Button()?.0.into());
        Ok(())
    }))?;
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(|_, requested: windows::core::Ref<PlaybackPositionChangeRequestedEventArgs>| {
        emit(1, requested.ok()?.RequestedPlaybackPosition()?.Duration);
        Ok(())
    }))?;
    Ok((player, controls))
}

fn start() {
    START.call_once(|| {
        let _ = thread::Builder::new().name("loom-transport".into()).spawn(|| {
            if let Ok((_player, controls)) = open()
                && CONTROLS.set(controls).is_ok()
            {
                emit(2, 0);
                while GetMessage(&mut MSG::default(), None, 0, 0) == Ok(true) {}
            }
        });
    });
}

fn time(ticks: i64) -> TimeSpan {
    TimeSpan { Duration: ticks }
}

fn show(controls: &SystemMediaTransportControls, state: LoomTransport, changes: u32, title: &str, artist: &str, artwork: &[u8]) -> Result<()> {
    controls.SetIsEnabled(true)?;
    if changes & PLAYBACK != 0 {
        controls.SetPlaybackStatus(MediaPlaybackStatus(state.status))?;
        controls.SetPlaybackRate(state.rate)?;
    }
    if changes & DISPLAY != 0 {
        let display = controls.DisplayUpdater()?;
        let (title, artist) = (HSTRING::from(title), HSTRING::from(artist));
        display.ClearAll()?;
        display.SetType(MediaPlaybackType(state.kind))?;
        if state.kind == MediaPlaybackType::Video.0 {
            display.VideoProperties()?.SetTitle(&title)?;
            display.VideoProperties()?.SetSubtitle(&artist)?;
        } else {
            display.MusicProperties()?.SetTitle(&title)?;
            display.MusicProperties()?.SetArtist(&artist)?;
        }
        if !artwork.is_empty()
            && let Ok(artwork) = stream(artwork).and_then(|stream| RandomAccessStreamReference::CreateFromStream(&stream))
        {
            display.SetThumbnail(&artwork)?;
        }
        display.Update()?;
    }
    if changes & BUTTONS != 0 {
        controls.SetIsNextEnabled(state.next)?;
        controls.SetIsPreviousEnabled(state.previous)?;
    }
    if changes & TIMELINE != 0 {
        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        timeline.SetEndTime(time(state.end))?;
        timeline.SetMinSeekTime(time(state.minimum_seek))?;
        timeline.SetMaxSeekTime(time(state.maximum_seek))?;
        timeline.SetPosition(time(state.position))?;
        controls.UpdateTimelineProperties(&timeline)?;
    }
    Ok(())
}

fn clear(controls: &SystemMediaTransportControls) -> Result<()> {
    controls.SetIsEnabled(false)?;
    controls.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
    let display = controls.DisplayUpdater()?;
    display.ClearAll()?;
    display.Update()
}

#[ffi_export]
pub fn loom_transport_observe(event: extern "C" fn(u32, i64)) {
    *EVENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(event);
}

#[ffi_export]
pub fn loom_transport_show(
    state: LoomTransport,
    changes: u32,
    title: char_p::Ref<'_>,
    artist: char_p::Ref<'_>,
    artwork: c_slice::Ref<'_, u8>,
) -> bool {
    let Some(controls) = CONTROLS.get() else {
        start();
        return false;
    };
    let shown = show(controls, state, changes, title.to_str(), artist.to_str(), &artwork).is_ok();
    if !shown {
        let _ = clear(controls);
    }
    shown
}

#[ffi_export]
pub fn loom_transport_clear() {
    if let Some(controls) = CONTROLS.get() {
        let _ = clear(controls);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Command, sync::mpsc, time::Duration};
    use windows::{
        Graphics::Imaging::BitmapDecoder,
        Media::Control::{
            GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
        },
    };
    use winsafe::{EnumWindows, GetCurrentProcessId};

    const WAIT: Duration = Duration::from_secs(5);
    static EVENTS: Mutex<Option<mpsc::Sender<(u32, i64)>>> = Mutex::new(None);

    extern "C" fn receive(kind: u32, value: i64) {
        if let Some(events) = EVENTS.lock().unwrap().as_ref() {
            events.send((kind, value)).unwrap();
        }
    }

    fn session(manager: &Manager, title: &str) -> Option<Session> {
        let shown = |session: &Session| session.TryGetMediaPropertiesAsync()?.join()?.Title();
        manager.GetSessions().unwrap().into_iter().find(|session| shown(session).is_ok_and(|shown| shown == title))
    }

    fn png(color: [u8; 3]) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb(color)).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn cover(session: &Session) -> Result<[u8; 3]> {
        let stream = session.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
        let pixels = BitmapDecoder::CreateAsync(&stream)?.join()?.GetPixelDataAsync()?.join()?.DetachPixelData()?;
        Ok([pixels[2], pixels[1], pixels[0]])
    }

    #[track_caller]
    fn wait<T>(mut found: impl FnMut() -> Option<T>) -> T {
        for _ in 0..100 {
            if let Some(found) = found() {
                return found;
            }
            thread::sleep(WAIT / 100);
        }
        panic!("nothing changed")
    }

    #[test]
    fn the_windows_of_the_controls_answer() {
        const ALONE: &str = "LOOM_OPENS_CONTROLS";
        if env::var_os(ALONE).is_none() {
            let (_, test) = concat!(module_path!(), "::the_windows_of_the_controls_answer").split_once("::").unwrap();
            let status = Command::new(env::current_exe().unwrap()).args(["--exact", test]).env(ALONE, "1").status().unwrap();
            return assert!(status.success());
        }
        let (send, events) = mpsc::channel();
        *EVENTS.lock().unwrap() = Some(send);
        loom_transport_observe(receive);
        start();
        if events.recv_timeout(WAIT).is_err() {
            return;
        }
        let (send, answers) = mpsc::channel();
        let mut asked = 0;
        let _ = EnumWindows(|window| {
            if window.GetWindowThreadProcessId().1 == GetCurrentProcessId() {
                let send = send.clone();
                thread::spawn(move || send.send(window.GetWindowText().is_ok()));
                asked += 1;
            }
            true
        });
        for _ in 0..asked {
            assert!(answers.recv_timeout(WAIT).is_ok());
        }
    }

    #[test]
    #[ignore = "shows a track in the media panel of the session"]
    fn the_panel_shows_the_track_and_sends_its_buttons() {
        let (send, events) = mpsc::channel();
        *EVENTS.lock().unwrap() = Some(send);
        loom_transport_observe(receive);
        let title = char_p::new("Loom Проверка 🎵");
        let artist = char_p::new("Артист");
        let none = c_slice::Ref::from(&[][..]);
        let state = LoomTransport { status: 3, kind: 1, rate: 1.5, position: 100, end: 9_000, minimum_seek: 50, maximum_seek: 8_000, next: true, previous: false };
        assert!(!loom_transport_show(state, 15, title.as_ref(), artist.as_ref(), none));
        assert_eq!(events.recv_timeout(WAIT), Ok((2, 0)));
        assert!(loom_transport_show(state, 15, title.as_ref(), artist.as_ref(), none));

        let manager = Manager::RequestAsync().unwrap().join().unwrap();
        let shown = wait(|| session(&manager, title.to_str()));
        wait(|| (shown.GetTimelineProperties().unwrap().EndTime().unwrap().Duration == 9_000).then_some(()));
        let (info, timeline) = (shown.GetPlaybackInfo().unwrap(), shown.GetTimelineProperties().unwrap());
        let buttons = info.Controls().unwrap();
        assert_eq!(info.PlaybackType().unwrap().Value().unwrap(), MediaPlaybackType::Music);
        assert_eq!(shown.TryGetMediaPropertiesAsync().unwrap().join().unwrap().Artist().unwrap(), "Артист");
        assert_eq!((info.PlaybackStatus().unwrap(), info.PlaybackRate().unwrap().Value().unwrap()), (Status::Playing, 1.5));
        assert_eq!((buttons.IsNextEnabled().unwrap(), buttons.IsPreviousEnabled().unwrap()), (true, false));
        let times = [timeline.Position(), timeline.MinSeekTime(), timeline.MaxSeekTime()].map(|time| time.unwrap().Duration);
        assert_eq!(times, [100, 50, 8_000]);

        assert!(cover(&shown).is_err());
        for (color, kind) in [([255, 0, 0], 1), ([0, 0, 255], 1), ([0, 255, 0], 2)] {
            let artwork = png(color);
            assert!(loom_transport_show(LoomTransport { kind, ..state }, DISPLAY, title.as_ref(), artist.as_ref(), (&artwork[..]).into()));
            wait(|| (cover(&shown) == Ok(color)).then_some(()));
        }
        assert!(loom_transport_show(state, DISPLAY, title.as_ref(), artist.as_ref(), (&[1, 2, 3][..]).into()));
        wait(|| (shown.GetPlaybackInfo().unwrap().PlaybackType().unwrap().Value().unwrap() == MediaPlaybackType::Music).then_some(()));
        assert!(loom_transport_show(state, DISPLAY, title.as_ref(), artist.as_ref(), none));
        wait(|| shown.TryGetMediaPropertiesAsync().unwrap().join().unwrap().Thumbnail().is_err().then_some(()));

        shown.TryPauseAsync().unwrap().join().unwrap();
        assert_eq!(events.recv_timeout(WAIT), Ok((0, 1)));
        shown.TrySkipNextAsync().unwrap().join().unwrap();
        assert_eq!(events.recv_timeout(WAIT), Ok((0, 6)));
        shown.TryChangePlaybackPositionAsync(5_000).unwrap().join().unwrap();
        assert_eq!(events.recv_timeout(WAIT), Ok((1, 5_000)));

        assert!(loom_transport_show(LoomTransport { status: 4, ..state }, PLAYBACK, title.as_ref(), artist.as_ref(), none));
        wait(|| (shown.GetPlaybackInfo().unwrap().PlaybackStatus().unwrap() == Status::Paused).then_some(()));
        loom_transport_clear();
        wait(|| session(&manager, title.to_str()).is_none().then_some(()));
        assert!(loom_transport_show(LoomTransport { kind: 2, ..state }, 15, title.as_ref(), artist.as_ref(), none));
        let video = wait(|| session(&manager, title.to_str()));
        wait(|| (video.GetPlaybackInfo().unwrap().PlaybackType().unwrap().Value().unwrap() == MediaPlaybackType::Video).then_some(()));
        assert_eq!(video.TryGetMediaPropertiesAsync().unwrap().join().unwrap().Subtitle().unwrap(), "Артист");
        for _ in 0..20 {
            loom_transport_clear();
            assert!(loom_transport_show(state, 15, title.as_ref(), artist.as_ref(), none));
        }
        thread::sleep(WAIT / 10);
        let shown = wait(|| session(&manager, title.to_str()));
        shown.TryPauseAsync().unwrap().join().unwrap();
        assert_eq!(events.recv_timeout(WAIT), Ok((0, 1)));
        loom_transport_clear();
        wait(|| session(&manager, title.to_str()).is_none().then_some(()));
        *EVENTS.lock().unwrap() = None;
    }
}
