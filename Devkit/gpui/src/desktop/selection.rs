use std::sync::Arc;
use x11rb::{
    NONE,
    connection::{Connection as _, RequestConnection as _},
    errors::{ReplyError, ReplyOrIdError},
    protocol::xproto::{
        Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask, GetPropertyReply, PropMode,
        PropertyNotifyEvent, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

pub const CHUNK: usize = 1 << 18;
const PAIR_LIMIT: u32 = 256;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        ATOM_PAIR,
        INCR,
        MULTIPLE,
        TARGETS,
        TIMESTAMP,
    }
}

pub struct Owned {
    pub contents: Vec<(Atom, Arc<[u8]>)>,
    pub time: u32,
}

struct Transfer {
    requestor: Window,
    property: Atom,
    target: Atom,
    data: Arc<[u8]>,
    sent: usize,
}

pub struct Answers {
    atoms: Atoms,
    transfers: Vec<Transfer>,
}

pub fn connect() -> Option<(RustConnection, Window)> {
    let (connection, index) = RustConnection::connect(None).ok()?;
    let root = connection.setup().roots.get(index)?.root;
    let window = hidden_window(&connection, root).ok()?;
    Some((connection, window))
}

fn hidden_window(connection: &RustConnection, root: Window) -> Result<Window, ReplyOrIdError> {
    let window = connection.generate_id()?;
    let events = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
    connection.create_window(0, window, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &events)?.check()?;
    Ok(window)
}

fn request_property(target: Atom, property: Atom, multiple: Atom) -> Option<Atom> {
    if property == NONE { (target != multiple).then_some(target) } else { Some(property) }
}

fn atom_pairs(list: &GetPropertyReply, pair: Atom) -> Option<Vec<u32>> {
    if list.bytes_after != 0 || list.type_ != pair || list.format != 32 || !list.value_len.is_multiple_of(2) || !list.value.len().is_multiple_of(8) {
        return None;
    }
    let pairs: Vec<u32> = list.value32()?.collect();
    (u32::try_from(pairs.len()).ok() == Some(list.value_len)).then_some(pairs)
}

impl Answers {
    pub fn new(connection: &RustConnection) -> Option<Self> {
        Some(Self { atoms: Atoms::new(connection).ok()?.reply().ok()?, transfers: Vec::new() })
    }

