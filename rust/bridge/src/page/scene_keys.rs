use super::frame::Writer;
use loom_runtime::{controls::held_keys::HeldKeys, page::Snapshot, session::Input};

pub(super) fn command(
    page: Snapshot<'_, '_>,
    method: &str,
    args: &[Input<'_>],
) -> Option<Vec<u8>> {
    let mut writer = Writer(Vec::new());
    let two = method == "p2d.keys";
    let keys = &mut page.session.scene_keys()?[usize::from(!two)];
    let drive = |keys: &HeldKeys| {
        two && page
            .display
            .drawing()
            .is_some_and(|s| s.physics_keys(&keys.names()))
    };
    match args {
        [] => {
            let names = keys.names();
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
                keys.taken(code)
            } else {
                keys.press(code, name, *hears)?;
                let drives = drive(keys) && *name != "escape";
                if drives {
                    keys.set_taken(code, true);
                }
                drives
            };
            writer.byte(if taken { 2 } else { 1 })?;
        }
        [Input::Int(code), Input::Bool(false)] => {
            keys.set_taken(u16::try_from(*code).ok()?, false);
            writer.byte(0)?;
        }
        [Input::Int(code)] => {
            let released = keys.release(u16::try_from(*code).ok()?);
            drive(keys);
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

pub(super) fn named(page: Snapshot<'_, '_>, args: &[Input<'_>]) -> Option<Vec<u8>> {
    use loom_runtime::controls::held_keys::{REPEAT, plays};
    let doc = page.session.document();
    let handler = |name: &str| doc.handlers.iter().find(|h| doc.constants.string(h.name) == Some(name));
    let key = handler("key");
    let mut writer = Writer(Vec::new());
    let scene = page.display.drawing()?;
    let mut held = page.session.scene_keys()?;
    match args {
        [Input::Text(name), Input::Int(modifiers)] => {
            let modifiers = u32::try_from(*modifiers).ok()?;
            let two = scene.physics_stats()?.0 != 0;
            if !two && !page.session.has_scene() {
                return Some(writer.0);
            }
            let keys = &mut held[usize::from(!two)];
            let mut taken = false;
            let mut offer = false;
            if plays(modifiers) {
                if modifiers & REPEAT != 0 {
                    taken = keys.code(name).is_some_and(|code| keys.taken(code));
                } else {
                    offer = key.is_some();
                    let code = keys.press_named(name, offer || two && handler("keyUp").is_some())?;
                    taken = two && scene.physics_keys(&keys.names()) && *name != "escape";
                    if taken {
                        keys.set_taken(code, true);
                    }
                }
            }
            if taken || key.is_some() {
                writer.byte(taken.into())?;
                writer.byte(offer.into())?;
            }
        }
        [Input::Text(name), Input::Bool(false)] => {
            for keys in held.iter_mut() {
                if let Some(code) = keys.code(name) {
                    keys.set_taken(code, false);
                }
            }
        }
        [Input::Text(_)] | [Input::Null] => {
            writer.byte(0)?;
            for (index, keys) in held.iter_mut().enumerate() {
                let mut released = if let Input::Text(name) = args[0] {
                    let Some(code) = keys.code(name) else { continue };
                    keys.release(code).into_iter().collect::<Vec<_>>()
                } else {
                    keys.release_all()
                };
                if index == 0 {
                    scene.physics_keys(&keys.names());
                }
                released.sort_unstable();
                for name in released {
                    writer.0[0] = 1;
                    if index == 0 && handler("keyUp").is_some() {
                        writer.string("keyUp")?;
                        writer.count(1)?;
                        super::library::input(&mut writer, Input::Text(&name))?;
                    }
                    if key.is_some_and(|h| h.parameters >= 2) {
                        writer.string("key")?;
                        writer.count(2)?;
                        super::library::input(&mut writer, Input::Text(&name))?;
                        super::library::input(&mut writer, Input::Bool(false))?;
                    }
                }
            }
        }
        _ => return None,
    }
    Some(writer.0)
}
