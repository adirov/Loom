use super::super::sounds::player;
use loom_win32_shell::hello::ensure_apartment;
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::{
        DirectX::{Direct3D11::IDirect3DSurface, DirectXPixelFormat},
        Imaging::SoftwareBitmap,
    },
    Media::{
        Core::MediaSource,
        Playback::{MediaPlaybackSession, MediaPlaybackState, MediaPlayer},
        VideoFrame,
    },
    Storage::{StorageFile, Streams::{Buffer, DataReader}},
    core::{Error, HSTRING, Result},
};

const READY: u32 = 0;
const ENDED: u32 = 1;
const FAILED: u32 = 2;
const SOUGHT: u32 = 3;
const LARGEST_SIDE: f64 = 1280.;
const FRAME_AFTER_SEEK: Duration = Duration::from_millis(100);
const STEPS: u32 = 3;
const TRIES: u32 = 5;
const FIRST_PAUSE: Duration = Duration::from_millis(250);
const CALM: Duration = Duration::from_secs(20);
const OPENING: Duration = Duration::from_secs(10);
const FIRST_FRAME: Duration = Duration::from_secs(1);
const SILENCE: Duration = Duration::from_secs(1);
const COPYING: Duration = Duration::from_secs(2);

enum Step {
    Opened(u32),
    Frame(u32),
    Sought(u32),
    Ended(u32),
    Failed(u32),
    Play,
    Pause,
    Seek(i64),
    Volume(f32),
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Closed,
    Lost,
}

struct Film {
    steps: Sender<Step>,
    session: Option<MediaPlaybackSession>,
    time: i64,
    planes: Vec<u8>,
}

type Picture = extern "C" fn(u32, u32, u32);
type Event = extern "C" fn(u32, u32, i64);

static FILMS: LazyLock<Mutex<HashMap<u32, Film>>> = LazyLock::new(Mutex::default);

fn films() -> MutexGuard<'static, HashMap<u32, Film>> {
    FILMS.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Screen {
    frame: VideoFrame,
    size: [usize; 2],
    bytes: Vec<u8>,
    planes: Vec<u8>,
}

fn fitting(width: u32, height: u32) -> [usize; 2] {
    let scale = (LARGEST_SIDE / f64::from(width.max(height)).max(1.)).min(1.);
    [width, height].map(|side| ((f64::from(side) * scale / 2.).round() as usize * 2).max(2))
}

fn copy(surface: &IDirect3DSurface) -> Result<SoftwareBitmap> {
    let (sender, copied) = channel();
    let copying = SoftwareBitmap::CreateCopyFromSurfaceAsync(surface)?;
    copying.when(move |bitmap| {
        let _ = sender.send(bitmap);
    })?;
    copied.recv_timeout(COPYING).unwrap_or_else(|_| copying.Cancel().and(Err(Error::empty())))
}

impl Screen {
    fn new(session: &MediaPlaybackSession) -> Result<Option<Self>> {
        let (width, height) = (session.NaturalVideoWidth()?, session.NaturalVideoHeight()?);
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let size = fitting(width, height);
        let frame = VideoFrame::CreateAsDirect3D11SurfaceBacked(DirectXPixelFormat::B8G8R8A8UIntNormalized, size[0] as i32, size[1] as i32)?;
        Ok(Some(Self { frame, size, bytes: vec![0; size[0] * size[1] * 4], planes: vec![0; size[0] * size[1] * 3 / 2] }))
    }

    fn read(&mut self, player: &MediaPlayer) -> Result<()> {
        let surface = self.frame.Direct3DSurface()?;
        player.CopyFrameToVideoSurface(&surface)?;
        let bitmap = copy(&surface)?;
        let buffer = Buffer::Create(self.bytes.len() as u32)?;
        bitmap.CopyToBuffer(&buffer)?;
        DataReader::FromBuffer(&buffer)?.ReadBytes(&mut self.bytes)?;
        bitmap.Close()?;
        to_planes(&self.bytes, self.size, &mut self.planes);
        Ok(())
    }

    fn is_lost(&self) -> bool {
        self.frame.Direct3DSurface().and_then(|surface| copy(&surface)).is_err()
    }
}