    fn convert(&mut self, connection: &RustConnection, own: &Owned, [requestor, target, property]: [u32; 3]) -> Result<bool, ReplyError> {
        let atoms = &self.atoms;
        if target == atoms.TARGETS {
            let known = [atoms.TARGETS, atoms.TIMESTAMP, atoms.MULTIPLE].into_iter();
            let targets: Vec<_> = known.chain(own.contents.iter().map(|(target, _)| *target)).collect();
            connection.change_property32(PropMode::REPLACE, requestor, property, AtomEnum::ATOM, &targets)?.check()?;
        } else if target == atoms.TIMESTAMP {
            connection.change_property32(PropMode::REPLACE, requestor, property, AtomEnum::INTEGER, &[own.time])?.check()?;
        } else {
            let Some((_, data)) = own.contents.iter().find(|(offered, _)| *offered == target) else { return Ok(false) };
            if data.len() <= CHUNK.min(connection.maximum_request_bytes() / 2) {
                connection.change_property8(PropMode::REPLACE, requestor, property, target, data)?.check()?;
            } else {
                let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY);
                connection.change_window_attributes(requestor, &events)?.check()?;
                let size = data.len().try_into().unwrap_or(u32::MAX);
                connection.change_property32(PropMode::REPLACE, requestor, property, atoms.INCR, &[size])?.check()?;
                self.transfers.retain(|transfer| (transfer.requestor, transfer.property) != (requestor, property));
                self.transfers.push(Transfer { requestor, property, target, data: Arc::clone(data), sent: 0 });
            }
        }
        Ok(true)
    }

    fn convert_all(&mut self, connection: &RustConnection, own: &Owned, requestor: Window, property: Atom) -> Result<bool, ReplyError> {
        let pair = self.atoms.ATOM_PAIR;
        let list = connection.get_property(false, requestor, property, pair, 0, PAIR_LIMIT * 2)?.reply()?;
        let Some(mut pairs) = atom_pairs(&list, pair) else { return Ok(false) };
        for [target, destination] in pairs.as_chunks_mut::<2>().0 {
            if *target == self.atoms.MULTIPLE
                || *destination == NONE
                || *destination == property
                || !self.convert(connection, own, [requestor, *target, *destination])?
            {
                *destination = NONE;
            }
        }
        connection.change_property32(PropMode::REPLACE, requestor, property, pair, &pairs)?.check()?;
        Ok(true)
    }

    pub fn answer(&mut self, connection: &RustConnection, own: Option<&Owned>, event: &SelectionRequestEvent) -> Result<(), ReplyError> {
        let property = request_property(event.target, event.property, self.atoms.MULTIPLE);
        let converted = match (own, property) {
            (Some(own), Some(property)) if event.target == self.atoms.MULTIPLE => self.convert_all(connection, own, event.requestor, property),
            (Some(own), Some(property)) => self.convert(connection, own, [event.requestor, event.target, property]),
            _ => Ok(false),
        };
        let reply = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: event.time,
            requestor: event.requestor,
            selection: event.selection,
            target: event.target,
            property: property.filter(|_| converted.unwrap_or(false)).unwrap_or(NONE),
        };
        connection.send_event(false, event.requestor, EventMask::NO_EVENT, reply)?.check()
    }

    pub fn proceed(&mut self, connection: &RustConnection, event: &PropertyNotifyEvent) -> Result<(), ReplyError> {
        let waiting = |transfer: &Transfer| (transfer.requestor, transfer.property) == (event.window, event.atom);
        let Some(index) = self.transfers.iter().position(waiting) else { return Ok(()) };
        let transfer = &mut self.transfers[index];
        let end = transfer.data.len().min(transfer.sent + CHUNK.min(connection.maximum_request_bytes() / 2));
        let chunk = &transfer.data[transfer.sent..end];
        let written = connection.change_property8(PropMode::REPLACE, event.window, event.atom, transfer.target, chunk)?.check();
        let finished = chunk.is_empty() || written.is_err();
        transfer.sent = end;
        if finished {
            self.transfers.swap_remove(index);
        }
        written
    }

    pub fn are_sent(&self) -> bool {
        self.transfers.is_empty()
    }

    pub fn forget(&mut self, requestor: Window) {
        self.transfers.retain(|transfer| transfer.requestor != requestor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read as _, Write as _},
        os::unix::net::UnixStream,
        thread,
    };
    use x11rb::rust_connection::DefaultStream;

    const PAIR: Atom = 10;
    const MULTIPLE: Atom = 11;
    const TARGET: Atom = 12;
    const PROPERTY: Atom = 13;
    const OTHER_PROPERTY: Atom = 14;
    const REQUESTOR: Window = 7;

    struct FakeReply {
        writes: Vec<(Atom, Atom, u8, Vec<u8>)>,
        notified_property: Option<Atom>,
    }

    fn setup_reply() -> [u8; 80] {
        let mut reply = [0u8; 80];
        reply[0] = 1;
        reply[2..4].copy_from_slice(&11u16.to_ne_bytes());
        reply[6..8].copy_from_slice(&18u16.to_ne_bytes());
        reply[12..16].copy_from_slice(&0x0010_0000u32.to_ne_bytes());
        reply[16..20].copy_from_slice(&0x000f_ffffu32.to_ne_bytes());
        reply[26..28].copy_from_slice(&u16::MAX.to_ne_bytes());
        reply[28] = 1;
        reply[32] = 32;
        reply[33] = 32;
        reply[34] = 8;
        reply[35] = 255;
        reply[40..44].copy_from_slice(&1u32.to_ne_bytes());
        reply[60..62].copy_from_slice(&1u16.to_ne_bytes());
        reply[62..64].copy_from_slice(&1u16.to_ne_bytes());
        reply[64..66].copy_from_slice(&1u16.to_ne_bytes());
        reply[66..68].copy_from_slice(&1u16.to_ne_bytes());
        reply[68..70].copy_from_slice(&1u16.to_ne_bytes());
        reply[70..72].copy_from_slice(&1u16.to_ne_bytes());
        reply[78] = 24;
        reply
    }

    fn read_atoms(bytes: &[u8]) -> Vec<u32> {
        bytes.chunks_exact(4).map(|chunk| u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])).collect()
    }

    fn run_multiple(initial_pairs: Vec<u32>, payload: Vec<u8>) -> (FakeReply, bool) {
        let (client_sock, mut server_sock) = UnixStream::pair().unwrap();
        let server = thread::spawn(move || {
            let mut setup_req = [0u8; 12];
            server_sock.read_exact(&mut setup_req).unwrap();
            let auth_name = usize::from(u16::from_ne_bytes([setup_req[6], setup_req[7]]));
            let auth_data = usize::from(u16::from_ne_bytes([setup_req[8], setup_req[9]]));
            let padded = |len: usize| (len + 3) & !3;
            let mut skip = vec![0u8; padded(auth_name) + padded(auth_data)];
            server_sock.read_exact(&mut skip).unwrap();
            server_sock.write_all(&setup_reply()).unwrap();

            let mut seq = 0u16;
            let mut writes = Vec::new();
            let mut notified_property = None;
            let mut header = [0u8; 4];
            while server_sock.read_exact(&mut header).is_ok() {
                let opcode = header[0];
                let words = usize::from(u16::from_ne_bytes([header[2], header[3]]));
                let mut body = vec![0u8; words * 4 - 4];
                server_sock.read_exact(&mut body).unwrap();
                seq = seq.wrapping_add(1);
                match opcode {
                    20 => {
                        let bytes: Vec<u8> = initial_pairs.iter().flat_map(|atom| atom.to_ne_bytes()).collect();
                        let len_words = u32::try_from(bytes.len() / 4).unwrap();
                        let mut reply = [0u8; 32];
                        reply[0] = 1;
                        reply[1] = 32;
                        reply[2..4].copy_from_slice(&seq.to_ne_bytes());
                        reply[4..8].copy_from_slice(&len_words.to_ne_bytes());
                        reply[8..12].copy_from_slice(&PAIR.to_ne_bytes());
                        reply[16..20].copy_from_slice(&u32::try_from(initial_pairs.len()).unwrap().to_ne_bytes());
                        server_sock.write_all(&reply).unwrap();
                        server_sock.write_all(&bytes).unwrap();
                    }
                    18 => {
                        let property = u32::from_ne_bytes(body[4..8].try_into().unwrap());
                        let type_ = u32::from_ne_bytes(body[8..12].try_into().unwrap());
                        let format = body[12];
                        let data_len = usize::try_from(u32::from_ne_bytes(body[16..20].try_into().unwrap())).unwrap();
                        let byte_len = data_len * usize::from(format / 8);
                        let data = body[20..20 + byte_len].to_vec();
                        writes.push((property, type_, format, data));
                    }
                    25 => {
                        notified_property = Some(u32::from_ne_bytes(body[28..32].try_into().unwrap()));
                    }
                    43 | 98 => {
                        let mut reply = [0u8; 32];
                        reply[0] = 1;
                        reply[2..4].copy_from_slice(&seq.to_ne_bytes());
                        server_sock.write_all(&reply).unwrap();
                    }
                    _ => {}
                }
            }
            FakeReply { writes, notified_property }
        });

        let (stream, _) = DefaultStream::from_unix_stream(client_sock).unwrap();
        let connection = RustConnection::connect_to_stream(stream, 0).unwrap();
        let mut answers = Answers {
            atoms: Atoms { ATOM_PAIR: PAIR, INCR: 15, MULTIPLE, TARGETS: 16, TIMESTAMP: 17 },
            transfers: Vec::new(),
        };
        let own = Owned { contents: vec![(TARGET, Arc::from(payload))], time: 1 };
        let event = SelectionRequestEvent {
            response_type: 30,
            sequence: 0,
            time: 1,
            owner: 2,
            requestor: REQUESTOR,
            selection: 3,
            target: MULTIPLE,
            property: PROPERTY,
        };
        answers.answer(&connection, Some(&own), &event).unwrap();
        let all_sent = answers.are_sent();
        drop(connection);
        (server.join().unwrap(), all_sent)
    }

    fn reply(type_: Atom, format: u8, value_len: u32, atoms: &[u32]) -> GetPropertyReply {
        let value = atoms.iter().flat_map(|atom| atom.to_ne_bytes()).collect();
        GetPropertyReply { format, sequence: 0, length: 0, type_, bytes_after: 0, value_len, value }
    }

    #[test]
    fn multiple_with_none_property_is_rejected() {
        assert_eq!(request_property(MULTIPLE, NONE, MULTIPLE), None);
    }

    #[test]
    fn non_multiple_with_none_property_defaults_to_target() {
        assert_eq!(request_property(TARGET, NONE, MULTIPLE), Some(TARGET));
    }

    #[test]
    fn explicit_property_is_preserved_for_multiple_and_regular_targets() {
        assert_eq!(request_property(MULTIPLE, PROPERTY, MULTIPLE), Some(PROPERTY));
        assert_eq!(request_property(TARGET, PROPERTY, MULTIPLE), Some(PROPERTY));
    }

    #[test]
    fn atom_pairs_rejects_wrong_type_wrong_format_and_odd_or_mismatched_length() {
        assert_eq!(atom_pairs(&reply(NONE, 0, 0, &[]), PAIR), None);
        assert_eq!(atom_pairs(&reply(Atom::from(AtomEnum::ATOM), 32, 0, &[]), PAIR), None);
        assert_eq!(atom_pairs(&reply(PAIR, 16, 2, &[TARGET, PROPERTY]), PAIR), None);
        assert_eq!(atom_pairs(&reply(PAIR, 32, 3, &[TARGET, PROPERTY, TARGET]), PAIR), None);
        assert_eq!(atom_pairs(&reply(PAIR, 32, 2, &[TARGET]), PAIR), None);
        let partial = GetPropertyReply {
            format: 32,
            sequence: 0,
            length: 0,
            type_: PAIR,
            bytes_after: 0,
            value_len: 2,
            value: vec![0; 6],
        };
        assert_eq!(atom_pairs(&partial, PAIR), None);
    }

    #[test]
    fn atom_pairs_rejects_a_truncated_property_even_at_a_pair_boundary() {
        let mut list = reply(PAIR, 32, 2, &[TARGET, PROPERTY]);
        list.bytes_after = 8;
        assert_eq!(atom_pairs(&list, PAIR), None);
    }

    #[test]
    fn atom_pairs_accepts_empty_and_even_pairs() {
        assert_eq!(atom_pairs(&reply(PAIR, 32, 0, &[]), PAIR), Some(vec![]));
        assert_eq!(atom_pairs(&reply(PAIR, 32, 4, &[TARGET, PROPERTY, TARGET, NONE]), PAIR), Some(vec![TARGET, PROPERTY, TARGET, NONE]));
    }

    #[test]
    fn multiple_rejects_destination_equal_to_container_property() {
        let (result, all_sent) = run_multiple(vec![TARGET, PROPERTY, TARGET, OTHER_PROPERTY], b"hello".to_vec());
        assert!(all_sent);
        assert_eq!(result.notified_property, Some(PROPERTY));
        assert!(!result.writes.iter().any(|(prop, type_, _, _)| *prop == PROPERTY && *type_ == TARGET));
        assert!(result.writes.iter().any(|(prop, type_, _, data)| *prop == OTHER_PROPERTY && *type_ == TARGET && data == b"hello"));
        let final_write = result.writes.last().unwrap();
        assert_eq!((final_write.0, final_write.1, final_write.2), (PROPERTY, PAIR, 32));
        assert_eq!(read_atoms(&final_write.3), vec![TARGET, NONE, TARGET, OTHER_PROPERTY]);
    }

    #[test]
    fn multiple_container_property_alias_does_not_leave_incr_transfer() {
        let (result, all_sent) = run_multiple(vec![TARGET, PROPERTY], vec![b'x'; CHUNK + 1]);
        assert!(all_sent);
        assert_eq!(result.notified_property, Some(PROPERTY));
        let final_write = result.writes.last().unwrap();
        assert_eq!((final_write.0, final_write.1, final_write.2), (PROPERTY, PAIR, 32));
        assert_eq!(read_atoms(&final_write.3), vec![TARGET, NONE]);
    }
}
