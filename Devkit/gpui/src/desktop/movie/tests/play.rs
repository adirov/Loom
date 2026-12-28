use super::{super::play::*, join::{ROUND, part}, *};
use loom_win32_shell::graphics::lose_devices;
use std::{env, process::Command, sync::Arc, time::Instant};
use winsafe::{EnumWindows, GetCurrentProcessId};

type Picture = (usize, usize, Vec<u8>);

#[derive(Default)]
struct Seen {
    pictures: Vec<Picture>,
    events: Vec<(u32, i64)>,
}

static SEEN: LazyLock<Mutex<HashMap<u32, Arc<Mutex<Seen>>>>> = LazyLock::new(Mutex::default);
static LAST: AtomicU32 = AtomicU32::new(1);

extern "C" fn on_picture(id: u32, width: u32, height: u32) {
    let seen = SEEN.lock().unwrap().get(&id).cloned();
    let mut planes = vec![0; (width * height * 3 / 2) as usize];
    assert!(loom_film_read(id, planes.as_mut_slice().into()));
    seen.unwrap().lock().unwrap().pictures.push((width as usize, height as usize, planes));
}

extern "C" fn on_event(id: u32, kind: u32, value: i64) {
    let seen = SEEN.lock().unwrap().get(&id).cloned();
    seen.unwrap().lock().unwrap().events.push((kind, value));
}

struct Player(u32, Arc<Mutex<Seen>>);

impl Player {
    fn new(path: &Path) -> Self {
        let player = Self(LAST.fetch_add(1, Ordering::Relaxed), Arc::default());
        SEEN.lock().unwrap().insert(player.0, Arc::clone(&player.1));
        assert!(loom_film_open(player.0, char_p::new(path.to_str().unwrap()).as_ref(), on_picture, on_event));
        loom_film_volume(player.0, 0.);
        player
    }

