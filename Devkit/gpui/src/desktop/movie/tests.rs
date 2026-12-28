mod join;
mod play;

use super::*;
use crate::desktop::still::{
    rgba,
    tests::{planes, quarters},
};
use safer_ffi::char_p;
use std::{
    f64::consts::TAU,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};
use windows::{
    Foundation::IClosable,
    Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode},
    Media::{
        Core::{CodecCategory, CodecKind, CodecQuery, CodecSubtypes},
        Editing::{MediaClip, MediaComposition, VideoFramePrecision},
        MediaProperties::AudioEncodingQuality,
    },
    Storage::{
        FileAccessMode, StorageFile, StorageOpenOptions,
        Streams::{FileOpenDisposition, FileRandomAccessStream},
    },
    core::HSTRING,
};

static LISTENERS: LazyLock<Mutex<HashMap<u32, Sender<bool>>>> = LazyLock::new(Mutex::default);
static LAST: AtomicU32 = AtomicU32::new(1);

extern "C" fn on_finished(id: u32, done: bool) {
    let listener = LISTENERS.lock().unwrap().remove(&id);
    listener.unwrap().send(done).unwrap();
}

fn has_encoder() -> bool {
    loom_win32_shell::hello::ensure_apartment();
    CodecQuery::new()
        .and_then(|query| {
            query.FindAllAsync(CodecKind::Video, CodecCategory::Encoder, &CodecSubtypes::VideoFormatH264()?)?.join()
        })
        .and_then(|codecs| codecs.Size())
        .is_ok_and(|count| count > 0)
}

const PLAIN: LoomMovieFormat =
    LoomMovieFormat { width: 320, height: 240, turn: 0, sound_rate: 0, bit_rate: 0, bt601: false, full_range: false };

struct Take {
    id: u32,
    path: PathBuf,
    finished: Receiver<bool>,
}

impl Take {
    fn new(format: LoomMovieFormat) -> Self {
        let id = LAST.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("loom-movie-{}-{id}.mp4", std::process::id()));
        let _ = fs::remove_file(&path);
        Self::at(id, path, format)
    }

    fn at(id: u32, path: PathBuf, format: LoomMovieFormat) -> Self {
        let (sender, finished) = channel();
        LISTENERS.lock().unwrap().insert(id, sender);
        assert!(loom_movie_start(id, char_p::new(path.to_str().unwrap()).as_ref(), format, on_finished));
        Self { id, path, finished }
    }

    fn frame(&self, planes: &[u8], time: i64) -> u32 {
        for _ in 0..1000 {
            let answer = loom_movie_frame(self.id, planes.into(), time);
            if answer != SKIPPED {
                return answer;
            }
            thread::sleep(Duration::from_millis(10));
        }
        SKIPPED
    }

    fn done(&self) -> bool {
        self.finished.recv_timeout(Duration::from_secs(60)).unwrap()
    }

    fn finish(&self, end: i64) -> bool {
        loom_movie_finish(self.id, end);
        self.done()
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn clip(path: &Path) -> MediaClip {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path)).unwrap().join().unwrap();
    MediaClip::CreateFromFileAsync(&file).unwrap().join().unwrap()
}

fn corners(path: &Path, time: i64, width: u32, height: u32) -> [[u8; 3]; 4] {
    let film = MediaComposition::new().unwrap();
    film.Clips().unwrap().Append(&clip(path)).unwrap();
    let still = film
        .GetThumbnailAsync(
            TimeSpan { Duration: time },
            width.cast_signed(),
            height.cast_signed(),
            VideoFramePrecision::NearestFrame,
        )
        .unwrap()
        .join()
        .unwrap();
    let decoder = BitmapDecoder::CreateAsync(&still).unwrap().join().unwrap();
    assert_eq!((decoder.PixelWidth().unwrap(), decoder.PixelHeight().unwrap()), (width, height));
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Ignore,
            &BitmapTransform::new().unwrap(),
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .unwrap()
        .join()
        .unwrap()
        .DetachPixelData()
        .unwrap()
        .to_vec();
    [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x, y)| {
        let start = ((height * y / 4 * width + width * x / 4) * 4) as usize;
        [0, 1, 2].map(|channel| pixels[start + channel])
    })
}

