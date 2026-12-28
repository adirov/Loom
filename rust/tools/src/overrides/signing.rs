//! Port of `Sources/LoomUI/Portable/OverrideSigning.swift`: the signature of an override file is an
//! HMAC-SHA256 over its name and bytes, stored as hex in a `.sig` sidecar.

use loom_wire_bytes::sha256;
use std::{cell::RefCell, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signature {
    Signed,
    Unsigned,
    Mismatch,
    NoKey,
}

/// `LoomOverrideError`: a message for the person or agent that asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverrideError(pub String);

impl OverrideError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for OverrideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OverrideError {}

pub const TAG: &str = "loom-override-v1";
pub const KEY_LENGTH: usize = 32;

/// Signs and verifies with a key that is fetched once, when it is first needed.
pub struct Signer {
    fetch: Box<dyn Fn() -> Option<Vec<u8>>>,
    key: RefCell<Option<Vec<u8>>>,
}

impl Signer {
    pub fn new(key: impl Fn() -> Option<Vec<u8>> + 'static) -> Self {
        Self {
            fetch: Box::new(key),
            key: RefCell::new(None),
        }
    }

    fn current_key(&self) -> Option<Vec<u8>> {
        if let Some(key) = self.key.borrow().as_ref() {
            return Some(key.clone());
        }
        let fetched = (self.fetch)().filter(|key| key.len() >= KEY_LENGTH)?;
        *self.key.borrow_mut() = Some(fetched.clone());
        Some(fetched)
    }

    pub fn signature(&self, file_name: &str, data: &[u8]) -> Option<Vec<u8>> {
        self.current_key().map(|key| mac(&key, file_name, data))
    }

    pub fn verify(&self, file_name: &str, data: &[u8], sidecar: &[u8]) -> Signature {
        let Some(stored) = decode(sidecar) else {
            return Signature::Mismatch;
        };
        let Some(expected) = self.signature(file_name, data) else {
            return Signature::NoKey;
        };
        if equal(&stored, &expected) {
            Signature::Signed
        } else {
            Signature::Mismatch
        }
    }
}

pub fn mac(key: &[u8], file_name: &str, data: &[u8]) -> Vec<u8> {
    let mut message = format!("{TAG}\n{}\n", file_name.len()).into_bytes();
    message.extend_from_slice(file_name.as_bytes());
    message.push(10);
    message.extend_from_slice(data);
    sha256::hmac(key, &message).to_vec()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn encode(signature: &[u8]) -> Vec<u8> {
    (hex(signature) + "\n").into_bytes()
}

/// A sidecar's 32 bytes; nil unless its first 256 bytes, trimmed, are exactly 64 ASCII hex digits.
pub fn decode(sidecar: &[u8]) -> Option<Vec<u8>> {
    let head = &sidecar[..sidecar.len().min(256)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_matches(char::is_whitespace);
    if text.len() != sha256::DIGEST_LENGTH * 2 || !text.is_ascii() {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| byte(pair[0], pair[1]))
        .collect()
}

/// `UInt8(_, radix: 16)` of two characters: an optional sign counts as one of them.
fn byte(high: u8, low: u8) -> Option<u8> {
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    match high {
        b'+' => digit(low),
        b'-' => digit(low).filter(|&d| d == 0),
        _ => Some(digit(high)? << 4 | digit(low)?),
    }
}

pub fn equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}
