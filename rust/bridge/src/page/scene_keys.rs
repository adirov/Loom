use super::frame::Writer;
use loom_runtime::{page::Snapshot, session::Input};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Keys(BTreeMap<u16, (String, bool)>);

impl Keys {
    fn names(&self) -> BTreeSet<String> {
        self.0.values().map(|(name, _)| name.clone()).collect()
    }

    fn press(&mut self, code: u16, name: &str, interested: bool) -> Option<()> {
        if name.len() > 128 || self.0.len() >= 256 && !self.0.contains_key(&code) {
            return None;
        }
        self.0.insert(code, (name.to_owned(), interested));
        Some(())
    }

    fn release(&mut self, code: u16) -> Option<String> {
        self.0
            .remove(&code)
            .and_then(|(name, taken)| taken.then_some(name))
    }

    pub(super) fn command(
        &mut self,
        page: Snapshot<'_, '_>,
        method: &str,
        args: &[Input<'_>],
    ) -> Option<Vec<u8>> {
        let mut writer = Writer(Vec::new());
        let two = method.starts_with("p2d.");
        let drive = |keys: &Self| {
            two && page
                .display
                .drawing()
                .is_some_and(|s| s.physics_keys(&keys.names()))
        };
        match args {
            [] => {
                let names = self.names();
                writer.byte(6)?;
                writer.count(names.len())?;
                for name in names {
                    writer.byte(5)?;
                    writer.string(&name)?;
                }
            }
            [
                Input::Int(code),
                Input::Text(name),
                Input::Bool(again),
                Input::Bool(hears),
            ] => {
                let code = u16::try_from(*code).ok()?;
                let taken = if *again {
                    self.0.get(&code).is_some_and(|(_, taken)| *taken)
                } else {
                    self.press(code, name, *hears)?;
                    let drives = drive(self) && *name != "escape";
                    if drives {
                        self.0.get_mut(&code)?.1 = true;
                    }
                    drives
                };
                writer.byte(if taken { 2 } else { 1 })?;
            }
            [Input::Int(code), Input::Bool(false)] => {
                if let Some((_, taken)) = self.0.get_mut(&u16::try_from(*code).ok()?) {
                    *taken = false;
                }
                writer.byte(0)?;
            }
            [Input::Int(code)] => {
                let released = self.release(u16::try_from(*code).ok()?);
                drive(self);
                if let Some(name) = released {
                    writer.byte(5)?;
                    writer.string(&name)?;
                } else {
                    writer.byte(0)?;
                }
            }
            _ => return None,
        }
        Some(writer.0)
    }
}

#[test]
fn held_names_are_unique_and_releasing_a_passed_key_does_not_emit_a_key_up() {
    let mut keys = Keys::default();
    keys.press(1, "a", true).unwrap();
    keys.press(2, "a", false).unwrap();
    keys.press(3, "left", true).unwrap();
    assert_eq!(
        keys.names(),
        BTreeSet::from(["a".to_owned(), "left".to_owned()])
    );
    assert_eq!(keys.release(1).as_deref(), Some("a"));
    assert!(keys.names().contains("a"));
    assert_eq!(keys.release(2), None);
    assert!(!keys.names().contains("a"));
    assert_eq!(keys.release(1), None);
}
