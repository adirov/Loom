use super::Changes;
use std::thread;
use x11rb::{
    NONE,
    connection::Connection as _,
    errors::ReplyError,
    protocol::{
        Event,
        xkb::{ConnectionExt as _, EventType, ID, MapPart, NameDetail, SelectEventsAux},
        xproto::{Atom, ConnectionExt as _},
    },
    rust_connection::RustConnection,
};

fn resolve_group_names<E>(groups: &[Atom], mut lookup: impl FnMut(Atom) -> Result<Vec<u8>, E>) -> Result<Vec<String>, E> {
    groups
        .iter()
        .copied()
        .map(|atom| {
            if atom == NONE {
                Ok(String::new())
            } else {
                lookup(atom).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            }
        })
        .collect()
}

fn names(connection: &RustConnection) -> Result<Vec<String>, ReplyError> {
    let groups = connection.xkb_get_names(ID::USE_CORE_KBD.into(), NameDetail::GROUP_NAMES)?.reply()?.value_list.groups;
    resolve_group_names(&groups.unwrap_or_default(), |atom| Ok(connection.get_atom_name(atom)?.reply()?.name))
}

fn follow(connection: &RustConnection) -> Result<(), ReplyError> {
    let events = EventType::NEW_KEYBOARD_NOTIFY | EventType::NAMES_NOTIFY;
    let nothing = MapPart::from(0u16);
    connection.xkb_select_events(ID::USE_CORE_KBD.into(), EventType::from(0u16), events, nothing, nothing, &SelectEventsAux::new())?.check()
}

pub fn connect(changes: Changes) -> Option<()> {
    let (connection, _) = RustConnection::connect(None).ok()?;
    connection.xkb_use_extension(1, 0).ok()?.reply().ok().filter(|reply| reply.supported)?;
    follow(&connection).ok()?;
    changes.publish(names(&connection).ok()?);
    let listen = move || {
        while let Ok(event) = connection.wait_for_event() {
            if let (Event::XkbNewKeyboardNotify(_) | Event::XkbNamesNotify(_), Ok(names)) = (event, names(&connection)) {
                changes.publish(names);
            }
        }
    };
    thread::Builder::new().name("loom-keyboard".into()).spawn(listen).ok()?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::resolve_group_names;
    use x11rb::{NONE, protocol::xproto::Atom};

    #[test]
    fn none_group_maps_to_empty_name_without_lookup() {
        const EN: Atom = 10;
        const RU: Atom = 20;
        let mut requested = Vec::new();
        let names = resolve_group_names(&[EN, NONE, RU], |atom| {
            assert_ne!(atom, NONE, "lookup must not be called for x11rb::NONE");
            requested.push(atom);
            match atom {
                EN => Ok(b"English (US)".to_vec()),
                RU => Ok(b"Russian".to_vec()),
                _ => Err("unexpected atom"),
            }
        });
        assert_eq!(names, Ok(vec!["English (US)".into(), String::new(), "Russian".into()]));
        assert_eq!(requested, vec![EN, RU]);
    }

    #[test]
    fn empty_groups_return_empty_names() {
        let names = resolve_group_names(&[], |_| Err::<Vec<u8>, _>("lookup must not be called"));
        assert_eq!(names, Ok(Vec::new()));
    }

    #[test]
    fn lookup_error_for_nonzero_atom_propagates() {
        let names = resolve_group_names(&[NONE, 42], |atom| {
            assert_ne!(atom, NONE);
            Err("bad atom")
        });
        assert_eq!(names, Err("bad atom"));
    }
}