fn to_planes(bgra: &[u8], [width, height]: [usize; 2], planes: &mut [u8]) {
    let (luma, chroma) = planes.split_at_mut(width * height);
    let (blue, red) = chroma.split_at_mut(width * height / 4);
    let pixels = bgra.as_chunks::<4>().0;
    for (y, &[b, g, r, _]) in luma.iter_mut().zip(pixels) {
        *y = ((11_966 * i32::from(r) + 40_254 * i32::from(g) + 4_064 * i32::from(b) + (16 << 16) + 32_768) >> 16) as u8;
    }
    for row in 0..height / 2 {
        let (above, below) = pixels[2 * row * width..][..2 * width].split_at(width);
        for column in 0..width / 2 {
            let sum = |channel: usize| [above, below].iter().flat_map(|line| &line[2 * column..][..2]).map(|pixel| i32::from(pixel[channel])).sum::<i32>();
            let [b, g, r] = [0, 1, 2].map(sum);
            let at = row * (width / 2) + column;
            blue[at] = ((-6_596 * r - 22_189 * g + 28_784 * b + (128 << 18) + 131_072) >> 18).clamp(0, 255) as u8;
            red[at] = ((28_784 * r - 26_145 * g - 2_639 * b + (128 << 18) + 131_072) >> 18).clamp(0, 255) as u8;
        }
    }
}

fn open(path: &str, number: u32, steps: &Sender<Step>, waits: &Arc<AtomicBool>) -> Result<MediaPlayer> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let player = player()?;
    player.SetAutoPlay(false)?;
    player.SetIsVideoFrameServerEnabled(true)?;
    let tell = |step: fn(u32) -> Step| {
        let steps = steps.clone();
        TypedEventHandler::new(move |_, _| {
            let _ = steps.send(step(number));
            Ok(())
        })
    };
    player.MediaOpened(&tell(Step::Opened))?;
    player.MediaEnded(&tell(Step::Ended))?;
    player.VideoFrameAvailable(&TypedEventHandler::new({
        let (steps, waits) = (steps.clone(), Arc::clone(waits));
        move |_, _| {
            if !waits.swap(true, Ordering::AcqRel) {
                let _ = steps.send(Step::Frame(number));
            }
            Ok(())
        }
    }))?;
    let failed = steps.clone();
    player.MediaFailed(&TypedEventHandler::new(move |_, _| {
        let _ = failed.send(Step::Failed(number));
        Ok(())
    }))?;
    player.PlaybackSession()?.SeekCompleted(&TypedEventHandler::new({
        let steps = steps.clone();
        move |_, _| {
            let _ = steps.send(Step::Sought(number));
            Ok(())
        }
    }))?;
    player.SetSource(&MediaSource::CreateFromStorageFile(&file)?)?;
    Ok(player)
}

struct Show {
    id: u32,
    steps: Receiver<Step>,
    picture: Picture,
    event: Event,
    is_ready: bool,
    returns: bool,
    plays: bool,
    volume: f32,
    time: i64,
    seeks: bool,
    has_picture: bool,
}

impl Show {
    fn note(&mut self, step: &Step) {
        match *step {
            Step::Play => self.plays = true,
            Step::Pause => self.plays = false,
            Step::Seek(time) => (self.time, self.seeks) = (time, true),
            Step::Volume(volume) => self.volume = volume,
            _ => {}
        }
    }