fn assert_corners(path: &Path, width: u32, height: u32, order: [usize; 4]) {
    let found = corners(path, SECOND / 5, width, height);
    let file = fs::read(path).unwrap();
    let tag = file.windows(8).position(|part| part == b"colrnclx").unwrap();
    let written = LoomMovieFormat { full_range: file[tag + 14] == 0x80, ..PLAIN };
    let read_as = |bt601: bool, full_range: bool| {
        let pixels = rgba(&planes(written, quarters(written)), LoomMovieFormat { bt601, full_range, ..PLAIN });
        order.map(|index| {
            let (x, y) = (80 + index % 2 * 160, 60 + index / 2 * 120);
            [0, 1, 2].map(|channel| pixels[(y * 320 + x) * 4 + channel])
        })
    };
    let near = |colors: [[u8; 3]; 4]| {
        found.as_flattened().iter().zip(colors.as_flattened()).all(|(a, b)| a.abs_diff(*b) <= 8)
    };
    let right = read_as(false, written.full_range);
    // The reader of Windows 10 leaves the tag out
    let without_tag = [read_as(true, written.full_range), read_as(false, false), read_as(true, false)];
    assert!(near(right) || without_tag.into_iter().any(near), "{found:?}, not {right:?}");
}

fn boxes<'a>(data: &'a [u8], name: &[u8; 4]) -> Vec<&'a [u8]> {
    let (mut found, mut rest) = (Vec::new(), data);
    while rest.len() >= 8 {
        let short = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let (header, size) = match short {
            0 => (8, rest.len()),
            1 => (16, u64::from_be_bytes(rest[8..16].try_into().unwrap()) as usize),
            _ => (8, short),
        };
        let kind: &[u8; 4] = rest[4..8].try_into().unwrap();
        if kind == name {
            found.push(&rest[header..size]);
        } else if [b"moov", b"trak", b"mdia", b"minf", b"stbl"].contains(&kind) {
            found.extend(boxes(&rest[header..size], name));
        }
        rest = &rest[size..];
    }
    found
}

fn frame_count(path: &Path) -> u32 {
    let file = fs::read(path).unwrap();
    let track = boxes(&file, b"trak").into_iter().find(|track| track.windows(4).any(|part| part == b"vmhd")).unwrap();
    let table = boxes(track, b"stts")[0];
    table[8..].as_chunks::<8>().0.iter().map(|entry| u32::from_be_bytes(entry[..4].try_into().unwrap())).sum()
}

fn heard(path: &Path) -> Vec<i16> {
    let wave = path.with_extension("wav");
    let _ = fs::remove_file(&wave);
    let open = |path: &Path, access, disposition| {
        FileRandomAccessStream::OpenWithOptionsAsync(&HSTRING::from(path), access, StorageOpenOptions::None, disposition)
            .unwrap()
            .join()
            .unwrap()
    };
    let input = open(path, FileAccessMode::Read, FileOpenDisposition::OpenExisting);
    let output = open(&wave, FileAccessMode::ReadWrite, FileOpenDisposition::CreateNew);
    let profile = MediaEncodingProfile::CreateWav(AudioEncodingQuality::High).unwrap();
    profile.SetAudio(&AudioEncodingProperties::CreatePcm(48_000, 1, 16).unwrap()).unwrap();
    let prepared =
        MediaTranscoder::new().unwrap().PrepareStreamTranscodeAsync(&input, &output, &profile).unwrap().join().unwrap();
    prepared.TranscodeAsync().unwrap().join().unwrap();
    output.cast::<IClosable>().unwrap().Close().unwrap();
    let file = fs::read(&wave).unwrap();
    fs::remove_file(&wave).unwrap();
    let start = file.windows(4).position(|part| part == b"data").unwrap() + 8;
    file[start..].as_chunks::<2>().0.iter().map(|sample| i16::from_le_bytes(*sample)).collect()
}

