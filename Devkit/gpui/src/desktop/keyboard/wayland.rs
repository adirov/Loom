use super::Changes;
use std::{fs::File, os::unix::fs::FileExt, thread};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    protocol::{
        wl_keyboard::{self, KeymapFormat, WlKeyboard},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, Capability, WlSeat},
    },
};

const SIZE_LIMIT: u32 = 4 << 20;
const GROUP_LIMIT: usize = 32;

struct State {
    seat: Option<(u32, WlSeat)>,
    keyboard: Option<WlKeyboard>,
    changes: Changes,
}

fn names(keymap: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in keymap.lines() {
        let Some((group, name)) = line.trim().strip_prefix("name[").and_then(|line| line.split_once("]=")) else { continue };
        let index = group.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0);
        if (1..=GROUP_LIMIT).contains(&index) {
            names.resize(names.len().max(index), String::new());
            names[index - 1] = name.trim().trim_end_matches(';').trim_matches('"').into();
        }
    }
    names
}

fn read(file: &File, size: u32) -> Option<String> {
    let mut bytes = vec![0; size.min(SIZE_LIMIT) as usize];
    file.read_exact_at(&mut bytes, 0).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl State {
    fn release(&mut self) {
        if let Some(keyboard) = self.keyboard.take().filter(|keyboard| keyboard.version() >= wl_keyboard::REQ_RELEASE_SINCE) {
            keyboard.release();
        }
    }
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name && state.seat.is_none() => {
                state.seat = Some((name, registry.bind(name, version.min(wl_seat::REQ_RELEASE_SINCE), queue, ())));
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((_, seat)) = state.seat.take_if(|(id, _)| *id == name) {
                    state.release();
                    if seat.version() >= wl_seat::REQ_RELEASE_SINCE {
                        seat.release();
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, _: &(), _: &Connection, queue: &QueueHandle<Self>) {
        if state.seat.as_ref().map(|(_, current)| current) != Some(seat) {
            return;
        }
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event else { return };
        if !capabilities.contains(Capability::Keyboard) {
            state.release();
        } else if state.keyboard.is_none() {
            state.keyboard = Some(seat.get_keyboard(queue, ()));
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(state: &mut Self, keyboard: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if state.keyboard.as_ref() != Some(keyboard) {
            return;
        }
        if let wl_keyboard::Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size } = event
            && let Some(keymap) = read(&fd.into(), size)
        {
            state.changes.publish(names(&keymap));
        }
    }
}

pub fn connect(changes: Changes) -> Option<()> {
    let connection = Connection::connect_to_env().ok()?;
    let mut queue = connection.new_event_queue();
    connection.display().get_registry(&queue.handle(), ());
    let mut state = State { seat: None, keyboard: None, changes };
    for _ in 0..3 {
        queue.roundtrip(&mut state).ok()?;
    }
    thread::Builder::new()
        .name("loom-keyboard".into())
        .spawn(move || while queue.blocking_dispatch(&mut state).is_ok() {})
        .ok()?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::{
        Capability, Changes, Connection, Dispatch, KeymapFormat, Proxy, State, WEnum, WlKeyboard, WlRegistry, WlSeat, names, wl_keyboard, wl_registry, wl_seat,
    };
    use crate::desktop::wayland_queue::fake::{Request, receive};
    use futures::channel::mpsc;
    use std::{
        fs::{self, OpenOptions},
        io::Write,
        os::{fd::OwnedFd, unix::net::UnixStream},
        time::Duration,
    };

    fn keymap_fd(tag: u32, group: &str) -> (OwnedFd, u32) {
        let content = format!("xkb_symbols \"(unnamed)\" {{\n\tname[Group1]=\"{group}\";\n}};\n");
        let path = std::env::temp_dir().join(format!("loom-keyboard-test-{}-{tag}", std::process::id()));
        let mut file = OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
        let _ = fs::remove_file(&path);
        file.write_all(content.as_bytes()).unwrap();
        (file.into(), content.len() as u32)
    }

    #[test]
    fn only_the_names_of_groups_are_read() {
        let keymap = "xkb_types {\n\t\tlevel_name[1]= \"Any\";\n};\nxkb_symbols \"(unnamed)\" {\n\tname[Group1]=\"English (US)\";\n\tname[Group3]=\"Russian (phonetic, Windows)\";\n";
        assert_eq!(names(keymap), ["English (US)", "", "Russian (phonetic, Windows)"]);
        assert_eq!(names("name[2]=\"German\";"), ["", "German"]);
        assert!(names("name[Group0]=\"a\";\nname[Group99]=\"b\";\nname[Group]=\"c\";").is_empty());
    }

    #[test]
    fn seat_and_keyboard_release_ignore_stale_and_rebind() {
        let (client, mut server) = UnixStream::pair().unwrap();
        server.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue();
        let handle = queue.handle();
        let registry = connection.display().get_registry(&handle, ());
        let (sender, mut received) = mpsc::unbounded();
        let mut state = State { seat: None, keyboard: None, changes: Changes(sender) };
        super::super::keyboard().names.clear();
        let drain = |server: &mut UnixStream| -> Vec<Request> {
            let _ = connection.flush();
            std::iter::from_fn(|| receive(server)).collect()
        };
        let registry_event = |state: &mut State, event| {
            <State as Dispatch<WlRegistry, ()>>::event(state, &registry, event, &(), &connection, &handle);
        };
        let seat_event = |state: &mut State, seat: &WlSeat, capabilities| {
            <State as Dispatch<WlSeat, ()>>::event(
                state,
                seat,
                wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) },
                &(),
                &connection,
                &handle,
            );
        };
        let keyboard_event = |state: &mut State, keyboard: &WlKeyboard, tag: u32, group: &str| {
            let (fd, size) = keymap_fd(tag, group);
            <State as Dispatch<WlKeyboard, ()>>::event(
                state,
                keyboard,
                wl_keyboard::Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size },
                &(),
                &connection,
                &handle,
            );
        };
        let sent_pos = |requests: &[Request], object: u32, opcode: u16| -> Option<usize> {
            requests.iter().position(|(target, op, _)| *target == object && *op == opcode)
        };
        let bound_version = |requests: &[Request], target: u32| -> Option<u32> {
            requests.iter().find_map(|(object, opcode, args)| {
                if *object != registry.id().protocol_id() || *opcode != wl_registry::REQ_BIND_OPCODE {
                    return None;
                }
                let name = *args.first()?;
                let len = usize::try_from(*args.get(1)?).ok()?;
                let version = *args.get(2 + len.div_ceil(4))?;
                (name == target).then_some(version)
            })
        };

        registry_event(&mut state, wl_registry::Event::Global { name: 1, interface: "wl_seat".into(), version: 7 });
        let first_seat = state.seat.as_ref().unwrap().1.clone();
        let after_bind_v7 = drain(&mut server);
        assert_eq!(bound_version(&after_bind_v7, 1), Some(wl_seat::REQ_RELEASE_SINCE));
        assert_eq!(first_seat.version(), wl_seat::REQ_RELEASE_SINCE);

        registry_event(&mut state, wl_registry::Event::Global { name: 10, interface: "wl_seat".into(), version: 5 });
        let after_dup = drain(&mut server);
        assert_eq!(state.seat.as_ref().map(|(id, _)| *id), Some(1));
        assert_eq!(bound_version(&after_dup, 10), None);
        assert!(first_seat.is_alive());

        seat_event(&mut state, &first_seat, Capability::Keyboard);
        let first_keyboard = state.keyboard.as_ref().unwrap().clone();
        let after_get_kb1 = drain(&mut server);
        assert!(sent_pos(&after_get_kb1, first_seat.id().protocol_id(), wl_seat::REQ_GET_KEYBOARD_OPCODE).is_some());

        keyboard_event(&mut state, &first_keyboard, 1, "English (US)");
        assert_eq!(super::super::keyboard().names, ["English (US)"]);
        assert!(received.try_recv().is_ok());

        registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 99 });
        assert_eq!(state.seat.as_ref().map(|(id, _)| *id), Some(1));
        assert!(first_seat.is_alive());
        assert!(first_keyboard.is_alive());

        registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 1 });
        let after_remove_v5 = drain(&mut server);
        assert!(state.seat.is_none());
        assert!(state.keyboard.is_none());
        assert!(!first_keyboard.is_alive());
        assert!(!first_seat.is_alive());
        let kb_release_pos = sent_pos(&after_remove_v5, first_keyboard.id().protocol_id(), wl_keyboard::REQ_RELEASE_OPCODE).unwrap();
        let seat_release_pos = sent_pos(&after_remove_v5, first_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE).unwrap();
        assert!(kb_release_pos < seat_release_pos);

        keyboard_event(&mut state, &first_keyboard, 2, "French");
        assert_eq!(super::super::keyboard().names, ["English (US)"]);

        registry_event(&mut state, wl_registry::Event::Global { name: 2, interface: "wl_seat".into(), version: 4 });
        let second_seat = state.seat.as_ref().unwrap().1.clone();
        let after_bind_v4 = drain(&mut server);
        assert_eq!(bound_version(&after_bind_v4, 2), Some(4));
        assert_eq!(second_seat.version(), 4);

        seat_event(&mut state, &first_seat, Capability::Keyboard);
        let after_stale_cap = drain(&mut server);
        assert!(state.keyboard.is_none());
        assert!(sent_pos(&after_stale_cap, first_seat.id().protocol_id(), wl_seat::REQ_GET_KEYBOARD_OPCODE).is_none());

        seat_event(&mut state, &second_seat, Capability::Keyboard);
        let second_keyboard = state.keyboard.as_ref().unwrap().clone();
        assert_eq!(second_keyboard.version(), 4);

        seat_event(&mut state, &first_seat, Capability::empty());
        assert_eq!(state.keyboard.as_ref(), Some(&second_keyboard));
        assert!(second_keyboard.is_alive());

        keyboard_event(&mut state, &first_keyboard, 3, "Spanish");
        assert_eq!(super::super::keyboard().names, ["English (US)"]);

        keyboard_event(&mut state, &second_keyboard, 4, "German");
        assert_eq!(super::super::keyboard().names, ["German"]);

        registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 1 });
        assert_eq!(state.seat.as_ref().map(|(id, _)| *id), Some(2));
        assert!(second_seat.is_alive());
        assert!(second_keyboard.is_alive());

        registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 2 });
        let after_remove_v4 = drain(&mut server);
        assert!(state.seat.is_none());
        assert!(state.keyboard.is_none());
        assert!(!second_keyboard.is_alive());
        assert!(sent_pos(&after_remove_v4, second_keyboard.id().protocol_id(), wl_keyboard::REQ_RELEASE_OPCODE).is_some());
        assert!(sent_pos(&after_remove_v4, second_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE).is_none());

        registry_event(&mut state, wl_registry::Event::Global { name: 3, interface: "wl_seat".into(), version: 2 });
        let third_seat = state.seat.as_ref().unwrap().1.clone();
        seat_event(&mut state, &third_seat, Capability::Keyboard);
        let third_keyboard = state.keyboard.as_ref().unwrap().clone();
        assert_eq!(third_keyboard.version(), 2);

        registry_event(&mut state, wl_registry::Event::GlobalRemove { name: 3 });
        let after_remove_v2 = drain(&mut server);
        assert!(state.seat.is_none());
        assert!(state.keyboard.is_none());
        assert!(sent_pos(&after_remove_v2, third_keyboard.id().protocol_id(), wl_keyboard::REQ_RELEASE_OPCODE).is_none());
        assert!(sent_pos(&after_remove_v2, third_seat.id().protocol_id(), wl_seat::REQ_RELEASE_OPCODE).is_none());
    }
}
