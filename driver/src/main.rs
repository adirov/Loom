use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use std::{
    env,
    fs::File,
    io::BufWriter,
    os::{fd::AsFd, unix::fs::FileExt},
    process::{Command, exit},
    thread::sleep,
    time::Duration,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer,
        wl_output::WlOutput,
        wl_pointer::ButtonState,
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
    },
};
use wayland_protocols_wlr::{
    screencopy::v1::client::{
        zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1},
        zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
    },
    virtual_pointer::v1::client::{zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1},
};

mod keyboard {
    use wayland_client::{self, protocol::*};
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("virtual-keyboard.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("virtual-keyboard.xml");
}
use keyboard::{zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1};

#[derive(Default)]
struct State {
    shape: Option<(Format, u32, u32, u32)>,
    done: Option<bool>,
    inverted: bool,
}

struct Shot {
    width: usize,
    height: usize,
    rgb: Vec<[u8; 3]>,
}

struct Driver {
    queue: EventQueue<State>,
    mouse: ZwlrVirtualPointerV1,
    copier: ZwlrScreencopyManagerV1,
    output: WlOutput,
    shm: WlShm,
    failed: bool,
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<ZwlrScreencopyFrameV1, ()> for State {
    fn event(state: &mut Self, _: &ZwlrScreencopyFrameV1, event: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            frame::Event::Buffer { format: WEnum::Value(format), width, height, stride } => state.shape = Some((format, width, height, stride)),
            frame::Event::Flags { flags: WEnum::Value(flags) } => state.inverted = flags.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => state.done = Some(true),
            frame::Event::Failed => state.done = Some(false),
            _ => {}
        }
    }
}
delegate_noop!(State: ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ZwlrVirtualPointerV1);
delegate_noop!(State: ZwlrScreencopyManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);
delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlOutput);
delegate_noop!(State: ignore WlBuffer);

impl Shot {
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        self.rgb[y * self.width + x]
    }

    fn bar(&self, color: [u8; 3]) -> i32 {
        let is = |x: usize, y: usize| self.at(x, y).iter().zip(color).all(|(a, b)| a.abs_diff(b) < 40);
        (0..self.height).map(|y| (0..self.width).filter(|x| is(*x, y)).count()).max().unwrap_or(0) as i32
    }

    fn cursor(&self) -> Option<(usize, usize)> {
        let ground = self.at(self.width - 20, 300);
        let (xs, ys) = (300..self.width - 20, 240..420);
        let marks: Vec<_> = ys.flat_map(|y| xs.clone().map(move |x| (x, y))).filter(|(x, y)| self.at(*x, *y).iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 24)).collect();
        (marks.len() > 8).then(|| (marks.iter().map(|m| m.0).min().unwrap(), marks.iter().map(|m| m.1).min().unwrap()))
    }

    fn save(&self, path: &str) {
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&self.rgb.concat()).unwrap();
    }
}

impl Driver {
    fn sync(&mut self) {
        self.queue.roundtrip(&mut State::default()).unwrap();
    }

    fn frame(&mut self) {
        self.mouse.frame();
        self.sync();
    }

    fn button(&mut self, code: u32, state: ButtonState) {
        self.mouse.button(0, code, state);
        self.frame();
    }