    fn wait<T>(&self, what: &str, find: impl Fn(&Seen) -> Option<T>) -> T {
        for _ in 0..2_000 {
            if let Some(found) = find(&self.1.lock().unwrap()) {
                return found;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("no {what}: {:?}", self.1.lock().unwrap().events);
    }

    fn event(&self, kind: u32) -> i64 {
        self.wait("event", |seen| seen.events.iter().find(|event| event.0 == kind).map(|event| event.1))
    }

    fn seek(&self, time: i64) -> Picture {
        *self.1.lock().unwrap() = Seen::default();
        loom_film_seek(self.0, time);
        self.event(3);
        thread::sleep(Duration::from_millis(150));
        self.wait("picture", |seen| seen.pictures.last().cloned())
    }
}

impl Drop for Player {
    fn drop(&mut self) { loom_film_close(self.0); }
}

fn sample((width, height, planes): &Picture, across: usize) -> [u8; 3] {
    let (x, y) = (width * across / 4, height / 2);
    let chroma = y / 2 * (width / 2) + x / 2;
    [planes[y * width + x], planes[width * height + chroma], planes[width * height * 5 / 4 + chroma]]
}

fn shades(format: LoomMovieFormat) -> Take {
    let pictures: Vec<_> = (0..10)
        .map(|step| planes(format, move |x, _| if x < format.width / 2 { [20 * step + 30; 3] } else { [200, 30, 30] }))
        .collect();
    part(format, 60, |index| pictures[index as usize / 6].clone())
}

fn without_tag(format: LoomMovieFormat, color: [u8; 3]) -> [u8; 3] {
    let seen = rgba(&planes(format, move |_, _| color), LoomMovieFormat { bt601: true, ..format });
    let shown = planes(LoomMovieFormat { bt601: false, ..format }, move |_, _| [seen[0], seen[1], seen[2]]);
    sample(&(format.width as usize, format.height as usize, shown), 1)
}

#[test]
fn a_seek_shows_the_frame_of_its_time_in_the_right_colors() {
    if !has_encoder() {
        return;
    }
    for (width, height, bt601) in [(320, 192, true), (320, 192, false), (1280, 720, false)] {
        let format = LoomMovieFormat { width, height, bt601, ..ROUND };
        let red = [73, 111, 203];
        let small = if height < 720 { without_tag(format, [200, 30, 30]) } else { red };
        let film = shades(format);
        let player = Player::new(&film.path);
        assert!((player.event(0) - 2 * SECOND).abs() < SECOND / 10);
        for step in [0, 6, 3, 9] {
            let picture = player.seek(step * SECOND / 5 + SECOND / 60);
            assert_eq!([picture.0, picture.1], [width as usize, height as usize]);
            let luma = (16. + 219. * (20. * step as f64 + 30.) / 255.) as u8;
            for (found, wanted) in [(sample(&picture, 1), [[luma, 128, 128]; 2]), (sample(&picture, 3), [red, small])] {
                let near = |wanted: [u8; 3]| found.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 4);
                assert!(wanted.into_iter().any(near), "{width} {bt601} {step}: {found:?}, not {wanted:?}");
            }
            assert!((loom_film_time(player.0) - step * SECOND / 5).abs() < SECOND / 10);
        }
    }
}

#[test]
fn a_seek_ends_with_its_own_picture_on_the_screen() {
    if !has_encoder() {
        return;
    }
    let film = part(ROUND, 60, |index| planes(ROUND, move |_, _| [3 * index as u8 + 30; 3]));
    let player = Player::new(&film.path);
    player.event(0);
    for index in [5, 40, 13, 51, 27].into_iter().cycle().take(60) {
        *player.1.lock().unwrap() = Seen::default();
        loom_film_seek(player.0, (2 * index + 1) * SECOND / 60);
        player.event(3);
        let found = f64::from(sample(player.1.lock().unwrap().pictures.last().expect("a picture"), 1)[0]);
        let wanted = 16. + 219. * (3. * index as f64 + 30.) / 255.;
        assert!((found - wanted).abs() < 1.5, "{index}: {found}, not {wanted}");
    }
}

#[test]
fn a_film_plays_in_real_time_to_its_end_and_a_closed_one_is_silent() {
    if !has_encoder() {
        return;
    }
    let film = shades(ROUND);
    let player = Player::new(&film.path);
    player.event(0);
    let start = std::time::Instant::now();
    loom_film_play(player.0);
    player.event(1);
    let length = start.elapsed().as_secs_f64();
    assert!(length > 1.8, "{length}");
    loom_film_close(player.0);
    thread::sleep(Duration::from_millis(100));
    let count = player.1.lock().unwrap().pictures.len();
    assert!(count > 20, "{count}");
    loom_film_play(player.0);
    loom_film_seek(player.0, 0);
    assert_eq!(loom_film_time(player.0), 0);
    assert!(!loom_film_read(player.0, vec![0; 135_000].as_mut_slice().into()));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(player.1.lock().unwrap().pictures.len(), count);
}

#[test]
fn a_large_film_is_shown_smaller() {
    if !has_encoder() {
        return;
    }
    let film = shades(LoomMovieFormat { width: 1920, height: 1080, ..ROUND });
    let player = Player::new(&film.path);
    player.event(0);
    let picture = player.seek(SECOND / 60);
    assert_eq!([picture.0, picture.1], [1280, 720]);
}

#[test]
fn a_file_that_is_no_film_fails() {
    let path = std::env::temp_dir().join(format!("loom-film-{}-text.mp4", std::process::id()));
    fs::write(&path, b"no film").unwrap();
    Player::new(&path).event(2);
    fs::remove_file(&path).unwrap();
    Player::new(&path).event(2);
}

fn alone(test: &str) -> bool {
    if !has_encoder() || env::var_os("LOOM_LOSES_DEVICES").is_some() {
        return has_encoder();
    }
    let (_, module) = module_path!().split_once("::").unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}")])
        .env("LOOM_LOSES_DEVICES", "1")
        .status()
        .unwrap();
    assert!(status.success());
    false
}