fn tone(rate: u32, from: usize, count: usize) -> Vec<u8> {
    (from..from + count)
        .flat_map(|index| {
            let turn = index as f64 * 440. / f64::from(rate) * TAU;
            ((turn.sin() * 12_000.) as i16).to_le_bytes()
        })
        .collect()
}

fn loudness(samples: &[i16]) -> f64 {
    (samples.iter().map(|sample| f64::from(*sample).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

#[test]
fn colors_of_every_camera_stay_as_they_are() {
    if !has_encoder() {
        return;
    }
    for (bt601, full_range) in [(false, false), (true, false), (false, true), (true, true)] {
        let format = LoomMovieFormat { bt601, full_range, ..PLAIN };
        let picture = planes(format, quarters(format));
        let take = Take::new(format);
        for index in 0..15 {
            assert_eq!(take.frame(&picture, index * SECOND / 30), WRITTEN);
        }
        assert!(take.finish(SECOND / 2));
        assert_eq!(frame_count(&take.path), 15);
        let file = fs::read(&take.path).unwrap();
        let tags = file.windows(8).position(|part| part == b"colrnclx").unwrap() + 8;
        let (primaries, matrix) = if bt601 { (6, 5) } else { (1, 1) };
        assert_eq!(file[tags..tags + 7], [0, primaries, 0, 1, 0, matrix, u8::from(full_range) << 7]);
        assert_corners(&take.path, 320, 240, [0, 1, 2, 3]);
    }
}

#[test]
fn sound_stays_with_the_picture() {
    if !has_encoder() {
        return;
    }
    for rate in [48_000, 44_100, 16_000, 8_000, 96_000] {
        let format = LoomMovieFormat { sound_rate: rate, ..PLAIN };
        let (bright, dark) = (planes(format, |_, _| [255; 3]), planes(format, |_, _| [0; 3]));
        let take = Take::new(format);
        let half = rate as usize / 2;
        for index in 0..60 {
            let picture = if index < 30 { &dark } else { &bright };
            assert_eq!(take.frame(picture, index * SECOND / 30), WRITTEN);
            let (from, to) = (index as usize * half / 15, (index as usize + 1) * half / 15);
            let sound = if index < 30 { vec![0; (to - from) * 2] } else { tone(rate, from, to - from) };
            assert_eq!(loom_movie_sound(take.id, sound.as_slice().into()), WRITTEN);
        }
        assert!(take.finish(2 * SECOND));
        assert_eq!(frame_count(&take.path), 60);
        let sound = heard(&take.path);
        assert!((96_000..98_304).contains(&sound.len()), "{rate}: {}", sound.len());
        assert!(loudness(&sound[..47_000]) < 1., "{rate}");
        assert!((loudness(&sound[52_800..86_400]) - 8_485.).abs() < 100., "{rate}");
        let start = sound.iter().position(|sample| sample.abs() > 3_000).unwrap();
        assert!(start.abs_diff(48_000) < 200, "{rate}: {start}");
    }
}

#[test]
fn a_turned_camera_gives_an_upright_film() {
    if !has_encoder() {
        return;
    }
    for (turn, order) in [(1, [2, 0, 3, 1]), (2, [3, 2, 1, 0]), (3, [1, 3, 0, 2])] {
        let format = LoomMovieFormat { turn, ..PLAIN };
        let picture = planes(format, quarters(format));
        let take = Take::new(format);
        for index in 0..10 {
            assert_eq!(take.frame(&picture, index * SECOND / 30), WRITTEN);
        }
        assert!(take.finish(SECOND / 3));
        let (width, height) = if turn == 2 { (320, 240) } else { (240, 320) };
        assert_corners(&take.path, width, height, order);
    }
}

#[test]
fn every_frame_of_a_slow_and_of_a_fast_camera_is_kept() {
    if !has_encoder() {
        return;
    }
    let picture = planes(PLAIN, quarters(PLAIN));
    for rate in [10, 60] {
        let take = Take::new(PLAIN);
        for index in 0..rate {
            assert_eq!(take.frame(&picture, index * SECOND / rate), WRITTEN);
        }
        assert!(take.finish(SECOND));
        assert_eq!(clip(&take.path).OriginalDuration().unwrap().Duration, SECOND, "{rate}");
        assert_eq!(i64::from(frame_count(&take.path)), rate);
    }
}

#[test]
fn frames_are_skipped_while_too_many_wait() {
    if !has_encoder() {
        return;
    }
    let format = LoomMovieFormat { width: 1920, height: 1080, sound_rate: 48_000, ..PLAIN };
    let picture = vec![128; format.byte_count()];
    let take = Take::new(format);
    let add = |index: i64| loom_movie_frame(take.id, picture.as_slice().into(), index * SECOND / 30);
    let written = (0..300).position(|index| add(index) != WRITTEN).unwrap();
    assert!(written >= 41, "{written}");
    assert_eq!(add(300), SKIPPED);
    assert!(take.finish(10 * SECOND));
}

#[test]
fn a_cancelled_take_leaves_no_file() {
    if !has_encoder() {
        return;
    }
    let format = LoomMovieFormat { sound_rate: 48_000, ..PLAIN };
    let picture = planes(format, quarters(format));
    for sent in [0, 1, 20] {
        let take = Take::new(format);
        for index in 0..sent {
            assert_eq!(take.frame(&picture, index * SECOND / 30), WRITTEN);
            assert_eq!(loom_movie_sound(take.id, tone(48_000, 0, 1_600).as_slice().into()), WRITTEN);
        }
        loom_movie_cancel(take.id);
        assert!(!take.done());
        assert!(!take.path.exists());
        assert_eq!(loom_movie_frame(take.id, picture.as_slice().into(), SECOND), FAILED);
        assert_eq!(loom_movie_sound(take.id, tone(48_000, 0, 4).as_slice().into()), FAILED);
        loom_movie_finish(take.id, SECOND);
        loom_movie_cancel(take.id);
    }
}

#[test]
fn wrong_frames_and_formats_are_refused() {
    let path = std::env::temp_dir().join(format!("loom-movie-{}-refused.mp4", std::process::id()));
    let text = char_p::new(path.to_str().unwrap());
    for format in [
        LoomMovieFormat { width: 321, ..PLAIN },
        LoomMovieFormat { height: 0, ..PLAIN },
        LoomMovieFormat { width: 8_192, ..PLAIN },
        LoomMovieFormat { turn: 4, ..PLAIN },
        LoomMovieFormat { sound_rate: 200_000, ..PLAIN },
    ] {
        assert!(!loom_movie_start(0, text.as_ref(), format, on_finished), "{format:?}");
    }
    if !has_encoder() {
        return;
    }
    let picture = planes(PLAIN, quarters(PLAIN));
    let take = Take::new(PLAIN);
    assert_eq!(take.frame(&picture[1..], 0), FAILED);
    assert_eq!(take.frame(&picture, SECOND / 10), WRITTEN);
    assert_eq!(take.frame(&picture, SECOND / 10), FAILED);
    assert_eq!(loom_movie_sound(take.id, tone(48_000, 0, 4).as_slice().into()), FAILED);
    loom_movie_cancel(take.id);
    assert!(!take.done());
}

#[test]
fn an_existing_file_stays_as_it_is() {
    let id = LAST.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("loom-movie-{}-kept.mp4", std::process::id()));
    fs::write(&path, b"mine").unwrap();
    let take = Take::at(id, path, PLAIN);
    assert!(!take.done());
    assert_eq!(fs::read(&take.path).unwrap(), b"mine");
}
