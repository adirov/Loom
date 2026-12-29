use serde_json::Value;
use std::{
    io::{self, Read, Write},
    os::{fd::AsFd, unix::net::UnixStream},
    sync::{Arc, Mutex, PoisonError},
};

pub const TEXT: u8 = 1;
pub const PIXELS: u8 = 2;
const MAX: usize = 64 << 20;

#[derive(Clone)]
pub struct Host(Arc<Mutex<UnixStream>>);

pub fn connect() -> io::Result<(Host, UnixStream)> {
    let stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    stream.peer_addr()?;
    Ok((Host(Arc::new(Mutex::new(stream.try_clone()?))), stream))
}

fn frame_length(lengths: impl IntoIterator<Item = usize>) -> Option<u32> {
    lengths.into_iter().try_fold(0usize, usize::checked_add).and_then(|length| u32::try_from(length).ok())
}

fn write_frame(stream: &mut impl Write, kind: u8, parts: &[&[u8]]) -> io::Result<()> {
    let length = frame_length(parts.iter().map(|part| part.len())).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
    stream.write_all(&length.to_le_bytes()).and_then(|()| stream.write_all(&[kind])).and_then(|()| parts.iter().try_for_each(|part| stream.write_all(part)))
}

impl Host {
    fn write(&self, kind: u8, parts: &[&[u8]]) {
        let mut stream = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if write_frame(&mut *stream, kind, parts).is_err() {
            std::process::exit(0);
        }
    }

    pub fn tell(&self, event: &Value) {
        self.write(TEXT, &[event.to_string().as_bytes()]);
    }

    pub fn show(&self, head: [u32; 7], pixels: &[u8]) {
        let head: Vec<u8> = head.iter().flat_map(|number| number.to_le_bytes()).collect();
        self.write(PIXELS, &[&head, pixels]);
    }
}

pub fn read(stream: &mut impl Read) -> io::Result<Value> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut text = vec![0; length];
    stream.read_exact(&mut text)?;
    Ok(serde_json::from_slice(&text)?)
}

#[cfg(test)]
mod tests {
    use super::{PIXELS, TEXT, frame_length, write_frame};
    use std::io::Cursor;

    #[test]
    fn frame_length_empty_and_normal_parts() {
        assert_eq!(frame_length([]), Some(0));
        assert_eq!(frame_length([28, 16]), Some(44));
    }

    #[test]
    fn frame_length_allows_frames_above_64_mib_up_to_512_mib() {
        assert_eq!(frame_length([(64 << 20) + 1]), Some((64 << 20) + 1));
        assert_eq!(frame_length([28, 8192 * 8192 * 4]), Some(28 + 8192 * 8192 * 4));
        assert_eq!(frame_length([1 << 29]), Some(1 << 29));
    }

    #[test]
    fn frame_length_accepts_u32_max_boundary() {
        assert_eq!(frame_length([u32::MAX as usize]), Some(u32::MAX));
    }

    #[test]
    fn frame_length_rejects_u32_and_usize_overflow() {
        assert_eq!(frame_length([u32::MAX as usize, 1]), None);
        assert_eq!(frame_length([usize::MAX, 1]), None);
        assert_eq!(frame_length([usize::MAX / 2 + 1, usize::MAX / 2 + 1]), None);
    }

    #[test]
    fn write_frame_encodes_little_endian_length_kind_and_parts() {
        let mut out = Cursor::new(Vec::new());
        write_frame(&mut out, PIXELS, &[&[1, 2, 3], &[4, 5]]).unwrap();
        assert_eq!(out.into_inner(), vec![5, 0, 0, 0, PIXELS, 1, 2, 3, 4, 5]);

        let mut empty = Cursor::new(Vec::new());
        write_frame(&mut empty, TEXT, &[]).unwrap();
        assert_eq!(empty.into_inner(), vec![0, 0, 0, 0, TEXT]);
    }
}
