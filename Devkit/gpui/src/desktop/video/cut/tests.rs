use super::*;
use crate::desktop::{
    media::tests::fixture,
    movie::{loom_movie_finish, loom_movie_frame, loom_movie_sound, loom_movie_start},
    still::LoomMovieFormat,
    video::tests::{Run, format, frame_count, has_encoder, quarters_of},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};
use windows::Media::Core::CodecSubtypes;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 192;
const COLORS: [[u8; 3]; 4] = [[200, 30, 30], [30, 160, 60], [40, 60, 210], [255, 255, 255]];

static ENDS: LazyLock<Mutex<HashMap<u32, Sender<bool>>>> = LazyLock::new(Mutex::default);
static NEXT: Mutex<u32> = Mutex::new(800_000);

extern "C" fn on_end(id: u32, done: bool) {
    let sender = ENDS.lock().unwrap().remove(&id);
    sender.unwrap().send(done).unwrap();
}

struct Film {
    run: Run,
}

impl Film {
    fn new(name: &str, picture: impl Fn(usize) -> Vec<u8>) -> Option<Self> {
        Self::sized(name, WIDTH, HEIGHT, picture)
    }

    fn sized(name: &str, width: u32, height: u32, picture: impl Fn(usize) -> Vec<u8>) -> Option<Self> {
        if !has_encoder(CodecSubtypes::VideoFormatH264()) {
            return None;
        }
        let mut format = format(10, 1, 3);
        (format.width, format.height) = (width, height);
        let run = Run::new(&format!("film-{name}"), format);
        let times: Vec<i64> = (0..20).map(|index| index * SECOND / 10).collect();
        run.frames(&times, 2 * SECOND, picture);
        assert!(run.finish());
        Some(Self { run })
    }

    fn quarters(name: &str) -> Option<Self> {
        Self::new(name, |_| quarters_of(WIDTH, HEIGHT, 0))
    }

    fn path(&self) -> &Path {
        &self.run.path
    }

    fn cut(&self, name: &str, view: LoomVideoView, range: LoomVideoRange) -> Piece {
        let path = std::env::temp_dir().join(format!("loom-cut-{}-{name}.mp4", std::process::id()));
        let _ = fs::remove_file(&path);
        self.cut_to(path, view, range)
    }

    fn cut_to(&self, path: PathBuf, view: LoomVideoView, range: LoomVideoRange) -> Piece {
        Piece::new(path, |id, output| loom_video_cut(id, text(self.path()).as_ref(), output, view, range, on_end))
    }
}

struct Piece {
    id: u32,
    path: PathBuf,
    end: Receiver<bool>,
}