    fn rest(&mut self, pause: Duration) -> End {
        let end = Instant::now() + pause;
        loop {
            match self.steps.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Step::Close) | Err(RecvTimeoutError::Disconnected) => return End::Closed,
                Ok(step) => self.note(&step),
                Err(RecvTimeoutError::Timeout) => return End::Lost,
            }
        }
    }

    fn hold(&mut self) {
        let mut films = films();
        let Some(film) = films.get_mut(&self.id) else { return };
        let time = film.session.take().and_then(|session| session.Position().ok());
        self.time = time.filter(|_| !self.seeks).map_or(self.time, |time| time.Duration);
        film.time = self.time;
    }

    fn hand_over(&self, session: &MediaPlaybackSession) {
        if let Some(film) = films().get_mut(&self.id) {
            film.session = Some(session.clone());
        }
    }

    fn sought(&mut self, session: &MediaPlaybackSession) -> Result<()> {
        self.seeks = false;
        (self.event)(self.id, SOUGHT, session.Position()?.Duration);
        Ok(())
    }

    fn set_volume(&self, player: &MediaPlayer) -> Result<()> {
        player.SetIsMuted(self.volume <= 0.)?;
        player.SetVolume(f64::from(self.volume))
    }

    fn read(&mut self, screen: &mut Option<Screen>, player: &MediaPlayer) -> bool {
        let Some(screen) = screen else { return true };
        self.has_picture = screen.read(player).is_ok();
        self.has_picture || !screen.is_lost()
    }

    fn show(&mut self, screen: &Option<Screen>) {
        let Some(screen) = screen.as_ref().filter(|_| std::mem::take(&mut self.has_picture)) else { return };
        if films().get_mut(&self.id).map(|film| film.planes.clone_from(&screen.planes)).is_some() {
            (self.picture)(self.id, screen.size[0] as u32, screen.size[1] as u32);
        }
    }

    fn wait_for_first_frame(&mut self, number: u32, waits: &AtomicBool) -> Option<End> {
        let (mut is_open, mut has_frame) = (false, false);
        while !is_open || !has_frame {
            match self.steps.recv_timeout(if is_open { FIRST_FRAME } else { OPENING }) {
                Ok(Step::Opened(from)) if from == number => is_open = true,
                Ok(Step::Frame(from)) if from == number => has_frame = true,
                Ok(Step::Failed(from)) if from == number => return Some(End::Lost),
                Ok(Step::Close) | Err(RecvTimeoutError::Disconnected) => return Some(End::Closed),
                Ok(step) => self.note(&step),
                Err(RecvTimeoutError::Timeout) if is_open => break,
                Err(RecvTimeoutError::Timeout) => return Some(End::Lost),
            }
        }
        waits.store(false, Ordering::Release);
        None
    }

    fn start(&self, player: &MediaPlayer, session: &MediaPlaybackSession, moves: bool) -> Result<()> {
        self.set_volume(player)?;
        if moves {
            session.SetPosition(TimeSpan { Duration: self.time })?;
        }
        if self.plays { player.Play() } else { Ok(()) }
    }

    fn follow(&mut self, number: u32, player: &MediaPlayer, waits: &AtomicBool, screen: &mut Option<Screen>) -> Result<End> {
        let session = player.PlaybackSession()?;
        if self.returns {
            if let Some(end) = self.wait_for_first_frame(number, waits) {
                return Ok(end);
            }
            *screen = Screen::new(&session)?;
            self.start(player, &session, true)?;
        }
        let mut is_open = self.returns;
        let mut frameless = self.returns;
        let mut steps_left: Option<u32> = None;
        loop {
            let received = match steps_left {
                Some(_) => self.steps.recv_timeout(FRAME_AFTER_SEEK),
                None if self.returns || self.seeks || self.plays => self.steps.recv_timeout(SILENCE),
                None => self.steps.recv().map_err(RecvTimeoutError::from),
            };
            let step = match received {
                Ok(Step::Opened(from) | Step::Frame(from) | Step::Sought(from) | Step::Ended(from) | Step::Failed(from)) if from != number => continue,
                Ok(step) => step,
                Err(RecvTimeoutError::Timeout) if screen.as_ref().is_some_and(Screen::is_lost) => return Ok(End::Lost),
                Err(RecvTimeoutError::Timeout) if steps_left.is_none() => continue,
                Err(RecvTimeoutError::Timeout) => {
                    steps_left = steps_left.and_then(|left| left.checked_sub(1));
                    if steps_left.is_none() || session.PlaybackState()? != MediaPlaybackState::Paused {
                        steps_left = None;
                        self.sought(&session)?;
                    } else {
                        player.StepForwardOneFrame()?;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(End::Closed),
            };
            self.note(&step);
            match step {
                Step::Opened(_) => {
                    *screen = Screen::new(&session)?;
                    self.start(player, &session, self.seeks)?;
                    (is_open, frameless, self.is_ready) = (true, self.seeks, true);
                    self.hand_over(&session);
                    (self.event)(self.id, READY, session.NaturalDuration()?.Duration);
                }
                Step::Frame(_) => {
                    waits.store(false, Ordering::Release);
                    if self.returns && !self.seeks {
                        continue;
                    }
                    frameless = false;
                    if !self.read(screen, player) {
                        return Ok(End::Lost);
                    }
                    if self.returns {
                        continue;
                    }
                    self.show(screen);
                    if steps_left.take().is_some() {
                        self.sought(&session)?;
                    }
                }
                Step::Sought(_) => {
                    if self.returns {
                        self.returns = false;
                        self.hand_over(&session);
                        if !self.seeks {
                            continue;
                        }
                        self.show(screen);
                    }
                    if frameless && screen.is_some() && session.PlaybackState()? == MediaPlaybackState::Paused {
                        steps_left = Some(STEPS);
                    } else if frameless && screen.as_ref().is_some_and(Screen::is_lost) {
                        return Ok(End::Lost);
                    } else {
                        self.sought(&session)?;
                    }
                }
                Step::Ended(_) => {
                    self.plays = false;
                    (self.event)(self.id, ENDED, 0);
                }
                Step::Failed(_) if self.returns || screen.as_ref().is_some_and(Screen::is_lost) => return Ok(End::Lost),
                Step::Failed(_) => (self.event)(self.id, FAILED, 0),
                Step::Close => return Ok(End::Closed),
                _ if !is_open => {}
                Step::Play => player.Play()?,
                Step::Pause => player.Pause()?,
                Step::Seek(time) => {
                    (frameless, steps_left) = (true, None);
                    session.SetPosition(TimeSpan { Duration: time })?;
                }
                Step::Volume(_) => self.set_volume(player)?,
            }
        }
    }

    fn run(&mut self, path: &str, steps: &Sender<Step>) -> Result<End> {
        let (mut number, mut tries, mut started) = (0, 0, Instant::now());
        loop {
            let waits = Arc::default();
            self.returns = self.is_ready;
            let result = open(path, number, steps, &waits).and_then(|player| {
                let mut screen = None;
                let end = self.follow(number, &player, &waits, &mut screen);
                self.hold();
                let _ = player.Close();
                if end.is_err() && screen.as_ref().is_some_and(Screen::is_lost) { Ok(End::Lost) } else { end }
            });
            if !self.is_ready || !(result == Ok(End::Lost) || self.returns && result.is_err()) {
                return result;
            }
            if started.elapsed() > CALM {
                tries = 0;
            }
            if tries == TRIES || self.rest(FIRST_PAUSE * 2u32.pow(tries)) == End::Closed {
                return Ok(if tries == TRIES { End::Lost } else { End::Closed });
            }
            (number, tries, started) = (number + 1, tries + 1, Instant::now());
        }
    }
}

#[ffi_export]
pub fn loom_film_open(id: u32, path: char_p::Ref<'_>, picture: Picture, event: Event) -> bool {
    let path = path.to_string();
    let (steps, received) = channel();
    films().insert(id, Film { steps: steps.clone(), session: None, time: 0, planes: Vec::new() });
    let started = thread::Builder::new()
        .name("loom-film".into())
        .spawn(move || {
            ensure_apartment();
            let mut show = Show { id, steps: received, picture, event, is_ready: false, returns: false, plays: false, volume: 1., time: 0, seeks: false, has_picture: false };
            if show.run(&path, &steps) != Ok(End::Closed) && films().contains_key(&id) {
                event(id, FAILED, 0);
            }
        })
        .is_ok();
    if !started {
        films().remove(&id);
    }
    started
}

fn send(id: u32, step: Step) {
    if let Some(film) = films().get(&id) {
        let _ = film.steps.send(step);
    }
}

#[ffi_export]
pub fn loom_film_play(id: u32) {
    send(id, Step::Play);
}

#[ffi_export]
pub fn loom_film_pause(id: u32) {
    send(id, Step::Pause);
}

#[ffi_export]
pub fn loom_film_seek(id: u32, time: i64) {
    send(id, Step::Seek(time));
}

#[ffi_export]
pub fn loom_film_volume(id: u32, volume: f32) {
    send(id, Step::Volume(volume));
}

#[ffi_export]
pub fn loom_film_time(id: u32) -> i64 {
    let session = films().get(&id).and_then(|film| film.session.clone());
    let time = session.as_ref().and_then(|session| session.Position().ok());
    films().get(&id).map_or(0, |film| time.filter(|_| film.session == session).map_or(film.time, |time| time.Duration))
}

#[ffi_export]
pub fn loom_film_read(id: u32, mut planes: c_slice::Mut<'_, u8>) -> bool {
    let films = films();
    let Some(film) = films.get(&id).filter(|film| film.planes.len() == planes.len()) else { return false };
    planes.copy_from_slice(&film.planes);
    true
}

#[ffi_export]
pub fn loom_film_close(id: u32) {
    if let Some(film) = films().remove(&id) {
        let _ = film.steps.send(Step::Close);
    }
}
