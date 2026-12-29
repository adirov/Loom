//! The keys a game holds down (`HeldKeys.swift`): a key is offered to the game
//! once, its repeats are not new presses, and its release reaches the game
//! only if the game took the press.

use std::collections::{BTreeMap, BTreeSet};

/// The modifiers a host passes with a key: bit 32 marks an auto-repeat; bits
/// 2, 4, 8 and 16 make a shortcut (shift, bit 1, does not).
pub const REPEAT: u32 = 32;
pub const SHORTCUT: u32 = 30;

/// What a game says to a key that reached it (`Screen.playKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// The game drives from it: nobody else gets the key.
    Taken,
    /// The game listens to keys but the key is not for it.
    Heard,
    /// No game here.
    Ignored,
}

/// A shortcut never drives a game; a repeat of a held key does.
pub fn plays(modifiers: u32) -> bool {
    modifiers & REPEAT != 0 || modifiers & SHORTCUT == 0
}

pub fn play(modifiers: u32, hears_keys: bool, drives: impl FnOnce() -> bool) -> Play {
    if plays(modifiers) && drives() {
        Play::Taken
    } else if hears_keys {
        Play::Heard
    } else {
        Play::Ignored
    }
}

/// Held keys by their code: the name, and whether the game took the press.
#[derive(Default)]
pub struct HeldKeys(BTreeMap<u16, (String, bool)>);

impl HeldKeys {
    const NAME: usize = 128;
    const COUNT: usize = 256;

    pub fn code(&self, name: &str) -> Option<u16> {
        self.0.iter().find_map(|(&code, (held, _))| (held == name).then_some(code))
    }

    pub fn press_named(&mut self, name: &str, hears: bool) -> Option<u16> {
        let code = self.code(name).or_else(|| (0..Self::COUNT as u16).find(|code| !self.0.contains_key(code)))?;
        self.press(code, name, hears)?;
        Some(code)
    }

    /// Names of the keys held, each once.
    pub fn names(&self) -> BTreeSet<String> {
        self.0.values().map(|(name, _)| name.clone()).collect()
    }

    /// `hears` is whether the document listens to keys: then the key is owed a
    /// `keyUp`.
    pub fn press(&mut self, code: u16, name: &str, hears: bool) -> Option<()> {
        if name.len() > Self::NAME || self.0.len() >= Self::COUNT && !self.0.contains_key(&code) {
            return None;
        }
        self.0.insert(code, (name.to_owned(), hears));
        Some(())
    }

    /// Whether the key is owed a release: the game or the document took it.
    pub fn taken(&self, code: u16) -> bool {
        self.0.get(&code).is_some_and(|(_, taken)| *taken)
    }

    pub fn set_taken(&mut self, code: u16, value: bool) {
        if let Some((_, taken)) = self.0.get_mut(&code) {
            *taken = value;
        }
    }

    /// The key is let go; its name comes back only if the game took the press,
    /// since only then does a `keyUp` follow.
    pub fn release(&mut self, code: u16) -> Option<String> {
        self.0.remove(&code).and_then(|(name, taken)| taken.then_some(name))
    }

    /// Every key is let go (a field takes the keyboard, the game leaves the
    /// screen): the names of the ones the game took.
    pub fn release_all(&mut self) -> Vec<String> {
        std::mem::take(&mut self.0).into_values().filter_map(|(name, taken)| taken.then_some(name)).collect()
    }
}

#[cfg(test)]
#[path = "held_keys_tests.rs"]
mod tests;