impl Piece {
    fn new(path: PathBuf, start: impl FnOnce(u32, char_p::Ref<'_>) -> bool) -> Self {
        let id = {
            let mut next = NEXT.lock().unwrap();
            *next += 1;
            *next
        };
        let (sender, end) = channel();
        ENDS.lock().unwrap().insert(id, sender);
        assert!(start(id, text(&path).as_ref()));
        Self { id, path, end }
    }

    fn is_done(&self) -> bool {
        self.end.recv_timeout(Duration::from_secs(60)).unwrap()
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn text(path: &Path) -> char_p::Box {
    char_p::Box::try_from(path.to_str().unwrap().to_owned()).unwrap()
}

fn whole() -> LoomVideoView {
    LoomVideoView { left: 0., top: 0., width: WIDTH as f32, height: HEIGHT as f32, turns: 0, mirrored: false, out_width: WIDTH, out_height: HEIGHT }
}

fn range(start: i64, end: i64) -> LoomVideoRange {
    LoomVideoRange { start, end, max_bytes: 2 << 20 }
}

fn shown(path: &Path, time: i64, view: LoomVideoView) -> Option<Vec<u8>> {
    let mut rgba = vec![0; (view.out_width * view.out_height * 4) as usize];
    loom_video_still(text(path).as_ref(), time, view, rgba.as_mut_slice().into()).then_some(rgba)
}

fn corners(rgba: &[u8], width: u32, height: u32) -> [usize; 4] {
    [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x, y)| {
        let start = ((height / 4 * y * width + width / 4 * x) * 4) as usize;
        let found = &rgba[start..start + 3];
        let distance = |color: &[u8; 3]| found.iter().zip(color).map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>();
        let nearest = (0..4).min_by_key(|index| distance(&COLORS[*index])).unwrap();
        assert!(distance(&COLORS[nearest]) < 60, "{found:?} at {x},{y}");
        nearest
    })
}

#[test]
fn a_cut_and_its_still_show_the_same_part_in_every_direction() {
    let Some(film) = Film::quarters("directions") else { return };
    assert_eq!(loom_video_info(text(film.path()).as_ref()), LoomVideoInfo { width: WIDTH, height: HEIGHT, duration: 2 * SECOND });
    let turned = [[0, 1, 2, 3], [2, 0, 3, 1], [3, 2, 1, 0], [1, 3, 0, 2]];
    for (name, left, top, seen) in [("right", 176., 48., [1, 1, 3, 3]), ("bottom", 96., 96., [2, 3, 2, 3])] {
        for (turns, mirrored) in (0..8).map(|index| (index / 2, index % 2 == 1)) {
            let sides = if turns % 2 == 0 { [128, 96] } else { [96, 128] };
            let view = LoomVideoView { left, top, width: 128., height: 96., turns: turns as u32, mirrored, out_width: sides[0], out_height: sides[1] };
            let wanted = turned[turns].map(|corner| seen[if mirrored { corner ^ 1 } else { corner }]);
            let still = shown(film.path(), SECOND, view).unwrap();
            assert_eq!(corners(&still, sides[0], sides[1]), wanted, "still {name} {turns} {mirrored}");
            let piece = film.cut(&format!("direction-{name}-{turns}-{mirrored}"), view, range(0, SECOND));
            assert!(piece.is_done(), "{name} {turns} {mirrored}");
            let info = loom_video_info(text(&piece.path).as_ref());
            assert_eq!([info.width, info.height], sides);
            let plain = LoomVideoView { left: 0., top: 0., width: sides[0] as f32, height: sides[1] as f32, turns: 0, mirrored: false, ..view };
            let cut = shown(&piece.path, SECOND / 2, plain).unwrap();
            assert_eq!(corners(&cut, sides[0], sides[1]), wanted, "cut {name} {turns} {mirrored}");
        }
    }
}

#[test]
fn a_film_with_sound_is_shown_like_one_without() {
    if !has_encoder(CodecSubtypes::VideoFormatH264()) {
        return;
    }
    let path = std::env::temp_dir().join(format!("loom-cut-{}-sound.mp4", std::process::id()));
    let _ = fs::remove_file(&path);
    let format = LoomMovieFormat { width: WIDTH, height: HEIGHT, turn: 0, sound_rate: 48_000, bit_rate: 1_000_000, bt601: false, full_range: false };
    let film = Piece::new(path, |id, path| loom_movie_start(id, path, format, on_end));
    let area = (WIDTH * HEIGHT) as usize;
    for index in 0..20 {
        let planes = [vec![index as u8 * 10 + 30; area], vec![128; area / 2]].concat();
        assert_eq!(loom_movie_frame(film.id, planes.as_slice().into(), index * SECOND / 10), 0);
        assert_eq!(loom_movie_sound(film.id, vec![0; 9_600].as_slice().into()), 0);
    }
    loom_movie_finish(film.id, 2 * SECOND);
    assert!(film.is_done());
    for index in [0, 7, 19] {
        let rgba = shown(&film.path, index * SECOND / 10, whole()).expect("a picture");
        let (found, wanted) = (rgba[(area / 2 + WIDTH as usize / 2) * 4], (index * 10 + 14) * 255 / 219);
        assert!(found.abs_diff(wanted as u8) <= 5, "{index}: {found}, not {wanted}");
    }
}

#[test]
fn a_webm_film_is_shown() {
    let film = Piece { id: 0, path: std::env::temp_dir().join(format!("loom-cut-{}-sample.webm", std::process::id())), end: channel().1 };
    fs::copy(fixture("sample.webm"), &film.path).unwrap();
    if loom_video_info(text(&film.path).as_ref()).width == 0 {
        return;
    }
    let (sender, stills) = channel();
    let path = film.path.clone();
    thread::spawn(move || sender.send(shown(&path, SECOND / 2, LoomVideoView { width: 64., height: 48., out_width: 64, out_height: 48, ..whole() })));
    let rgba = stills.recv_timeout(Duration::from_secs(60)).expect("an answer").expect("a picture");
    let corner = &rgba[(42 * 64 + 56) * 4..][..3];
    assert!(corner.iter().zip([0, 255, 255]).all(|(a, b)| a.abs_diff(b) < 12), "{corner:?}");
}

#[test]
fn a_vp9_film_is_shown_at_the_asked_time() {
    let film = Piece { id: 0, path: std::env::temp_dir().join(format!("loom-cut-{}-vp9-long.mp4", std::process::id())), end: channel().1 };
    fs::copy(fixture("vp9-long.mp4"), &film.path).unwrap();
    if loom_video_info(text(&film.path).as_ref()).width == 0 {
        return;
    }
    let view = LoomVideoView { width: 64., height: 48., out_width: 64, out_height: 48, ..whole() };
    for index in [0, 1, 20, 45, 59] {
        let found = shown(&film.path, (2 * index + 1) * SECOND / 60, view).expect("a picture")[0];
        assert!(found.abs_diff((index * 3 * 255 / 219) as u8) <= 5, "{index}: {found}");
    }
}

#[test]
fn a_cut_keeps_only_its_time() {
    let gray = |index: usize| [index as u8 * 12, index as u8 * 12, index as u8 * 12, 255].repeat((WIDTH * HEIGHT) as usize);
    let Some(film) = Film::new("time", gray) else { return };
    let at = |path: &Path, time: i64| shown(path, time, whole()).unwrap()[((HEIGHT / 2 * WIDTH + WIDTH / 2) * 4) as usize];
    for index in [0, 5, 19] {
        for shift in [0, 1, SECOND / 20, SECOND / 10 - 1] {
            assert!(at(film.path(), index * SECOND / 10 + shift).abs_diff(index as u8 * 12) <= 4, "{index} {shift}");
        }
    }
    let piece = film.cut("time", whole(), range(SECOND / 2, SECOND * 3 / 2));
    assert!(piece.is_done());
    assert_eq!(frame_count(&piece.path), 10);
    assert_eq!(loom_video_info(text(&piece.path).as_ref()).duration, SECOND);
    assert!(at(&piece.path, SECOND / 20).abs_diff(60) <= 5);
    assert!(at(&piece.path, SECOND * 19 / 20).abs_diff(168) <= 5);
}

#[test]
fn a_cut_stays_under_its_size() {
    let blocks = |index: usize| {
        let color = |x: u32, y: u32| (y / 8 * 997 + x / 8 + 1).wrapping_mul(2_654_435_761).to_be_bytes();
        (0..WIDTH * HEIGHT).flat_map(|at| { let [a, b, c, _] = color(at % WIDTH + index as u32 * 5, at / WIDTH + index as u32 * 3); [a, b, c, 255] }).collect()
    };
    let Some(film) = Film::new("size", blocks) else { return };
    for max_bytes in [1 << 20, 60_000, 30_000, 15_000, 100] {
        let piece = film.cut(&format!("size-{max_bytes}"), whole(), LoomVideoRange { max_bytes, ..range(0, 2 * SECOND) });
        let is_done = piece.is_done();
        assert!(is_done || max_bytes < 1 << 20);
        assert!(!is_done || max_bytes > 100);
        assert_eq!(is_done, piece.path.exists());
        assert!(!is_done || fs::metadata(&piece.path).unwrap().len() <= max_bytes.cast_unsigned());
    }
}

#[test]
fn a_stopped_or_refused_cut_leaves_no_file() {
    let Some(film) = Film::quarters("refused") else { return };
    let stopped = film.cut("stopped", whole(), range(0, 2 * SECOND));
    loom_video_cut_stop(stopped.id);
    assert!(!stopped.is_done());
    assert!(!stopped.path.exists());
    assert_eq!(loom_video_cut_progress(stopped.id), 0.);
    let outside = LoomVideoView { left: 1., ..whole() };
    for (name, view, range) in [("outside", outside, range(0, SECOND)), ("late", whole(), range(0, 3 * SECOND)), ("empty", whole(), range(SECOND, SECOND))] {
        let piece = film.cut(name, view, range);
        assert!(!piece.is_done(), "{name}");
        assert!(!piece.path.exists());
    }
    assert!(shown(film.path(), 0, outside).is_none());
    let taken = std::env::temp_dir().join(format!("loom-cut-{}-taken.mp4", std::process::id()));
    fs::write(&taken, b"mine").unwrap();
    let piece = film.cut_to(taken.clone(), whole(), range(0, SECOND));
    assert!(!piece.is_done());
    assert_eq!(fs::read(&taken).unwrap(), b"mine");
}

#[test]
fn a_video_that_says_it_is_turned_is_shown_and_cut_upright() {
    let Some(film) = Film::quarters("turned") else { return };
    let data = fs::read(film.path()).unwrap();
    let matrix = |parts: [i32; 8]| parts.into_iter().chain([0x4000_0000]).flat_map(i32::to_be_bytes).collect::<Vec<u8>>();
    let (one, width, height) = (0x10000, WIDTH.cast_signed() << 16, HEIGHT.cast_signed() << 16);
    let header = data.windows(4).position(|part| part == b"tkhd").unwrap();
    let place = header + data[header..].windows(36).position(|part| part == matrix([one, 0, 0, 0, one, 0, 0, 0])).unwrap();
    for (name, parts, seen) in [
        ("90", [0, one, 0, -one, 0, 0, height, 0], [2, 0, 3, 1]),
        ("180", [-one, 0, 0, 0, -one, 0, width, height], [3, 2, 1, 0]),
        ("270", [0, -one, 0, one, 0, 0, 0, width], [1, 3, 0, 2]),
    ] {
        let mut data = data.clone();
        data[place..place + 36].copy_from_slice(&matrix(parts));
        fs::write(film.path(), data).unwrap();
        let sides = if name == "180" { [WIDTH, HEIGHT] } else { [HEIGHT, WIDTH] };
        let info = loom_video_info(text(film.path()).as_ref());
        assert_eq!([info.width, info.height], sides, "{name}");
        for (turns, mirrored) in (0..8).map(|index| (index / 2, index % 2 == 1)) {
            let turned = [[0, 1, 2, 3], [2, 0, 3, 1], [3, 2, 1, 0], [1, 3, 0, 2]][turns];
            let wanted = turned.map(|corner| seen[if mirrored { corner ^ 1 } else { corner }]);
            let out = if turns % 2 == 0 { sides } else { [sides[1], sides[0]] }.map(|side| side / 2);
            let view = LoomVideoView { left: 0., top: 0., width: sides[0] as f32, height: sides[1] as f32, turns: turns as u32, mirrored, out_width: out[0], out_height: out[1] };
            let still = shown(film.path(), SECOND, view).unwrap();
            assert_eq!(corners(&still, out[0], out[1]), wanted, "still {name} {turns} {mirrored}");
            let piece = film.cut(&format!("turned-{name}-{turns}-{mirrored}"), view, range(0, SECOND));
            assert!(piece.is_done(), "{name} {turns} {mirrored}");
            let info = loom_video_info(text(&piece.path).as_ref());
            assert_eq!([info.width, info.height], out, "cut {name} {turns} {mirrored}");
            let plain = LoomVideoView { width: out[0] as f32, height: out[1] as f32, turns: 0, mirrored: false, ..view };
            assert_eq!(corners(&shown(&piece.path, SECOND / 2, plain).unwrap(), out[0], out[1]), wanted, "cut {name} {turns} {mirrored}");
        }
    }
}

#[test]
fn colors_stay_the_same_at_every_size() {
    for (width, height, parts) in [(480, 640, [1, 2]), (322, 186, [1, 3])] {
        let picture = quarters_of(width, height, 0);
        let Some(film) = Film::sized(&format!("colors-{width}"), width, height, |_| picture.clone()) else { return };
        let near = |path: &Path, view: LoomVideoView, name: &str| {
            let rgba = shown(path, SECOND / 2, view).unwrap_or_else(|| panic!("{name} {width}x{height} {view:?}"));
            for (index, color) in COLORS.iter().enumerate() {
                let (x, y) = (index as u32 % 2 * 2 + 1, index as u32 / 2 * 2 + 1);
                let start = ((view.out_height * y / 4 * view.out_width + view.out_width * x / 4) * 4) as usize;
                let found = &rgba[start..start + 3];
                assert!(found.iter().zip(color).all(|(a, b)| a.abs_diff(*b) <= 5), "{name} {width}x{height} {view:?}: {found:?}, not {color:?}");
            }
        };
        for part in parts {
            let sides = [width, height].map(|side| (side / part).next_multiple_of(2));
            let view = LoomVideoView { left: 0., top: 0., width: width as f32, height: height as f32, turns: 0, mirrored: false, out_width: sides[0], out_height: sides[1] };
            near(film.path(), view, "still");
            let piece = film.cut(&format!("colors-{width}-{part}"), view, range(0, SECOND));
            assert!(piece.is_done());
            near(&piece.path, LoomVideoView { width: sides[0] as f32, height: sides[1] as f32, ..view }, "cut");
        }
    }
}