#[test]
fn no_window_of_an_open_film_keeps_other_programs_waiting() {
    if !alone("no_window_of_an_open_film_keeps_other_programs_waiting") {
        return;
    }
    let film = shades(ROUND);
    let player = Player::new(&film.path);
    player.event(0);
    let (send, answers) = channel();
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
        assert!(answers.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}

fn brighter(frames: i64) -> Take {
    part(ROUND, frames, |index| planes(ROUND, move |_, _| [index as u8 + 30; 3]))
}

fn place(picture: &Picture) -> f64 {
    (f64::from(sample(picture, 1)[0]) - 16.) * 255. / 219. - 30.
}

#[test]
fn films_go_on_after_their_graphics_device_was_lost() {
    if !alone("films_go_on_after_their_graphics_device_was_lost") {
        return;
    }
    let film = brighter(150);
    let players = [Player::new(&film.path), Player::new(&film.path)];
    for player in &players {
        player.event(0);
        loom_film_play(player.0);
    }
    thread::sleep(Duration::from_secs(1));
    if lose_devices() == 0 {
        return;
    }
    let mut times = players.each_ref().map(|player| loom_film_time(player.0));
    let start = Instant::now();
    while times.iter().any(|time| *time < 5 * SECOND / 2) {
        assert!(start.elapsed() < Duration::from_secs(20), "{times:?}");
        for (player, time) in players.iter().zip(&mut times) {
            let now = loom_film_time(player.0);
            assert!(now >= *time, "{now} after {time}");
            *time = now;
        }
        thread::yield_now();
    }
    for player in &players {
        player.event(1);
        let seen = player.1.lock().unwrap();
        let places: Vec<_> = seen.pictures.iter().map(place).collect();
        assert!(places.is_sorted_by(|a, b| *b > a - 1.5), "{places:?}");
        assert!(places.iter().any(|place| (90. ..120.).contains(place)), "{places:?}");
        assert_eq!(seen.events.iter().map(|event| event.0).collect::<Vec<_>>(), [0, 1]);
    }
}

#[test]
fn a_paused_film_seeks_and_plays_after_its_graphics_device_was_lost() {
    if !alone("a_paused_film_seeks_and_plays_after_its_graphics_device_was_lost") {
        return;
    }
    let film = brighter(60);
    let player = Player::new(&film.path);
    player.event(0);
    for (time, frame) in [(41, 20.), (0, 0.), (117, 58.)] {
        if lose_devices() == 0 {
            return;
        }
        let (time, found) = (time * SECOND / 60, place(&player.seek(time * SECOND / 60)));
        assert!((found - frame).abs() < 1.5, "{found}, not {frame}");
        assert!((loom_film_time(player.0) - time).abs() < SECOND / 30, "{} {time}", loom_film_time(player.0));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(player.1.lock().unwrap().events.len(), 1);
    }
    player.seek(SECOND / 2);
    lose_devices();
    loom_film_play(player.0);
    player.wait("later picture", |seen| seen.pictures.iter().map(place).find(|place| *place > 40.));
    assert!(loom_film_time(player.0) > SECOND);
}

#[test]
fn a_film_that_closes_after_its_graphics_device_was_lost_is_silent() {
    if !alone("a_film_that_closes_after_its_graphics_device_was_lost_is_silent") {
        return;
    }
    let film = brighter(150);
    for wait in (0..800).step_by(80) {
        let player = Player::new(&film.path);
        player.event(0);
        loom_film_play(player.0);
        player.wait("picture", |seen| seen.pictures.last().cloned());
        if lose_devices() == 0 {
            return;
        }
        thread::sleep(Duration::from_millis(wait));
        loom_film_close(player.0);
        thread::sleep(Duration::from_millis(100));
        let count = player.1.lock().unwrap().pictures.len();
        thread::sleep(Duration::from_millis(500));
        let seen = player.1.lock().unwrap();
        assert_eq!((seen.pictures.len(), seen.events.len()), (count, 1), "{wait}");
    }
}

#[test]
fn a_film_that_loses_its_graphics_device_again_and_again_fails() {
    if !alone("a_film_that_loses_its_graphics_device_again_and_again_fails") {
        return;
    }
    let film = brighter(150);
    let player = Player::new(&film.path);
    player.event(0);
    loom_film_play(player.0);
    let has_failed = || player.1.lock().unwrap().events.iter().any(|event| event.0 == 2);
    let (start, mut losses) = (Instant::now(), 0);
    while !has_failed() {
        assert!(start.elapsed() < Duration::from_secs(30));
        if player.1.lock().unwrap().pictures.drain(..).count() > 0 {
            match lose_devices() {
                0 if losses == 0 => return,
                0 => {}
                _ => losses += 1,
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(losses >= 6, "{losses}");
    assert!(start.elapsed() > Duration::from_secs(7), "{:?}", start.elapsed());
    let time = loom_film_time(player.0);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(loom_film_time(player.0), time);
    assert_eq!(player.1.lock().unwrap().events.iter().map(|event| event.0).collect::<Vec<_>>(), [0, 2]);
}

#[test]
fn a_film_that_cannot_be_opened_again_fails() {
    if !alone("a_film_that_cannot_be_opened_again_fails") {
        return;
    }
    let film = brighter(60);
    let player = Player::new(&film.path);
    player.event(0);
    loom_film_play(player.0);
    player.wait("picture", |seen| seen.pictures.last().cloned());
    if lose_devices() == 0 {
        return;
    }
    let start = Instant::now();
    while fs::remove_file(&film.path).is_err() {
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    player.event(2);
    assert!(start.elapsed() > Duration::from_secs(7), "{:?}", start.elapsed());
    assert_eq!(player.1.lock().unwrap().events.iter().map(|event| event.0).collect::<Vec<_>>(), [0, 2]);
}
