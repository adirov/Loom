#![forbid(unsafe_code)]

mod base64;
mod checksum;
mod copy;
pub mod document;
mod inflate;
mod png;
pub use png::encode as encode_png;
pub mod json;
pub mod sha256;
mod xxhash64;
mod zstandard;

pub use base64::{decode as decode_base64, decode_into as decode_base64_into};
pub use checksum::{adler32, crc32};
pub use inflate::{
    InflateBounds, InflateScratch, InflateStatus, Inflated, ROOM, raw as inflate_raw,
    raw_bounded as inflate_raw_bounded, raw_bounded_into as inflate_raw_bounded_into,
    raw_into as inflate_raw_into, zlib as inflate_zlib, zlib_into as inflate_zlib_into,
};
pub use xxhash64::digest as xxhash64;
pub use zstandard::{frames as decode_zstandard, frames_into as decode_zstandard_into};