    fn shot(&mut self) -> Shot {
        let (handle, mut state) = (self.queue.handle(), State::default());
        let copy = self.copier.capture_output(1, &self.output, &handle, ());
        while state.shape.is_none() && state.done.is_none() {
            self.queue.blocking_dispatch(&mut state).unwrap();
        }
        let (format, width, height, stride) = state.shape.expect("sway offers no picture of the output");
        assert!(matches!(format, Format::Xrgb8888 | Format::Argb8888 | Format::Xbgr8888 | Format::Abgr8888), "format {format:?}");
        let size = stride * height;
        let memory = memfd_create("shot", MemfdFlags::CLOEXEC).unwrap();
        ftruncate(&memory, size.into()).unwrap();
        let pool = self.shm.create_pool(memory.as_fd(), size as i32, &handle, ());
        let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, &handle, ());
        copy.copy(&buffer);
        while state.done.is_none() {
            self.queue.blocking_dispatch(&mut state).unwrap();
        }
        assert_eq!(state.done, Some(true), "sway could not copy the output");
        let mut bytes = vec![0; size as usize];
        File::from(memory).read_exact_at(&mut bytes, 0).unwrap();
        copy.destroy();
        buffer.destroy();
        pool.destroy();
        let blue_first = matches!(format, Format::Xrgb8888 | Format::Argb8888);
        let mut rgb = Vec::with_capacity((width * height) as usize);
        for y in 0..height as usize {
            let row = if state.inverted { height as usize - 1 - y } else { y } * stride as usize;
            for pixel in bytes[row..row + width as usize * 4].chunks_exact(4) {
                rgb.push(if blue_first { [pixel[2], pixel[1], pixel[0]] } else { [pixel[0], pixel[1], pixel[2]] });
            }
        }
        Shot { width: width as usize, height: height as usize, rgb }
    }

    fn note(&mut self, passed: bool, text: String) {
        println!("{} {text}", if passed { "PASS" } else { "FAIL" });
        self.failed |= !passed;
    }

    fn expect(&mut self, name: &str, wanted: &[&str]) {
        let mut wrong = Vec::new();
        for attempt in 0..20 {
            let shot = self.shot();
            let cursor = shot.cursor();
            wrong = wanted.iter().filter_map(|want| {
                let (key, value) = want.split_once('=').unwrap();
                let (seen, bar) = match key {
                    "cursor" => {
                        let fits = match value {
                            "hidden" => cursor.is_none(),
                            place => cursor.is_some_and(|(x, _)| x.abs_diff(place.parse().unwrap()) < 24),
                        };
                        return (!fits).then(|| format!("{want}, seen {cursor:?}"));
                    }
                    "turn" => ((shot.bar([255, 0, 0]) - 40) * 10, 10),
                    "tilt" => (shot.bar([0, 255, 0]) - 140, 1),
                    "taps" => ((shot.bar([0, 0, 255]) - 40) / 20, 0),
                    "locked" => (i32::from(shot.bar([255, 0, 255]) > 150), 0),
                    _ => panic!("unknown check {want}"),
                };
                (seen.abs_diff(value.parse().unwrap()) > bar).then(|| format!("{want}, seen {seen}"))
            }).collect::<Vec<_>>();
            if wrong.is_empty() || attempt == 19 {
                shot.save(&format!("{name}.png"));
                break;
            }
            sleep(Duration::from_millis(100));
        }
        let text = if wrong.is_empty() { wanted.join(" ") } else { wrong.join("; ") };
        self.note(wrong.is_empty(), format!("{name}: {text}"));
    }

    fn watch_the_cursor(&mut self) {
        self.button(0x110, ButtonState::Pressed);
        let seen: Vec<bool> = (0..60).map(|_| self.shot().cursor().is_some()).collect();
        self.button(0x110, ButtonState::Released);
        let line: String = seen.iter().map(|seen| if *seen { 'c' } else { '.' }).collect();
        let hides = seen.iter().position(|seen| !seen);
        self.note(hides.is_some_and(|at| seen[at..].iter().all(|seen| !seen)), format!("the cursor goes and does not flash: {line}"));
    }
}

fn main() {
    let connection = Connection::connect_to_env().unwrap();
    let (globals, queue) = registry_queue_init::<State>(&connection).unwrap();
    let handle = queue.handle();
    let mice: ZwlrVirtualPointerManagerV1 = globals.bind(&handle, 1..=1, ()).unwrap();
    let mut driver = Driver {
        mouse: mice.create_virtual_pointer(None, &handle, ()),
        copier: globals.bind(&handle, 1..=1, ()).unwrap(),
        output: globals.bind(&handle, 1..=1, ()).unwrap(),
        shm: globals.bind(&handle, 1..=1, ()).unwrap(),
        queue,
        failed: false,
    };
    let (seat, keyboards): (WlSeat, ZwpVirtualKeyboardManagerV1) = (globals.bind(&handle, 1..=1, ()).unwrap(), globals.bind(&handle, 1..=1, ()).unwrap());
    let _keyboard = keyboards.create_virtual_keyboard(&seat, &handle, ());
    driver.sync();
    sleep(Duration::from_millis(500));
    for step in env::args().skip(1) {
        let parts: Vec<&str> = step.split(',').collect();
        let number = |i: usize| parts[i].parse::<f64>().unwrap();
        match parts[0] {
            "at" => {
                driver.mouse.motion_absolute(0, number(1) as u32, number(2) as u32, 1280, 720);
                driver.frame();
            }
            "push" => {
                driver.mouse.motion(0, number(1), number(2));
                driver.frame();
            }
            "left" | "right" => {
                let code = if parts[0] == "left" { 0x110 } else { 0x111 };
                driver.button(code, ButtonState::Pressed);
                sleep(Duration::from_millis(60));
                driver.button(code, ButtonState::Released);
            }
            "lock" => driver.watch_the_cursor(),
            "expect" => driver.expect(parts[1], &parts[2..]),
            "run" => _ = Command::new("sh").args(["-c", parts[1]]).status(),
            "wait" => sleep(Duration::from_millis(number(1) as u64)),
            _ => panic!("unknown step {step}"),
        }
        sleep(Duration::from_millis(40));
    }
    println!("{}", if driver.failed { "RESULT: FAIL" } else { "RESULT: PASS" });
    exit(driver.failed.into());
}
