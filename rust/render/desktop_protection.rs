use super::{Error, Snapshot, Value};
use loom_render::runtime::Display;

fn inherit(flags: &mut [u8], parent: impl Fn(usize) -> Option<u32>) -> Result<(), Error> {
    let mut path = Vec::new();
    for i in 0..flags.len() {
        let mut index = i;
        let result = loop {
            match flags.get(index) {
                Some(0) => {
                    flags[index] = 1;
                    path.push(index);
                    let Some(next) = parent(index) else {
                        break 2;
                    };
                    index = next as usize;
                }
                Some(&known @ (2 | 3)) => break known,
                _ => return Err(Error::Index),
            }
        };
        for index in path.drain(..) {
            flags[index] = result;
        }
    }
    Ok(())
}

pub(super) struct Protection {
    pub(super) public: Option<Display>,
    pub(super) guarded: bool,
    pub(super) watched: bool,
}

fn secret_active(values: loom_render::text::Values<'_>, value: Value) -> Result<bool, Error> {
    match value {
        Value::String(id) => Ok(!values.string(id).map_err(|_| Error::Index)?.is_empty()),
        Value::Null => Ok(false),
        _ => Ok(true),
    }
}

fn classify_properties(
    entries: impl IntoIterator<Item = Result<(u16, bool, bool), Error>>,
) -> Result<(bool, bool), Error> {
    let mut secret_field = false;
    let mut secret_text = false;
    let mut capture = false;
    for entry in entries {
        let (key, active, allowed_empty_host) = entry?;
        match key {
            164 => capture = active,
            241 => secret_field = active && !allowed_empty_host,
            244 => secret_text = active && !allowed_empty_host,
            _ => {}
        }
    }
    Ok((secret_field || secret_text, capture))
}

pub(super) fn inspect(
    s: &Snapshot<'_, '_>,
    empty_secret_host: bool,
) -> Result<Protection, Error> {
    projection(s, empty_secret_host, false)
}

pub(super) fn projection(
    s: &Snapshot<'_, '_>,
    empty_secret_host: bool,
    redacting: bool,
) -> Result<Protection, Error> {
    if !s.display.is_complete() {
        return Err(Error::Limit);
    }
    let mut hidden = Vec::new();
    let mut guarded_flags = Vec::new();
    let instances = s.session.instances();
    let values = s.session.values();
    for (index, item) in instances.iter().enumerate() {
        let props = item
            .properties
            .slice(s.session.properties())
            .ok_or(Error::Index)?;
        let (secret, capture) = classify_properties(
            props.iter().filter(|p| p.action.is_none()).map(|p| {
                let active = match p.key {
                    164 => values.truth(p.value).map_err(|_| Error::Index)?,
                    241 | 244 => secret_active(values, p.value)?,
                    _ => false,
                };
                let allowed_empty =
                    empty_secret_host && loom_render::runtime::empty_host_slot(item.kind, p);
                Ok((p.key, active, allowed_empty))
            }),
        )?;
        if secret || redacting && capture {
            if hidden.is_empty() {
                hidden.resize(instances.len(), 0);
            }
            hidden[index] = 3;
        }
        if capture {
            if guarded_flags.is_empty() {
                guarded_flags.resize(instances.len(), 0);
            }
            guarded_flags[index] = 3;
        }
    }
    let mut guarded = s.display.drawing().is_some_and(|drawing| drawing.guarded);
    if !guarded && !guarded_flags.is_empty() {
        inherit(&mut guarded_flags, |index| instances[index].parent)?;
        for layer in &s.display.layers {
            if layer.opacity > 0.
                && *guarded_flags.get(layer.instance as usize).ok_or(Error::Index)? == 3
            {
                guarded = true;
                break;
            }
        }
    }
    if redacting && guarded && hidden.is_empty() {
        hidden.resize(instances.len(), 0);
    }
    if hidden.is_empty() && !(redacting && guarded) {
        return Ok(Protection {
            public: None,
            guarded,
            watched: guarded || !guarded_flags.is_empty(),
        });
    }
    inherit(&mut hidden, |index| instances[index].parent)?;
    let mut visible = Display::default();
    let mut removed = false;
    for (i, layer) in s.display.layers.iter().enumerate() {
        if *hidden.get(layer.instance as usize).ok_or(Error::Index)? == 3 {
            removed = true;
            continue;
        }
        let end = s
            .display
            .layers
            .get(i + 1)
            .map_or(s.display.ops.len(), |next| next.ops as usize);
        let ops = s
            .display
            .ops
            .get(layer.ops as usize..end)
            .ok_or(Error::Index)?;
        let mut public = *layer;
        public.ops = visible.ops.len().try_into().map_err(|_| Error::Limit)?;
        visible.layers.push(public);
        visible.ops.extend_from_slice(ops);
    }
    let public = if !removed && s.display.drawing().is_none() && s.display.flight_groups().is_empty()
    {
        None
    } else {
        Some(visible)
    };
    Ok(Protection { public, guarded, watched: guarded || !guarded_flags.is_empty() })
}

pub(super) fn snapshot<'a, 'd>(
    s: &Snapshot<'a, 'd>,
    filtered: Option<&'a Display>,
) -> Snapshot<'a, 'd> {
    Snapshot {
        display: filtered.unwrap_or(s.display),
        ..*s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_follow_protection_across_reordered_subtrees() {
        let mut flags = [0, 0, 0, 3, 0, 0];
        let parents = [None, Some(4), Some(0), Some(0), Some(3), Some(2)];
        inherit(&mut flags, |i| parents[i]).unwrap();
        assert_eq!(flags, [2, 3, 2, 3, 3, 2]);
        assert_eq!(
            inherit(&mut [0, 0], |i| Some(1 - i as u32)),
            Err(Error::Index)
        );
    }

    #[test]
    fn prevents_capture_tracks_guard_separately_from_secret_slots_with_last_value() {
        assert_eq!(
            classify_properties([Ok((164, true, false))]),
            Ok((false, true))
        );
        assert_eq!(
            classify_properties([Ok((164, true, false)), Ok((164, false, false))]),
            Ok((false, false))
        );
        assert_eq!(
            classify_properties([Ok((241, true, false))]),
            Ok((true, false))
        );
        assert_eq!(
            classify_properties([Ok((241, true, true))]),
            Ok((false, false))
        );
        assert_eq!(
            classify_properties([Ok((244, true, false)), Ok((244, false, false))]),
            Ok((false, false))
        );
        assert_eq!(
            classify_properties([Ok((164, true, false)), Ok((244, true, false))]),
            Ok((true, true))
        );
    }
}
